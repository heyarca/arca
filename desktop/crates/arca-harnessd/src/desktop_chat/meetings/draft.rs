//! The person's own Markdown typed while a recording runs, attached to that
//! capture by owner and ID. The file is the original: it survives failed
//! transcription and note generation, and note generation only reads it when
//! the person opted this recording in.
//!
//! Routes are local-only (the phone relay marks its in-process requests), and
//! saving validates the capture instead of creating arbitrary folders.

use super::super::idle::FromPhone;
use super::*;
use arca_audio::OwnerSessions;
use axum::Extension;
use serde::Deserialize;

const NAME: &str = "draft.json";
pub(super) const MAX_BYTES: usize = 512 * 1024;

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NoteDraft {
    #[serde(default)]
    pub(super) text: String,
    /// When true, note generation may quote these notes to the note model
    /// alongside the transcript. Typed notes stay on this Mac otherwise.
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) include_in_notes: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn path(s: &Meetings, id: Uuid) -> PathBuf {
    s.folder(id).join(NAME)
}

pub(super) fn load(s: &Meetings, id: Uuid) -> NoteDraft {
    super::read::<NoteDraft>(&path(s, id)).unwrap_or_default()
}

fn local_only(phone: Option<Extension<FromPhone>>) -> Result<()> {
    if phone.is_some() {
        return Err(Failure(
            "this recording action is available on this Mac only",
        ));
    }
    Ok(())
}

/// A draft belongs to a capture this owner made: the active recording, a
/// saved local meeting, or a recoverable interrupted recording.
fn owned(s: &Meetings, id: Uuid) -> Result<bool> {
    if let Ok(guard) = s.capture.try_lock()
        && guard.as_ref().is_some_and(|active| active.id() == id)
    {
        return Ok(true);
    }
    if s.folder(id).join("meeting.json").is_file() {
        return Ok(true);
    }
    let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop")?;
    Ok(capture::recoverable_sessions(s, &sessions)?
        .iter()
        .any(|candidate| candidate.session_id == id.to_string()))
}

fn state(s: &Meetings, id: Uuid) -> Result<Json<Value>> {
    let draft = load(s, id);
    let updated = fs::metadata(path(s, id))
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|since| since.as_millis() as u64);
    Ok(Json(
        json!({"text": draft.text, "includeInNotes": draft.include_in_notes, "updatedAt": updated}),
    ))
}

pub(super) async fn read(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<FromPhone>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    local_only(phone)?;
    // An unknown ID answers the same as an empty draft: no existence detail.
    state(&s, id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SaveDraft {
    text: String,
    #[serde(default)]
    include_in_notes: bool,
}

pub(super) async fn save(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<FromPhone>>,
    Path(id): Path<Uuid>,
    Json(body): Json<SaveDraft>,
) -> Result<Json<Value>> {
    local_only(phone)?;
    if body.text.len() > MAX_BYTES {
        return Err(Failure("the note is too long to save"));
    }
    if !owned(&s, id)? {
        return Err(Failure("no local recording for this note"));
    }
    if body.text.trim().is_empty() {
        match fs::remove_file(path(&s, id)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            result => result?,
        }
    } else {
        fs::create_dir_all(s.folder(id))?;
        write(
            &path(&s, id),
            &NoteDraft {
                text: body.text,
                include_in_notes: body.include_in_notes,
            },
        )?;
    }
    state(&s, id)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, service_with};
    use super::*;

    fn service(path: &FsPath) -> MeetingsApp {
        service_with(path, share::Share::new(Arc::new(share::Offline)))
    }

    #[tokio::test]
    async fn draft_saves_reads_and_clears_for_an_owned_meeting() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let m = fixture(&s);
        s.save(&m).unwrap();
        let markdown = "# My notes\n\n- [ ] Send the report\n";
        let saved = save(
            State(s.clone()),
            None,
            Path(m.id),
            Json(SaveDraft {
                text: markdown.to_owned(),
                include_in_notes: false,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(saved["text"], markdown);
        assert_eq!(saved["includeInNotes"], false);
        assert!(saved["updatedAt"].as_u64().is_some());
        assert_eq!(load(&s, m.id).text, markdown);
        // Atomic write: no temporary files left behind.
        let names: Vec<String> = fs::read_dir(s.folder(m.id))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["draft.json".to_string(), "meeting.json".to_string()]
        );

        let cleared = save(
            State(s.clone()),
            None,
            Path(m.id),
            Json(SaveDraft {
                text: "   ".into(),
                include_in_notes: false,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(cleared["text"], "");
        assert_eq!(load(&s, m.id), NoteDraft::default());
        assert!(!path(&s, m.id).exists());
    }

    #[tokio::test]
    async fn drafts_never_cross_between_two_recordings() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let first = fixture(&s);
        s.save(&first).unwrap();
        let second = fixture(&s);
        s.save(&second).unwrap();
        let saved = save(
            State(s.clone()),
            None,
            Path(first.id),
            Json(SaveDraft {
                text: "first recording".into(),
                include_in_notes: false,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(saved["text"], "first recording");
        let saved = save(
            State(s.clone()),
            None,
            Path(second.id),
            Json(SaveDraft {
                text: "second recording".into(),
                include_in_notes: false,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(saved["text"], "second recording");
        let first_draft = load(&s, first.id);
        assert_eq!(first_draft.text, "first recording");
        assert_eq!(load(&s, second.id).text, "second recording");
        // Clearing one never touches the other.
        let cleared = save(
            State(s.clone()),
            None,
            Path(first.id),
            Json(SaveDraft {
                text: String::new(),
                include_in_notes: false,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(cleared["text"], "");
        assert_eq!(load(&s, first.id).text, "");
        assert_eq!(load(&s, second.id).text, "second recording");
    }

    #[tokio::test]
    async fn saving_refuses_unknown_ids_and_phone_requests() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let unknown = Uuid::new_v4();
        assert!(matches!(
            owned(&s, unknown),
            Err(Failure("engine I/O failed")) | Ok(false)
        ));
        assert!(
            save(
                State(s.clone()),
                None,
                Path(unknown),
                Json(SaveDraft {
                    text: "stray".into(),
                    include_in_notes: false,
                }),
            )
            .await
            .is_err()
        );
        assert!(!s.folder(unknown).exists());
        let m = fixture(&s);
        assert!(
            save(
                State(s.clone()),
                Some(Extension(FromPhone)),
                Path(m.id),
                Json(SaveDraft {
                    text: "from the phone".into(),
                    include_in_notes: false,
                }),
            )
            .await
            .is_err()
        );
        assert_eq!(load(&s, m.id), NoteDraft::default());
    }

    #[tokio::test]
    async fn an_active_capture_owns_its_draft_before_the_meeting_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let sessions = OwnerSessions::open(&s.chat.state, "desktop").unwrap();
        let id = Uuid::new_v4();
        let dir = sessions.create(&id.to_string()).unwrap();
        fs::write(dir.path().join("microphone.caf"), [0u8; 128]).unwrap();
        assert!(owned(&s, id).unwrap());
        let saved = save(
            State(s.clone()),
            None,
            Path(id),
            Json(SaveDraft {
                text: "typed mid-recording".into(),
                include_in_notes: true,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(saved["includeInNotes"], true);
        assert_eq!(load(&s, id).text, "typed mid-recording");
        assert!(load(&s, id).include_in_notes);
        drop(dir);
    }
}
