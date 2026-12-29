//! Audio-only retention. Recording audio is reclaimable once a meeting's words
//! are safely stored; the transcript, notes, participants, promises and the
//! Library entry always stay, and playback reports the audio as unavailable.
//! Measurement and cleanup only ever touch this owner's `<state>/meetings`
//! folders and the owner sessions directory, and every removal is validated
//! against the artifacts the app itself wrote.

use super::recording_tools::capture_sessions;
use super::*;
use arca_audio::{OwnerSessions, RecordingArtifacts};
use std::io::ErrorKind;

/// A retention period is a whole number of days up to ten years; 0 keeps audio
/// until the user cleans it.
const MAX_DAYS: u64 = 3650;
const DAY_MS: i64 = 86_400_000;
/// Bounds the preview of eligible audio; the totals still count every meeting.
const PREVIEW_ENTRIES: usize = 50;
const PASS_EVERY: Duration = Duration::from_secs(60 * 60);

pub(super) fn days(value: &Value) -> Result<u32> {
    let raw = value
        .as_u64()
        .filter(|raw| *raw <= MAX_DAYS)
        .ok_or(Failure("invalid audio retention"))?;
    Ok(raw as u32)
}

fn retention_days(s: &Meetings) -> Result<u32> {
    Ok(s.prefs()?.audio_retention_days)
}

#[derive(Clone)]
struct CaptureAudio {
    /// True when the finished session is fully this app's and can actually be
    /// removed (`verify_removable`): anything else keeps the meeting's audio.
    removable: bool,
    /// The validated track files only; unknown files are never measured.
    bytes: u64,
}

struct Audio {
    import_bytes: u64,
    capture: Option<CaptureAudio>,
}

impl Audio {
    fn total(&self) -> u64 {
        self.import_bytes + self.capture.as_ref().map(|c| c.bytes).unwrap_or_default()
    }
}

/// This owner's session folders, keyed by meeting id. Only sessions carrying
/// this owner's manifest are listed; another profile's recordings live under a
/// different owner key and never appear here. A session counts only when it is
/// finished with complete, verified tracks, and it is `removable` only when
/// every file in it is one the app wrote.
fn capture_audio(
    sessions: Option<&OwnerSessions>,
) -> Result<std::collections::HashMap<Uuid, CaptureAudio>> {
    let mut found = std::collections::HashMap::new();
    let Some(sessions) = sessions else {
        return Ok(found);
    };
    for candidate in sessions.candidates()? {
        let Ok(id) = Uuid::parse_str(&candidate.session_id) else {
            continue;
        };
        let mut audio = CaptureAudio {
            removable: false,
            bytes: 0,
        };
        if candidate.finished
            && let Ok(dir) = sessions.open_prepared(&candidate.session_id)
            && let Ok(artifacts) = RecordingArtifacts::open_finished(dir.path())
        {
            audio.bytes = artifacts
                .files
                .iter()
                .map(|file| fs::metadata(&file.path).map(|meta| meta.len()).unwrap_or(0))
                .sum();
            audio.removable = sessions.verify_removable(&candidate.session_id).is_ok();
        }
        found.insert(id, audio);
    }
    Ok(found)
}

/// The import copy is Arca's own file in the meeting folder: a regular file
/// owned like the folder, never a symlink or a file anywhere else.
pub(super) fn import_bytes(s: &Meetings, id: Uuid) -> Result<u64> {
    use std::os::unix::fs::MetadataExt;
    let folder = s.folder(id);
    let dir = match fs::symlink_metadata(&folder) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    let import = match fs::symlink_metadata(folder.join("import.wav")) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    if dir.is_dir() && import.is_file() && import.uid() == dir.uid() {
        return Ok(import.len());
    }
    Ok(0)
}

fn audio_of(
    s: &Meetings,
    id: Uuid,
    captures: &std::collections::HashMap<Uuid, CaptureAudio>,
) -> Result<Audio> {
    Ok(Audio {
        import_bytes: import_bytes(s, id)?,
        capture: captures.get(&id).cloned(),
    })
}

