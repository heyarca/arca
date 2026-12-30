//! Copies reviewed Swift archive data into this Mac's editable meeting library.
use super::super::meeting_media::{account_dir, owned_dir, owned_file};
use super::*;
use rustix::fs::{RenameFlags, renameat_with};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::os::unix::fs::OpenOptionsExt;

#[cfg(test)]
mod tests;

pub(super) const JSON_LIMIT: usize = 8 * 1024 * 1024;
const AUDIO_LIMIT: u64 = 128 * 1024 * 1024;
// Stable namespace: the same source key must still match its deletion marker after an upgrade.
const NAMESPACE: Uuid = uuid::uuid!("42864bda-5014-4843-9080-924a007f696d");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Import {
    source_key: String,
    title: String,
    created_at: i64,
    duration_ms: u64,
    summary: String,
    topics: Vec<Topic>,
    decisions: Vec<String>,
    segments: Vec<ImportSegment>,
    #[serde(default)]
    rough_draft: String,
    audio_stage: Option<Uuid>,
}

#[derive(Deserialize)]
struct ImportSegment {
    #[serde(flatten)]
    segment: Segment,
    speaker: Option<speakers::ArchivedSpeaker>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Imported {
    id: Uuid,
    already_imported: bool,
}

pub(super) async fn import(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    Json(input): Json<Import>,
) -> Result<Json<Imported>> {
    require_local(phone)?;
    if input.source_key.len() != 64
        || !input
            .source_key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Failure("invalid Swift recording source key"));
    }
    if input.rough_draft.len() > draft::MAX_BYTES {
        return Err(Failure("the Swift recording draft is too long to save"));
    }
    let worker = s.worker.clone().lock_owned().await;
    tokio::task::spawn_blocking(move || {
        let _worker = worker;
        save(&s, input).map(Json)
    })
    .await
    .map_err(|_| Failure("could not import Swift recording"))?
}

fn save(s: &Meetings, input: Import) -> Result<Imported> {
    let id = Uuid::new_v5(&NAMESPACE, input.source_key.as_bytes());
    let name = id.to_string();
    let duplicate = || Imported {
        id,
        already_imported: true,
    };
    let profile = account_dir(&s.chat.state)?;
    let parent = owned_dir(&profile, "meetings")?;
    if recording_tools::is_deleted(s, id)? {
        // A repeat never revives a deleted local copy, even if this archive includes audio.
        return Ok(duplicate());
    }
    match owned_dir(&parent, &name) {
        Ok(folder) => {
            let collision = || Failure("Swift recording conflicts with a local recording");
            let file = owned_file(&folder, "meeting.json").map_err(|_| collision())?;
            let existing: Meeting =
                serde_json::from_reader(BufReader::new(file)).map_err(|_| collision())?;
            if existing.id == id
                && matches!(existing.origin, Some(Origin::SwiftArchive { source_key }) if source_key == input.source_key)
            {
                return Ok(duplicate());
            }
            return Err(collision());
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }

    // Nothing is visible to Library until the complete folder (including optional audio)
    // is committed. If interrupted before the rename, no recording ID has been created.
    let scratch = tempfile::Builder::new()
        .prefix(".swift-import-")
        .tempdir_in(&s.dir)?;
    if let Some(token) = input.audio_stage {
        copy_audio(&profile, scratch.path(), token)?;
    }
    if !input.rough_draft.is_empty() {
        write_record(
            &scratch.path().join("draft.json"),
            &draft::NoteDraft {
                text: input.rough_draft,
                include_in_notes: false,
            },
        )?;
    }
    let (segments, attributions) = input
        .segments
        .into_iter()
        .map(|turn| (turn.segment, turn.speaker))
        .unzip();
    let meeting = Meeting {
        device_only: false,
        origin: Some(Origin::SwiftArchive {
            source_key: input.source_key,
        }),
        relay: None,
        id,
        created_at: input.created_at,
        recording_window: None,
        phase: Phase::Complete,
        choice: Choice::default(),
        segments,
        participants: None,
        provider: None,
        model: None,
        thread: None,
        notes: Some(Notes {
            writer_model: None,
            title: input.title,
            tldr: input.summary,
            topics: input.topics,
            decisions: input.decisions,
            promises: vec![],
        }),
        decisions_filed: false,
        transcription_ms: 0,
        transcription: None,
        notes_ms: 0,
        language: None,
        missing: vec![],
        next_step: None,
        duration_ms: input.duration_ms,
        error: None,
    };
    if let Some(annotations) = speakers::archive_annotations(&meeting, attributions) {
        write_record(&scratch.path().join(speakers::FILE_NAME), &annotations)?;
    }
    write_record(&scratch.path().join("meeting.json"), &meeting)?;
    fs::File::open(scratch.path())?.sync_all()?;
    let entry = IndexedMeeting::new(s, &meeting);
    let mut rows = s
        .recent
        .write()
        .map_err(|_| Failure("could not index local meetings"))?;
    renameat_with(
        &parent,
        scratch
            .path()
            .file_name()
            .expect("temporary directory name"),
        &parent,
        &name,
        RenameFlags::NOREPLACE,
    )
    .map_err(io::Error::from)?;
    let _ = scratch.keep();
    rows.insert((meeting.created_at, id), entry);
    drop(rows);
    parent.sync_all()?;
    Ok(Imported {
        id,
        already_imported: false,
    })
}

fn create_file(path: &FsPath) -> io::Result<fs::File> {
    fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

fn write_record(path: &FsPath, value: &impl Serialize) -> Result<()> {
    let mut writer = BufWriter::new(create_file(path)?);
    serde_json::to_writer(&mut writer, value)
        .map_err(|_| Failure("could not write Swift recording data"))?;
    writer.flush()?;
    writer.get_ref().sync_all()?;
    Ok(())
}

fn copy_audio(profile: &fs::File, output: &FsPath, token: Uuid) -> Result<()> {
    let unavailable = |_| Failure("Swift recording audio stage is unavailable");
    let staging = owned_dir(profile, "legacy-meeting-stage").map_err(unavailable)?;
    let stage = owned_dir(&staging, &token.to_string()).map_err(unavailable)?;
    let source = owned_file(&stage, "import.wav").map_err(unavailable)?;
    let size = source.metadata()?.len();
    if size > AUDIO_LIMIT {
        return Err(Failure("the Swift recording WAV is too large"));
    }
    let mut audio = create_file(&output.join("import.wav"))?;
    if io::copy(&mut (&source).take(size), &mut audio)? != size || source.metadata()?.len() != size
    {
        return Err(Failure("the staged Swift recording audio changed"));
    }
    audio.rewind()?;
    if !arca_audio::playback::wav_pcm_range(&mut audio, size).is_ok_and(|pcm| !pcm.is_empty()) {
        return Err(Failure("Import a nonempty mono, 16 kHz PCM16 WAV file"));
    }
    audio.sync_all()?;
    Ok(())
}
