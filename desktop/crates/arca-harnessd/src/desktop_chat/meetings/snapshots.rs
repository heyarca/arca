//! Meeting snapshots: JPEGs of the meeting window the notch helper takes while a recording the
//! person started runs. They live in the meeting's own folder (`snapshots/`), never leave this Mac,
//! and go when the meeting folder or the person's delete removes them. Only their on-device OCR text
//! reaches the notes prompt.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

/// One saved snapshot: when in the recording it was taken and what text was on it.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Snapshot {
    pub at_ms: u64,
    pub text: String,
}

pub(super) const MAX_JPEG: usize = 4 * 1024 * 1024;
pub(super) const MAX_BODY: usize = MAX_JPEG * 4 / 3 + 64 * 1024;
const MAX_TEXT: usize = 2000;
const MAX_PER_MEETING: usize = 400;
/// The OCR text the notes prompt may carry, all snapshots together.
const PROMPT_TEXT: usize = 6000;

fn dir(s: &Meetings, id: Uuid) -> PathBuf {
    s.folder(id).join("snapshots")
}

pub(super) fn list(s: &Meetings, id: Uuid) -> Vec<Snapshot> {
    read(&dir(s, id).join("index.json")).unwrap_or_default()
}

fn bounded(text: &str, bytes: usize) -> &str {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Saves one snapshot for the meeting `id`, `at_ms` into its recording.
pub(super) fn save(
    s: &Meetings,
    id: Uuid,
    at_ms: u64,
    jpeg: &[u8],
    text: &str,
) -> Result<Snapshot> {
    if jpeg.len() < 4 || jpeg.len() > MAX_JPEG || !jpeg.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err(Failure("snapshot is not a JPEG"));
    }
    let folder = dir(s, id);
    fs::create_dir_all(&folder)?;
    let mut rows = list(s, id);
    if rows.len() >= MAX_PER_MEETING {
        return Err(Failure("this meeting has enough snapshots"));
    }
    // Two in the same millisecond keep both.
    let mut at_ms = at_ms;
    while rows.iter().any(|r| r.at_ms == at_ms) {
        at_ms += 1;
    }
    let file = folder.join(format!("{at_ms}.jpg"));
    let temp = file.with_extension("jpg.tmp");
    fs::write(&temp, jpeg)?;
    fs::rename(&temp, &file)?;
    let row = Snapshot {
        at_ms,
        text: bounded(text.trim(), MAX_TEXT).to_owned(),
    };
    rows.push(row.clone());
    rows.sort_by_key(|r| r.at_ms);
    write(&folder.join("index.json"), &rows)?;
    Ok(row)
}

pub(super) fn image(s: &Meetings, id: Uuid, at_ms: u64) -> Result<Vec<u8>> {
    if !list(s, id).iter().any(|r| r.at_ms == at_ms) {
        return Err(Failure("no such snapshot"));
    }
    Ok(fs::read(dir(s, id).join(format!("{at_ms}.jpg")))?)
}