/// Audio may go only when the words are saved (finished transcript, or saved
/// notes), the meeting is older than the chosen period, its capture session is
/// finished and provably removable, and nothing about it is still live. With
/// no period chosen (0, "keep forever") nothing is ever eligible, so Clean now
/// and the automatic pass cannot delete under that setting. A synced replica
/// keeps whatever audio it has: its source device owns the recording. A Swift
/// archive copy keeps its audio until the owner deletes the local recording.
fn eligible(m: &Meeting, days: u32, audio: &Audio, active: Option<Uuid>) -> bool {
    if !matches!(m.phase, Phase::Complete | Phase::TranscriptReady) || m.segments.is_empty() {
        return false;
    }
    // The audio is the only copy of a part that has no transcript.
    if !m.missing.is_empty() {
        return false;
    }
    if m.relay.is_some() || m.is_swift_import() {
        return false;
    }
    // 0 is "keep forever": no age ever qualifies, so neither Clean now nor the
    // automatic pass deletes under that setting.
    if days == 0 || now() - m.created_at < i64::from(days) * DAY_MS {
        return false;
    }
    if audio
        .capture
        .as_ref()
        .is_some_and(|capture| !capture.removable)
    {
        return false;
    }
    if active.is_some_and(|recording| recording == m.id) {
        return false;
    }
    audio.total() > 0
}

fn entry(id: Uuid, m: &Meeting, bytes: u64, cleanable: bool) -> Value {
    json!({
        "id": id,
        "title": m.notes.as_ref().map(|n| n.title.as_str()),
        "createdAt": m.created_at,
        "bytes": bytes,
        "eligible": cleanable,
    })
}

fn measure_of(s: &Meetings) -> Result<Value> {
    let days = retention_days(s)?;
    let sessions = capture_sessions(s)?;
    let captures = capture_audio(sessions.as_ref())?;
    let active = s
        .capture
        .try_lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|recording| recording.position().0));
    let mut rows = vec![];
    let (mut audio_bytes, mut eligible_bytes, mut audio_meetings, mut eligible_meetings) =
        (0u64, 0u64, 0usize, 0usize);
    for id in s.ids()? {
        let Ok(m) = s.get(id) else { continue };
        let Ok(audio) = audio_of(s, id, &captures) else {
            continue;
        };
        let bytes = audio.total();
        if bytes == 0 {
            continue;
        }
        let cleanable = eligible(&m, days, &audio, active);
        audio_bytes += bytes;
        audio_meetings += 1;
        if cleanable {
            eligible_bytes += bytes;
            eligible_meetings += 1;
            rows.push(entry(id, &m, bytes, true));
        }
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row["createdAt"].as_i64()));
    Ok(json!({
        "audioBytes": audio_bytes,
        "eligibleBytes": eligible_bytes,
        "audioMeetings": audio_meetings,
        "eligibleMeetings": eligible_meetings,
        "entries": rows.into_iter().take(PREVIEW_ENTRIES).collect::<Vec<_>>(),
    }))
}

/// Removes the validated audio of one meeting: its owner capture session
/// first (strict validation refuses foreign files), then the import copy.
/// Nothing else in the meeting folder is touched.
fn remove_audio(
    s: &Meetings,
    id: Uuid,
    audio: &Audio,
    sessions: Option<&OwnerSessions>,
) -> Result<()> {
    if audio.capture.is_some() {
        sessions
            .ok_or(Failure("recording sessions are unavailable"))?
            .remove_recording(&id.to_string())?;
    }
    if audio.import_bytes > 0 {
        let import = s.folder(id).join("import.wav");
        if import_bytes(s, id)? == 0 {
            return Err(Failure("unexpected import audio"));
        }
        fs::remove_file(&import)?;
    }
    Ok(())
}

