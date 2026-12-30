use super::*;
use arca_audio::OwnerSessions;
use std::io::ErrorKind;

const DELETED: &str = ".deleted-";

fn retired(s: &Meetings, id: Uuid) -> PathBuf {
    s.dir.join(format!("{DELETED}{id}"))
}

pub(super) fn is_deleted(s: &Meetings, id: Uuid) -> Result<bool> {
    match fs::symlink_metadata(retired(s, id)) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(Failure("invalid local recording deletion marker")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(super) async fn text(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
) -> Result<Json<Value>> {
    let m = s.get(id)?;
    let (turns, segments) = speakers::export(&s, &m, phone.is_none())?;
    Ok(Json(
        json!({"createdAt":m.created_at,"notes":promises::effective_notes(&s, &m)?,"turns":turns,"segments":segments}),
    ))
}

pub(super) fn capture_sessions(s: &Meetings) -> Result<Option<OwnerSessions>> {
    match OwnerSessions::open_existing(&s.chat.state, "desktop") {
        Ok(sessions) => Ok(Some(sessions)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn temp_for(name: &str, stem: &str) -> bool {
    name.strip_prefix(stem)
        .and_then(|n| n.strip_prefix('.'))
        .and_then(|n| n.strip_suffix(".tmp"))
        .is_some_and(|n| Uuid::parse_str(n).is_ok())
}

// Do not recursively delete a substituted directory or a file Arca did not put here.
fn verify_folder(path: &FsPath) -> Result<()> {
    let invalid = || Failure("unrecognized file in local recording");
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(invalid());
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or_else(invalid)?;
        let kind = entry.file_type()?;
        if name == "snapshots" && kind.is_dir() {
            for image in fs::read_dir(entry.path())? {
                let image = image?;
                let name = image.file_name();
                let name = name.to_str().ok_or_else(invalid)?;
                let jpg = name
                    .strip_suffix(".jpg")
                    .or_else(|| name.strip_suffix(".jpg.tmp"));
                if !image.file_type()?.is_file()
                    || !(name == "index.json"
                        || temp_for(name, "index")
                        || jpg.is_some_and(|n| n.parse::<u64>().is_ok()))
                {
                    return Err(invalid());
                }
            }
        } else if !kind.is_file()
            || !(matches!(
                name,
                "meeting.json"
                    | "diagram.json"
                    | "share.json"
                    | "speakers.json"
                    | "meeting-conversation.json"
                    | "note-correction.json"
                    | "participants-user.json"
                    | "import.wav"
                    | "library-upload.part"
                    | "draft.json"
                    | "scribe-approval.json"
                    | device::ADMISSION_FILE
                    | "part.wav"
            ) || speakers::is_work_file(name)
                || [
                    "meeting",
                    "diagram",
                    "share",
                    "meeting-conversation",
                    "draft",
                    "scribe-approval",
                    "device-transfer-admission",
                    "note-correction",
                    "participants-user",
                ]
                .iter()
                .any(|stem| temp_for(name, stem)))
        {
            return Err(invalid());
        }
    }
    Ok(())
}

fn verify_root(s: &Meetings) -> Result<()> {
    if !fs::symlink_metadata(&s.chat.state)?.is_dir() || !fs::symlink_metadata(&s.dir)?.is_dir() {
        return Err(Failure("invalid owner-local recording directory"));
    }
    Ok(())
}

fn purge(s: &Meetings, id: Uuid) -> Result<()> {
    let path = retired(s, id);
    verify_folder(&path)?;
    let metadata = path.join("meeting.json");
    if !metadata.try_exists()? {
        return if fs::read_dir(&path)?.next().is_none() {
            Ok(())
        } else {
            Err(Failure("missing local recording deletion metadata"))
        };
    }
    if read::<Meeting>(&metadata)?.id != id {
        return Err(Failure("invalid local recording identity"));
    }
    // Tried first, so a file that cannot be removed never keeps the decisions in Memory. Required
    // only at the end, so a store that cannot be written (a full disk) never keeps the audio.
    let forgotten = decisions::remove(s, id);
    if let Some(sessions) = capture_sessions(s)? {
        sessions.remove_recording(&id.to_string())?;
    }
    for entry in fs::read_dir(&path)? {
        let entry = entry?;
        if entry.path() == metadata {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    if forgotten.is_err() {
        decisions::remove(s, id)?;
    }
    // The metadata identifies the selected recording until cleanup has finished.
    fs::remove_file(metadata)?;
    fs::File::open(path)?.sync_all()?;
    Ok(())
}

/// Retry only IDs with a committed removal marker, before workers or capture recovery run.
/// The empty directory remains so reconnecting devices cannot restore the local record.
pub(super) fn resume_deletions(s: &Meetings) -> Result<()> {
    verify_root(s)?;
    for entry in fs::read_dir(&s.dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|name| name.strip_prefix(DELETED))
            .and_then(|id| Uuid::parse_str(id).ok())
        else {
            continue;
        };
        if entry.path() == retired(s, id)
            && let Err(e) = purge(s, id)
        {
            eprintln!("Arca meetings: recording cleanup still pending ({})", e.0);
        }
    }
    Ok(())
}

pub(super) async fn delete(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
) -> Result<Json<&'static str>> {
    // No race against capture recovering a just-deleted recording, the transcript/notes queue,
    // a sync upload, or a share operation that has already started.
    let busy = || Failure("a recording operation is in progress");
    let _worker = s.worker.try_lock().map_err(|_| busy())?;
    let _share = s.share.lock.try_lock().map_err(|_| busy())?;
    if s.share.sending(id) {
        return Err(busy());
    }
    let _action = s.recording_action.try_lock().map_err(|_| busy())?;
    let _speakers = s.speaker_worker.try_lock().map_err(|_| busy())?;
    let capture = s.capture.try_lock().map_err(|_| busy())?;
    if capture
        .as_ref()
        .is_some_and(|active| active.position().0 == id)
    {
        return Err(busy());
    }
    verify_root(&s)?;
    if !is_deleted(&s, id)? {
        let folder = s.folder(id);
        verify_folder(&folder)?;
        let m = s.get(id)?;
        if m.id != id {
            return Err(Failure("invalid local recording identity"));
        }
        if let Some(sessions) = capture_sessions(&s)? {
            sessions.verify_removable(&id.to_string())?;
        }
        let mut index = s
            .recent
            .write()
            .map_err(|_| Failure("could not index local meetings"))?;
        // Atomically detach the recognized meeting tree. The name is the owner-local tombstone;
        // failure during later cleanup cannot re-expose the row, transcript, or recovery UI.
        fs::rename(folder, retired(&s, id))?;
        index.remove(&(m.created_at, id));
        s.chat.briefing.cloud_changed.notify_one();
    }
    let result = fs::File::open(&s.dir)
        .and_then(|dir| dir.sync_all())
        .map_err(Failure::from)
        .and_then(|_| purge(&s, id));
    if let Err(e) = result {
        eprintln!("Arca meetings: recording cleanup pending ({})", e.0);
        return Ok(Json("cleanupPending"));
    }
    Ok(Json("deleted"))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, service_with};
    use super::*;
    use tempfile::tempdir;

    fn service(path: &FsPath) -> MeetingsApp {
        service_with(path, share::Share::new(Arc::new(share::Offline)))
    }

    #[test]
    fn deletion_guard_accepts_correction_files_and_refuses_arbitrary_data() {
        let tmp = tempdir().unwrap();
        let folder = tmp.path().join("m");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("meeting.json"), b"{}").unwrap();
        std::fs::write(folder.join("note-correction.json"), b"{}").unwrap();
        std::fs::write(folder.join("participants-user.json"), b"{}").unwrap();
        let correction_tmp = format!("note-correction.{}.tmp", Uuid::new_v4());
        std::fs::write(folder.join(&correction_tmp), b"{}").unwrap();
        let roster_tmp = format!("participants-user.{}.tmp", Uuid::new_v4());
        std::fs::write(folder.join(&roster_tmp), b"{}").unwrap();
        verify_folder(&folder).unwrap();
        // Everything else stays refused, so a delete never walks unknown data.
        std::fs::write(folder.join("unrecognized.txt"), b"nope").unwrap();
        assert!(verify_folder(&folder).is_err());
    }

    #[tokio::test]
    async fn deletion_removes_owned_files_and_blocks_sync_and_recovery_after_restart() {
        let tmp = tempdir().unwrap();
        let app = service(tmp.path());
        let mut m = fixture(&app);
        m.phase = Phase::Complete;
        notes::persist(&app, &mut m).unwrap();
        app.save(&m).unwrap();
        let id = m.id;
        let folder = app.folder(id);
        fs::write(folder.join("import.wav"), b"wav").unwrap();
        fs::write(
            folder.join("speaker-work-abcdefghijklmnopqrstuvwx.wav"),
            b"interrupted speaker pass",
        )
        .unwrap();
        fs::write(folder.join("share.json"), b"sent receipt").unwrap();
        fs::write(folder.join("diagram.json"), b"diagram").unwrap();
        snapshots::save(&app, id, 50, &[0xff, 0xd8, 0xff, 0xe0], "synthetic").unwrap();
        let sessions = OwnerSessions::open(&app.chat.state, "desktop").unwrap();
        let capture = sessions.create(&id.to_string()).unwrap();
        fs::write(capture.path().join("finished"), b"arca-audio-v1\n").unwrap();
        fs::create_dir(capture.path().join("part-1")).unwrap();
        fs::write(
            capture.path().join("part-1/microphone.caf"),
            b"synthetic capture",
        )
        .unwrap();
        let remaining = fixture(&app);
        app.save(&remaining).unwrap();
        let foreign_owner = OwnerSessions::open(&app.chat.state, "other-owner").unwrap();
        let foreign_capture = foreign_owner.create(&id.to_string()).unwrap();
        let workspace = app.chat.state.join("workspace.txt");
        fs::write(&workspace, b"keep").unwrap();

        let Json(state) = capture::command(
            State(app.clone()),
            Path("status".into()),
            Json(Choice::default()),
        )
        .await
        .unwrap();
        assert_eq!(state["recoverable"], false);
        assert_eq!(
            delete(State(app.clone()), Path(id)).await.unwrap().0,
            "deleted"
        );
        assert!(!folder.exists());
        assert!(!capture.path().exists());
        assert!(app.get(id).is_err());
        assert_eq!(fs::read_dir(retired(&app, id)).unwrap().count(), 0);
        assert_eq!(
            indexed_rows(&app, usize::MAX, "synthetic").unwrap().0.len(),
            0
        );
        assert_eq!(
            indexed_rows(&app, 3, "").unwrap().0[0]["id"],
            remaining.id.to_string()
        );
        assert_eq!(
            list(State(app.clone())).await.unwrap().0["meetings"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(foreign_capture.path().exists());
        assert_eq!(fs::read(workspace).unwrap(), b"keep");
        assert_eq!(app.brain().list_promises(None).unwrap().len(), 1);

        drop(app);
        let reopened = service(tmp.path());
        resume_deletions(&reopened).unwrap();
        assert!(is_deleted(&reopened, id).unwrap());
        let uid = id.to_string().to_uppercase();
        for request in [
            json!({"shareAuthorityV1":true,"op":"put","uid":uid,"base":null}),
            json!({"shareAuthorityV1":true,"op":"get","uid":uid,"rev":"old"}),
        ] {
            assert_eq!(
                sync::exchange(State(reopened.clone()), Json(request))
                    .await
                    .unwrap()
                    .0,
                json!({"conflict":true})
            );
        }
        let Json(state) = capture::command(
            State(reopened),
            Path("status".into()),
            Json(Choice::default()),
        )
        .await
        .unwrap();
        assert_eq!(state["recoverable"], false);
    }

    #[tokio::test]
    async fn deletion_refuses_busy_or_unrecognized_data_without_detaching_the_recording() {
        let tmp = tempdir().unwrap();
        let app = service(tmp.path());
        let m = fixture(&app);
        let id = m.id;
        app.save(&m).unwrap();
        let guard = app.worker.lock().await;
        assert!(delete(State(app.clone()), Path(id)).await.is_err());
        drop(guard);
        let folder = app.folder(id);
        let unknown = folder.join("user-workspace.txt");
        fs::write(&unknown, b"outside scope").unwrap();
        assert!(delete(State(app.clone()), Path(id)).await.is_err());
        assert_eq!(fs::read(&unknown).unwrap(), b"outside scope");
        fs::remove_file(unknown).unwrap();

        let sessions = OwnerSessions::open(&app.chat.state, "desktop").unwrap();
        let audio = sessions.create(&id.to_string()).unwrap();
        let unrelated = tmp.path().join("outside.txt");
        fs::write(&unrelated, b"keep").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&unrelated, audio.path().join("microphone.caf")).unwrap();
        #[cfg(not(unix))]
        fs::write(audio.path().join("outside.txt"), b"keep").unwrap();
        assert!(delete(State(app.clone()), Path(id)).await.is_err());
        assert!(app.get(id).is_ok());
        assert!(!is_deleted(&app, id).unwrap());
        assert_eq!(fs::read(unrelated).unwrap(), b"keep");
    }

    #[tokio::test]
    async fn startup_retries_an_interrupted_cleanup_without_recovering_audio() {
        let tmp = tempdir().unwrap();
        let app = service(tmp.path());
        let m = fixture(&app);
        let id = m.id;
        app.save(&m).unwrap();
        let sessions = OwnerSessions::open(&app.chat.state, "desktop").unwrap();
        let capture = sessions.create(&id.to_string()).unwrap();
        fs::write(
            capture.path().join("microphone.caf"),
            b"interrupted capture",
        )
        .unwrap();
        // Simulate power loss after the final manifest unlink but before rmdir.
        fs::remove_file(capture.path().join("microphone.caf")).unwrap();
        fs::remove_file(capture.path().join("session.json")).unwrap();
        fs::rename(app.folder(id), retired(&app, id)).unwrap();
        drop(app);
        let reopened = service(tmp.path());
        let Json(state) = capture::command(
            State(reopened.clone()),
            Path("status".into()),
            Json(Choice::default()),
        )
        .await
        .unwrap();
        assert_eq!(state["recoverable"], false);
        resume_deletions(&reopened).unwrap();
        assert!(!capture.path().exists());
        assert!(is_deleted(&reopened, id).unwrap());
        assert_eq!(fs::read_dir(retired(&reopened, id)).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn renamed_speakers_survive_export_and_local_recording_deletion() {
        let tmp = tempdir().unwrap();
        let app = service(tmp.path());
        let mut m = fixture(&app);
        m.phase = Phase::Complete;
        app.save(&m).unwrap();
        let detail = super::super::detail(State(app.clone()), Path(m.id), None)
            .await
            .unwrap()
            .0;
        let speaker = &detail["speakers"]["turns"][0];
        let rename = serde_json::from_value(json!({"revision":detail["speakers"]["revision"],"speakerId":speaker["id"],"name":"Rae"})).unwrap();
        let _ = speakers::rename(State(app.clone()), Path(m.id), Json(rename))
            .await
            .unwrap();
        write(
            &app.folder(m.id).join("meeting-conversation.json"),
            &json!({"turns":[]}),
        )
        .unwrap();
        let exported = text(State(app.clone()), Path(m.id), None).await.unwrap().0;
        assert_eq!(exported["segments"][0]["speaker"], "Rae");
        let display = super::super::detail(State(app.clone()), Path(m.id), None)
            .await
            .unwrap()
            .0;
        assert_eq!(display["meeting"]["segments"], exported["segments"]);
        assert_eq!(
            delete(State(app.clone()), Path(m.id)).await.unwrap().0,
            "deleted"
        );
        assert_eq!(fs::read_dir(retired(&app, m.id)).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn the_typed_draft_file_is_part_of_a_deletable_recording() {
        let tmp = tempdir().unwrap();
        let app = service(tmp.path());
        let m = fixture(&app);
        app.save(&m).unwrap();
        fs::write(app.folder(m.id).join("draft.json"), b"{\"text\":\"typed\"}").unwrap();
        fs::write(
            app.folder(m.id)
                .join("draft.0196e3c1-7a2b-7c30-9a1f-3b5d8e2f4a6b.tmp"),
            b"partial write",
        )
        .unwrap();
        verify_folder(&app.folder(m.id)).unwrap();
    }

    #[tokio::test]
    async fn row_text_read_never_starts_drawing_or_an_engine() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        let reply = text(State(s.clone()), Path(m.id), None).await.unwrap().0;
        assert_eq!(reply["segments"][0]["text"], "I will send the report.");
        assert_eq!(reply["notes"]["title"], "Review");
        assert!(s.drawing.lock().unwrap().is_empty());
        assert!(s.chat.engine.lock().await.is_none());
    }
}