pub(super) fn delete(s: &Meetings, id: Uuid) -> Result<()> {
    match fs::remove_dir_all(dir(s, id)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// The screen text for the notes prompt, oldest first, or empty when there is none.
pub(super) fn prompt_text(s: &Meetings, id: Uuid) -> String {
    let rows: Vec<Value> = list(s, id)
        .into_iter()
        .filter(|r| !r.text.is_empty())
        .scan(0usize, |used, r| {
            *used += r.text.len();
            (*used <= PROMPT_TEXT).then(|| json!({"atMs":r.at_ms,"text":r.text}))
        })
        .collect();
    if rows.is_empty() {
        String::new()
    } else {
        json!(rows).to_string()
    }
}

#[derive(Deserialize)]
pub(super) struct Upload {
    jpeg: String,
    #[serde(default)]
    text: String,
}

/// POST /v3/meetings/capture/snapshot: attach a snapshot to the recording running now.
pub(super) async fn upload(
    State(s): State<MeetingsApp>,
    Json(body): Json<Upload>,
) -> Result<Json<Value>> {
    let jpeg = STANDARD
        .decode(body.jpeg.as_bytes())
        .map_err(|_| Failure("snapshot is not a JPEG"))?;
    let slot = s.capture.lock().await;
    let active = slot.as_ref().ok_or(Failure("no active recording"))?;
    let (id, at_ms) = active.position();
    let row = save(&s, id, at_ms, &jpeg, &body.text)?;
    Ok(Json(json!({"id":id,"atMs":row.at_ms})))
}

/// GET /v3/meetings/{id}/snapshots/{at}: the JPEG, as an image only.
pub(super) async fn read_image(
    State(s): State<MeetingsApp>,
    Path((id, at_ms)): Path<(Uuid, u64)>,
) -> Result<Response> {
    let bytes = image(&s, id, at_ms)?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "image/jpeg"),
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox",
            ),
            (axum::http::header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}

/// POST /v3/meetings/{id}/snapshots/delete: remove every snapshot of the meeting.
pub(super) async fn remove(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    delete(&s, id)?;
    Ok(Json(json!({"deleted":true})))
}

#[cfg(test)]
mod tests {
    use super::super::tests::service_with;
    use super::*;
    use tempfile::tempdir;

    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];

    #[test]
    fn snapshots_attach_to_the_meeting_folder_and_delete_with_it() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let id = Uuid::new_v4();
        save(&s, id, 1_000, JPEG, "  Q3 roadmap  ").unwrap();
        save(&s, id, 31_000, JPEG, "").unwrap();
        // The same millisecond keeps both.
        let third = save(&s, id, 31_000, JPEG, "Pricing").unwrap();
        assert_eq!(third.at_ms, 31_001);
        assert_eq!(
            list(&s, id),
            vec![
                Snapshot {
                    at_ms: 1_000,
                    text: "Q3 roadmap".into()
                },
                Snapshot {
                    at_ms: 31_000,
                    text: "".into()
                },
                Snapshot {
                    at_ms: 31_001,
                    text: "Pricing".into()
                },
            ]
        );
        assert_eq!(image(&s, id, 1_000).unwrap(), JPEG);
        assert!(s.folder(id).join("snapshots/1000.jpg").is_file());
        // Only listed files are served: no path games through the number.
        assert!(image(&s, id, 5).is_err());
        assert!(image(&s, Uuid::new_v4(), 1_000).is_err());
        // The notes prompt gets the text only, empty ones left out.
        let text = prompt_text(&s, id);
        assert!(text.contains("Q3 roadmap") && text.contains("Pricing"));
        assert!(!text.contains("31000"));
        delete(&s, id).unwrap();
        assert!(list(&s, id).is_empty());
        assert!(!s.folder(id).join("snapshots").exists());
        assert_eq!(prompt_text(&s, id), "");
        // Deleting twice is fine.
        delete(&s, id).unwrap();
    }

    #[test]
    fn only_bounded_jpegs_are_kept() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let id = Uuid::new_v4();
        assert!(save(&s, id, 0, b"\x89PNG\r\n", "").is_err());
        assert!(save(&s, id, 0, &[], "").is_err());
        let mut big = JPEG.to_vec();
        big.resize(MAX_JPEG + 1, 0);
        assert!(save(&s, id, 0, &big, "").is_err());
        let long = "가".repeat(MAX_TEXT);
        let row = save(&s, id, 0, JPEG, &long).unwrap();
        assert!(row.text.len() <= MAX_TEXT && row.text.chars().all(|c| c == '가'));
        for n in 1..MAX_PER_MEETING as u64 {
            save(&s, id, n * 10, JPEG, "").unwrap();
        }
        assert!(save(&s, id, 999_999, JPEG, "").is_err());
    }

    #[test]
    fn the_prompt_text_stops_at_its_budget() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let id = Uuid::new_v4();
        for n in 0..10 {
            save(&s, id, n * 30_000, JPEG, &"x".repeat(1500)).unwrap();
        }
        let rows: Vec<Value> = serde_json::from_str(&prompt_text(&s, id)).unwrap();
        assert_eq!(rows.len(), PROMPT_TEXT / 1500);
    }

    #[tokio::test]
    async fn an_upload_needs_a_running_recording() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let body = Upload {
            jpeg: STANDARD.encode(JPEG),
            text: "hi".into(),
        };
        assert!(upload(State(s.clone()), Json(body)).await.is_err());
    }
}