/// Runs under the worker, recording-action and speaker locks with the capture
/// slot held, so no transcription, speaker pass or capture races the removal.
fn clean_locked(s: &Meetings, active: Option<Uuid>) -> Result<Value> {
    let days = retention_days(s)?;
    let sessions = capture_sessions(s)?;
    let captures = capture_audio(sessions.as_ref())?;
    let mut report = json!({"removed": 0, "failed": 0, "bytesFreed": 0, "entries": []});
    for id in s.ids()? {
        let Ok(m) = s.get(id) else { continue };
        let Ok(audio) = audio_of(s, id, &captures) else {
            continue;
        };
        let bytes = audio.total();
        if !eligible(&m, days, &audio, active) {
            continue;
        }
        let outcome = match remove_audio(s, id, &audio, sessions.as_ref()) {
            Ok(()) => {
                report["removed"] = json!(report["removed"].as_u64().unwrap_or_default() + 1);
                report["bytesFreed"] =
                    json!(report["bytesFreed"].as_u64().unwrap_or_default() + bytes);
                "removed"
            }
            Err(e) => {
                eprintln!("Arca meetings: kept recording audio ({})", e.0);
                report["failed"] = json!(report["failed"].as_u64().unwrap_or_default() + 1);
                "failed"
            }
        };
        let mut row = entry(id, &m, bytes, true);
        row["outcome"] = json!(outcome);
        if let Some(entries) = report["entries"].as_array_mut() {
            entries.push(row);
        }
    }
    Ok(report)
}

/// The saved policy, applied on its own: the automatic pass. With no period
/// chosen it takes no lock at all. Like Clean now it never waits for a lock:
/// a live recording or a busy meeting job defers the pass, so it can never
/// hold one meeting lock while waiting for another.
fn apply(s: &MeetingsApp) -> Result<Value> {
    let none = || json!({"removed": 0, "failed": 0, "bytesFreed": 0, "entries": []});
    if retention_days(s)? == 0 {
        return Ok(none());
    }
    let Ok(slot) = s.capture.try_lock() else {
        return Ok(none());
    };
    if slot.is_some() {
        return Ok(none());
    }
    drop(slot);
    let (Ok(_worker), Ok(_action), Ok(_speakers)) = (
        s.worker.try_lock(),
        s.recording_action.try_lock(),
        s.speaker_worker.try_lock(),
    ) else {
        return Ok(none());
    };
    clean_locked(s, None)
}

pub(super) async fn measure(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    Ok(Json(measure_of(&s)?))
}

pub(super) async fn clean(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    // A live recording keeps the capture slot; refuse without holding it, so
    // frames keep being serviced while Settings reads the library. No race
    // against transcription, a manual recording action, or a speaker pass.
    let busy = || Failure("a recording operation is in progress");
    let slot = s.capture.try_lock().map_err(|_| busy())?;
    if slot.is_some() {
        return Err(busy());
    }
    drop(slot);
    let _worker = s.worker.try_lock().map_err(|_| busy())?;
    let _action = s.recording_action.try_lock().map_err(|_| busy())?;
    let _speakers = s.speaker_worker.try_lock().map_err(|_| busy())?;
    Ok(Json(clean_locked(&s, None)?))
}

/// Applies the saved policy at startup and then every hour, so a chosen
/// period also removes old audio without anyone opening Settings, and a pass
/// deferred by a busy lock runs again later.
pub(super) fn autorun(s: &MeetingsApp) {
    repeat(s, PASS_EVERY);
}

fn repeat(s: &MeetingsApp, period: Duration) -> tokio::task::JoinHandle<()> {
    let app = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(period);
        loop {
            tick.tick().await;
            match apply(&app) {
                Ok(report) if report["removed"].as_u64().unwrap_or_default() > 0 => {
                    eprintln!(
                        "Arca meetings: removed audio from {} recordings",
                        report["removed"]
                    );
                }
                Err(e) => eprintln!("Arca meetings: audio retention cleanup failed ({})", e.0),
                _ => {}
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, service_with};
    use super::*;
    use tempfile::tempdir;

    fn service(path: &FsPath) -> MeetingsApp {
        service_with(path, share::Share::new(Arc::new(share::Offline)))
    }

    fn age(m: &mut Meeting, days_ago: i64) {
        m.created_at = now() - days_ago * DAY_MS;
    }

    fn import_audio(s: &MeetingsApp, id: Uuid, bytes: &[u8]) {
        fs::write(s.folder(id).join("import.wav"), bytes).unwrap();
    }

    /// A CAF track exactly as capture writes it: the 68-byte header (caff
    /// magic, 16 kHz lpcm desc chunk, open data chunk) plus a PCM tail.
    fn caf_track() -> Vec<u8> {
        const SAMPLE_RATE: f64 = 16_000.0;
        let mut track = Vec::new();
        track.extend_from_slice(b"caff\x00\x01\x00\x00");
        track.extend_from_slice(b"desc");
        track.extend_from_slice(&32u64.to_be_bytes());
        track.extend_from_slice(&SAMPLE_RATE.to_be_bytes());
        track.extend_from_slice(b"lpcm");
        for field in [2u32, 2, 1, 1, 16] {
            track.extend_from_slice(&field.to_be_bytes());
        }
        track.extend_from_slice(b"data");
        track.extend_from_slice(&u64::MAX.to_be_bytes());
        track.extend_from_slice(&0u32.to_be_bytes());
        track.extend_from_slice(&[0u8; 4096]);
        track
    }

    fn finished_capture(s: &MeetingsApp, id: Uuid) {
        let sessions = OwnerSessions::open(&s.chat.state, "desktop").unwrap();
        let capture = sessions.create(&id.to_string()).unwrap();
        fs::write(capture.path().join("finished"), b"arca-audio-v1\n").unwrap();
        fs::create_dir(capture.path().join("part-1")).unwrap();
        fs::write(capture.path().join("part-1/microphone.caf"), caf_track()).unwrap();
    }

    fn unfinished_capture(s: &MeetingsApp, id: Uuid) {
        let sessions = OwnerSessions::open(&s.chat.state, "desktop").unwrap();
        let capture = sessions.create(&id.to_string()).unwrap();
        fs::create_dir(capture.path().join("part-1")).unwrap();
        fs::write(
            capture.path().join("part-1/microphone.caf"),
            b"open capture",
        )
        .unwrap();
    }

    fn set_retention(s: &MeetingsApp, days: u32) {
        write(
            &s.dir.join("preferences.json"),
            &json!({"disabled": false, "audioRetentionDays": days}),
        )
        .unwrap();
    }

    fn measure(s: &MeetingsApp) -> Value {
        measure_of(s).unwrap()
    }

    #[test]
    fn measure_counts_only_word_saved_audio_and_reports_eligibility() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 30);
        let mut old = fixture(&s);
        old.phase = Phase::Complete;
        age(&mut old, 40);
        s.save(&old).unwrap();
        import_audio(&s, old.id, b"old import audio");
        let mut recent = fixture(&s);
        recent.phase = Phase::Complete;
        age(&mut recent, 1);
        s.save(&recent).unwrap();
        import_audio(&s, recent.id, b"recent import audio");
        let mut failed = fixture(&s);
        failed.phase = Phase::Failed;
        failed.error = Some("engine offline".into());
        age(&mut failed, 40);
        s.save(&failed).unwrap();
        import_audio(&s, failed.id, b"failed keeps audio for retry");
        let mut words_only = fixture(&s);
        words_only.phase = Phase::TranscriptReady;
        age(&mut words_only, 39);
        s.save(&words_only).unwrap();
        finished_capture(&s, words_only.id);
        let mut unprocessed = fixture(&s);
        unprocessed.phase = Phase::Complete;
        unprocessed.segments = vec![];
        age(&mut unprocessed, 40);
        s.save(&unprocessed).unwrap();
        finished_capture(&s, unprocessed.id);

        let report = measure(&s);
        // Five meetings hold audio; the unprocessed one counts as audio but stays.
        assert_eq!(report["audioMeetings"], 5);
        assert_eq!(report["eligibleMeetings"], 2);
        let eligible = report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["eligible"] == true)
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            eligible,
            [words_only.id.to_string(), old.id.to_string()],
            "the finished transcript and the old complete are cleanable, newest first"
        );
        // The unprocessed meeting's verified track stays on disk and out of
        // the eligible total; only known audio is ever measured.
        assert_eq!(
            report["audioBytes"].as_u64().unwrap(),
            report["eligibleBytes"].as_u64().unwrap()
                + b"recent import audio".len() as u64
                + b"failed keeps audio for retry".len() as u64
                + (68 + 4096),
            "the unprocessed session's track stays out of the eligible total"
        );
    }

    #[tokio::test]
    async fn an_unfinished_capture_and_a_foreign_owner_are_never_cleanable() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut finalizing = fixture(&s);
        finalizing.phase = Phase::Complete;
        age(&mut finalizing, 30);
        s.save(&finalizing).unwrap();
        unfinished_capture(&s, finalizing.id);
        let mut finished = fixture(&s);
        finished.phase = Phase::Complete;
        age(&mut finished, 30);
        s.save(&finished).unwrap();
        finished_capture(&s, finished.id);
        let foreign = OwnerSessions::open(&s.chat.state, "other-owner").unwrap();
        let foreign_capture = foreign.create(&finished.id.to_string()).unwrap();
        fs::create_dir(foreign_capture.path().join("part-1")).unwrap();
        fs::write(
            foreign_capture.path().join("part-1/microphone.caf"),
            b"foreign",
        )
        .unwrap();

        let report = measure(&s);
        assert_eq!(
            report["eligibleMeetings"], 1,
            "only the finished own session"
        );
        let cleaned = apply(&s).unwrap();
        assert_eq!(cleaned["removed"], 1);
        assert_eq!(
            fs::read(foreign_capture.path().join("part-1/microphone.caf")).unwrap(),
            b"foreign",
            "another profile's media survives cleanup"
        );
    }

    #[tokio::test]
    async fn clean_removes_audio_and_keeps_the_words_and_library_entry() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 30);
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        age(&mut m, 31);
        notes::persist(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        let id = m.id;
        import_audio(&s, id, b"meeting audio");
        finished_capture(&s, id);
        snapshots::save(&s, id, 50, &[0xff, 0xd8, 0xff, 0xe0], "synthetic").unwrap();

        let report = clean(State(s.clone())).await.unwrap().0;
        assert_eq!(report["removed"], 1);
        assert!(s.folder(id).join("import.wav").symlink_metadata().is_err());
        let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop").unwrap();
        assert!(sessions.candidates().unwrap().is_empty());
        assert!(s.get(id).is_ok(), "the meeting itself stays");
        assert!(s.folder(id).join("meeting.json").exists());
        let listed = library(State(s.clone()), Query(LibraryQuery::default()))
            .await
            .unwrap()
            .0;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["id"], json!(id.to_string()));
        assert_eq!(s.brain().list_promises(None).unwrap().len(), 1);
        assert_eq!(snapshots::list(&s, id).len(), 1, "snapshots are not audio");
        // Playback is gone; the note and its speaker editing stay.
        let shown = detail(State(s.clone()), Path(id), None).await.unwrap().0;
        assert_eq!(shown["speakers"]["resplit"], json!("noAudio"));
        assert_eq!(shown["speakers"]["editable"], json!(true));
        let after = measure(&s);
        assert_eq!(after["audioBytes"], 0);
        assert_eq!(after["eligibleBytes"], 0);
    }

    #[tokio::test]
    async fn an_unfinished_or_foreign_session_is_never_eligible_and_clean_keeps_it() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut finalizing = fixture(&s);
        finalizing.phase = Phase::Complete;
        age(&mut finalizing, 30);
        s.save(&finalizing).unwrap();
        unfinished_capture(&s, finalizing.id);

        // An unfinished session is not audio yet: nothing measured, nothing removed.
        let report = measure(&s);
        assert_eq!(report["audioMeetings"], 0);
        let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop").unwrap();
        assert_eq!(sessions.candidates().unwrap().len(), 1);
        assert!(
            sessions
                .open_prepared(&finalizing.id.to_string())
                .unwrap()
                .path()
                .join("part-1/microphone.caf")
                .exists(),
            "the unfinished session is untouched"
        );

        // A finished session with a file Arca did not write is never marked
        // eligible, so cleanup never attempts (or fails) on it.
        let mut written = fixture(&s);
        written.phase = Phase::Complete;
        age(&mut written, 30);
        s.save(&written).unwrap();
        finished_capture(&s, written.id);
        let open = OwnerSessions::open(&s.chat.state, "desktop").unwrap();
        let dir = open.open_prepared(&written.id.to_string()).unwrap();
        fs::write(dir.path().join("user-notes.txt"), b"outside scope").unwrap();
        let report = measure(&s);
        assert_eq!(report["eligibleMeetings"], 0);
        assert_eq!(
            report["audioMeetings"], 1,
            "the known track is still measured"
        );
        let report = clean(State(s.clone())).await.unwrap().0;
        assert_eq!(report["removed"], 0);
        assert_eq!(report["failed"], 0);
        assert_eq!(
            fs::read(dir.path().join("user-notes.txt")).unwrap(),
            b"outside scope"
        );
        assert!(
            dir.path().join("part-1/microphone.caf").exists(),
            "the whole session survives"
        );
    }

    #[tokio::test]
    async fn clean_defers_while_a_recording_is_live_and_never_holds_the_capture_slot() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        age(&mut m, 30);
        s.save(&m).unwrap();
        import_audio(&s, m.id, b"live recording keeps this");
        *s.capture.lock().await = Some(capture::Active::occupying(m.id));

        // The explicit clean refuses while frames are being serviced.
        assert!(clean(State(s.clone())).await.is_err());
        // The automatic pass defers with an empty report.
        let deferred = apply(&s).unwrap();
        assert_eq!(deferred["removed"], 0);
        assert_eq!(
            fs::read(s.folder(m.id).join("import.wav")).unwrap(),
            b"live recording keeps this"
        );

        // Once the slot is free the same call goes through.
        *s.capture.lock().await = None;
        assert_eq!(clean(State(s)).await.unwrap().0["removed"], 1,);
    }

    #[tokio::test]
    async fn the_default_keep_forever_clean_removes_nothing() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        age(&mut m, 400);
        s.save(&m).unwrap();
        import_audio(&s, m.id, b"kept without a period");
        finished_capture(&s, m.id);

        // With the default (0, keep forever) nothing is eligible and an
        // explicit Clean now deletes nothing.
        assert_eq!(measure(&s)["eligibleMeetings"], 0);
        let report = clean(State(s.clone())).await.unwrap().0;
        assert_eq!(report["removed"], 0);
        assert_eq!(
            fs::read(s.folder(m.id).join("import.wav")).unwrap(),
            b"kept without a period"
        );
        let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop").unwrap();
        assert_eq!(sessions.candidates().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_synced_replica_never_loses_its_audio() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut replica = fixture(&s);
        replica.phase = Phase::Complete;
        age(&mut replica, 40);
        replica.relay = serde_json::from_value(json!({"wire": {}, "projection": {}})).unwrap();
        s.save(&replica).unwrap();
        import_audio(&s, replica.id, b"relayed audio stays");

        let report = measure(&s);
        assert_eq!(report["audioMeetings"], 1);
        assert_eq!(report["eligibleMeetings"], 0);
        apply(&s).unwrap();
        assert_eq!(
            fs::read(s.folder(replica.id).join("import.wav")).unwrap(),
            b"relayed audio stays",
            "the source device owns a replica's recording"
        );
    }

    #[tokio::test]
    async fn clean_refuses_to_run_while_a_recording_operation_is_busy() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        age(&mut m, 30);
        s.save(&m).unwrap();
        import_audio(&s, m.id, b"kept for now");
        let guard = s.worker.lock().await;
        assert!(clean(State(s.clone())).await.is_err());
        drop(guard);
        assert_eq!(clean(State(s)).await.unwrap().0["removed"], 1);
    }

    #[tokio::test]
    async fn the_saved_policy_runs_at_startup_and_zero_keeps_everything() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        age(&mut m, 8);
        s.save(&m).unwrap();
        import_audio(&s, m.id, b"old audio");
        apply(&s).unwrap();
        assert!(
            s.folder(m.id)
                .join("import.wav")
                .symlink_metadata()
                .is_err()
        );

        let mut keep = fixture(&s);
        keep.phase = Phase::Complete;
        age(&mut keep, 400);
        s.save(&keep).unwrap();
        import_audio(&s, keep.id, b"kept forever");
        set_retention(&s, 0);
        apply(&s).unwrap();
        assert_eq!(
            fs::read(s.folder(keep.id).join("import.wav")).unwrap(),
            b"kept forever"
        );
    }

    #[tokio::test]
    async fn the_automatic_pass_never_waits_on_a_meeting_lock() {
        use std::time::Duration;
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        age(&mut m, 30);
        s.save(&m).unwrap();
        import_audio(&s, m.id, b"old audio");
        s.set_model_call(|_| Ok("An answer.".into()));

        // A transcription resumed at startup holds the worker while the
        // automatic pass starts and a question takes the recording action.
        let transcription = s.worker.lock().await;
        let retention = tokio::spawn({
            let s = s.clone();
            async move { apply(&s).map(|report| report["removed"].clone()) }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let question: super::super::actions::Question = serde_json::from_value(
            json!({"id": Uuid::new_v4(), "after": null, "question": "Who sends it?"}),
        )
        .unwrap();
        let ask = tokio::spawn({
            let s = s.clone();
            async move {
                super::super::actions::ask(State(s), Path(m.id), None, Json(question))
                    .await
                    .map(|_| ())
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(transcription);

        let removed = tokio::time::timeout(Duration::from_secs(3), retention)
            .await
            .expect("the automatic pass defers instead of waiting")
            .unwrap()
            .unwrap();
        assert_eq!(removed, 0, "busy locks defer the pass");
        tokio::time::timeout(Duration::from_secs(3), ask)
            .await
            .expect("the question is never blocked by retention")
            .unwrap()
            .unwrap();
        // The next pass, with every lock free, applies the saved period.
        assert_eq!(apply(&s).unwrap()["removed"], 1);
    }

    #[tokio::test]
    async fn the_automatic_pass_repeats_after_a_deferred_start() {
        use std::time::Duration;
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        age(&mut m, 30);
        s.save(&m).unwrap();
        import_audio(&s, m.id, b"old audio");
        let import = s.folder(m.id).join("import.wav");

        // A resumed transcription defers the first pass.
        let transcription = s.worker.lock().await;
        let passes = repeat(&s, Duration::from_millis(20));
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(import.exists(), "a busy worker defers the pass");
        drop(transcription);

        let removed = tokio::time::timeout(Duration::from_secs(3), async {
            while import.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        passes.abort();
        assert!(removed.is_ok(), "a later pass applies the saved period");
    }

    #[test]
    fn the_preview_lists_eligible_audio_behind_newer_recordings() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 30);
        let mut old = fixture(&s);
        old.phase = Phase::Complete;
        age(&mut old, 45);
        s.save(&old).unwrap();
        import_audio(&s, old.id, b"old audio that Clean now removes");
        for _ in 0..PREVIEW_ENTRIES {
            let mut recent = fixture(&s);
            recent.phase = Phase::Complete;
            age(&mut recent, 2);
            s.save(&recent).unwrap();
            import_audio(&s, recent.id, b"recent audio");
        }
        let report = measure(&s);
        assert_eq!(report["audioMeetings"], PREVIEW_ENTRIES + 1);
        assert_eq!(report["eligibleMeetings"], 1);
        let shown = report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["eligible"] == true)
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(shown, [old.id.to_string()]);
    }

    #[test]
    fn a_failed_meeting_keeps_its_audio_for_retry() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        set_retention(&s, 7);
        let mut failed = fixture(&s);
        failed.phase = Phase::Failed;
        failed.segments = vec![];
        age(&mut failed, 30);
        s.save(&failed).unwrap();
        import_audio(&s, failed.id, b"retry needs this");
        let report = measure(&s);
        assert_eq!(report["eligibleMeetings"], 0);
        assert_eq!(
            fs::read(s.folder(failed.id).join("import.wav")).unwrap(),
            b"retry needs this"
        );
    }

    #[test]
    fn retention_days_parse_strictly() {
        assert_eq!(days(&json!(0)).unwrap(), 0);
        assert_eq!(days(&json!(90)).unwrap(), 90);
        assert_eq!(days(&json!(3650)).unwrap(), 3650);
        for bad in [
            json!(-1),
            json!(3651),
            json!("30"),
            json!(1.5),
            json!(null),
            json!(true),
        ] {
            assert!(days(&bad).is_err(), "{bad}");
        }
    }
}
