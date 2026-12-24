use super::*;
use arca_audio::{
    MonotonicClock, OwnerSessions, Recording,
    macos::{CoreAudioSystemAudio, CpalMicrophone},
};

pub(super) struct Active {
    id: Uuid,
    recording: Recording,
    approval: scribe::Approval,
    /// What the recorder itself started with. False is the microphone-only
    /// fallback, reported to the person instead of a guessed status.
    system_audio: bool,
}
impl Active {
    /// The meeting this recording becomes, and how far into it the recording is now.
    pub(super) fn position(&self) -> (Uuid, u64) {
        (
            self.id,
            self.recording.snapshot().elapsed.as_millis() as u64,
        )
    }

    pub(super) fn id(&self) -> Uuid {
        self.id
    }

    pub(super) fn phase(&self) -> arca_audio::Phase {
        self.recording.snapshot().phase
    }

    #[cfg(test)]
    pub(super) fn occupying(id: Uuid) -> Self {
        Self {
            id,
            recording: recorder(false),
            approval: scribe::Approval::Local,
            system_audio: false,
        }
    }
}
/// Test hook: capture sources become fixtures.
pub(super) type RecorderFactory = Arc<dyn Fn(bool) -> Recording + Send + Sync>;

impl Meetings {
    #[cfg(test)]
    pub(super) fn set_capture_recorder(&self, make: RecorderFactory) {
        let _ = self.capture_recorder.set(make);
    }
}

fn local_day(timezone: &str, at_ms: i64) -> Option<String> {
    let zone = jiff::tz::TimeZone::get(timezone).ok()?;
    let at = jiff::Timestamp::from_millisecond(at_ms).ok()?;
    Some(at.to_zoned(zone).date().to_string())
}

fn recorder(system: bool) -> Recording {
    Recording::new(
        Box::<CpalMicrophone>::default(),
        system.then(|| {
            Box::<CoreAudioSystemAudio>::default() as Box<dyn arca_audio::SystemAudioSource>
        }),
        Box::<MonotonicClock>::default(),
    )
}
pub(super) async fn command_http(
    state: State<MeetingsApp>,
    action: Path<String>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    choice: Json<Choice>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    command(state, action, choice).await
}

pub(super) async fn command(
    State(s): State<MeetingsApp>,
    Path(action): Path<String>,
    Json(mut choice): Json<Choice>,
) -> Result<Json<Value>> {
    let mut slot = s.capture.lock().await;
    let sessions = OwnerSessions::open(&s.chat.state, "desktop")?;
    if action == "start" {
        if slot.is_some() {
            return Err(Failure("a recording is already active"));
        }
        let id = Uuid::new_v4();
        let transfer_admission = device::Admission::snapshot(&s);
        let approval = scribe::admit(&s, id, &choice)?;
        let dir = sessions.create(&id.to_string())?;
        let make = |system: bool| match s.capture_recorder.get() {
            Some(factory) => factory(system),
            None => recorder(system),
        };
        let mut system_audio = true;
        let mut recording = make(true);
        if recording.start(&dir).is_err() {
            system_audio = false;
            recording = make(false);
            if recording.start(&dir).is_err() {
                drop(recording);
                sessions.remove_empty_session(&id.to_string())?;
                return Err(Failure("microphone could not start"));
            }
        }
        if dir.mark_capture_started(now()).is_err() {
            eprintln!("Could not persist recording start time");
        }
        if transfer_admission.persist(&s, id).is_err() {
            eprintln!("Could not persist private transfer admission");
        }
        *slot = Some(Active {
            id,
            recording,
            approval,
            system_audio,
        });
        s.live.begin(id);
        live::spawn(s.clone(), id);
        let app = s.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(25)).await;
                if !poll(&app, id).await {
                    break;
                }
            }
        });
    } else if action == "stop" || action == "recover" {
        let (id, created_at, window, approval, labels) = if action == "recover" {
            if slot.is_some() {
                return Err(Failure("a recording is already active"));
            }
            let c = recoverable_sessions(&s, &sessions)?
                .into_iter()
                .next()
                .ok_or(Failure("no recoverable recording"))?;
            let id = Uuid::parse_str(&c.session_id).map_err(|_| Failure("invalid capture id"))?;
            let dir = sessions.open_prepared(&c.session_id)?;
            let window = dir.recording_window(!c.finished).unwrap_or_else(|_| {
                eprintln!("Could not recover recording timing");
                None
            });
            if !c.finished {
                let mut r = recorder(false);
                r.recover(&dir)?;
                r.stop()?;
            }
            let created_at = window.map_or_else(
                || {
                    c.created_at
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as i64
                },
                |window| window.started_at_ms,
            );
            (id, created_at, window, scribe::Approval::Local, Vec::new())
        } else {
            // A draft flush may finish after another control has stopped
            // this session and the user has already started a new one.
            let active = slot.as_ref().ok_or(Failure("no active recording"))?;
            if choice.expected_session_id.is_some_and(|id| id != active.id) {
                return Err(Failure(RECORDING_CHANGED));
            }
            let local = matches!(choice.transcription, scribe::Mode::Local);
            if local {
                auto_yes::set_private(&s, active.id, true)?;
            }
            let mut active = slot.take().ok_or(Failure("no active recording"))?;
            let labels = s.live.finish(active.id);
            if let Err(error) = active.recording.stop() {
                s.report(active.id, "interrupted");
                return Err(error.into());
            }
            let stopped_at = now();
            let window = sessions
                .open_prepared(&active.id.to_string())
                .and_then(|dir| dir.recording_window(false))
                .unwrap_or_else(|_| {
                    eprintln!("Could not read recording timing");
                    None
                });
            (
                active.id,
                stopped_at,
                window,
                if local {
                    scribe::Approval::Local
                } else {
                    active.approval
                },
                labels,
            )
        };
        // The page sends the day the button was pressed. "Tomorrow" counts from
        // the day the meeting began, also after midnight or a later recovery.
        let began = window
            .map(|window| window.started_at_ms)
            .or((action == "recover").then_some(created_at));
        if let Some(day) = began.and_then(|at| local_day(&choice.timezone, at)) {
            choice.date = day;
        }
        fs::create_dir_all(s.folder(id))?;
        s.enqueue(id, choice, created_at, window, approval, labels)?;
        return Ok(Json(json!(id)));
    } else if action == "pause" || action == "resume" {
        let a = slot.as_mut().ok_or(Failure("no active recording"))?;
        if action == "pause" {
            a.recording.pause()?;
            s.live.pause(a.id);
        } else {
            a.recording.resume()?
        }
    } else if action != "status" {
        return Err(Failure("unknown recording command"));
    }
    let state = if let Some(a) = slot.as_ref() {
        let snap = a.recording.snapshot();
        json!({"phase":format!("{:?}",snap.phase).to_lowercase(),"elapsedMs":snap.elapsed.as_millis(),"sessionId":a.id,"recoverable":false,"systemAudio":a.system_audio,"live":s.live.snapshot(a.id)})
    } else {
        let recoverable = recoverable_sessions(&s, &sessions)?.into_iter().next();
        json!({"phase":"idle","elapsedMs":0,"sessionId":null,"recoverable":recoverable.is_some(),"recoverableSessionId":recoverable.map(|c| c.session_id),"live":null})
    };
    Ok(Json(state))
}

async fn poll(app: &Meetings, id: Uuid) -> bool {
    let mut guard = app.capture.lock().await;
    let Some(active) = guard.as_mut().filter(|active| active.id == id) else {
        return false;
    };
    if active.recording.poll().is_err() {
        *guard = None;
        app.live.clear(id);
        app.report(id, "interrupted");
        return false;
    }
    true
}

pub(super) fn recoverable_sessions(
    s: &Meetings,
    sessions: &OwnerSessions,
) -> Result<Vec<arca_audio::SessionCandidate>> {
    let mut recoverable = Vec::new();
    for candidate in sessions.candidates()? {
        let id =
            Uuid::parse_str(&candidate.session_id).map_err(|_| Failure("invalid capture id"))?;
        if !recording_tools::is_deleted(s, id)?
            && !sessions.remove_empty_session(&candidate.session_id)?
            && (!candidate.finished || !s.folder(id).join("meeting.json").try_exists()?)
        {
            recoverable.push(candidate);
        }
    }
    recoverable.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then(a.session_id.cmp(&b.session_id))
    });
    Ok(recoverable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_audio::fake::{FixtureSource, ManualClock};
    use arca_audio::{
        AudioSource, CaptureGate, Channel, MicrophoneSource, RecordingArtifacts, SourceEvent,
        SystemAudioSource,
    };
    use std::io;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct BrokenSource;

    impl AudioSource for BrokenSource {
        fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
            Ok(())
        }
        fn start(&mut self) -> io::Result<()> {
            Err(io::Error::other("device refused"))
        }
        fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
            Ok(None)
        }
        fn stop(&mut self) {}
    }
    impl MicrophoneSource for BrokenSource {}
    impl SystemAudioSource for BrokenSource {}

    fn speech() -> FixtureSource {
        FixtureSource::new([vec![SourceEvent::Pcm(arca_audio::PcmPacket {
            sample_rate: 16000,
            channels: 1,
            samples: vec![0.1; 1600],
        })]])
    }

    /// The fake capture source of issue #286's acceptance: every start outcome
    /// (dual success, mic-only fallback, total failure) is driven from here.
    fn fixture_service(system_ok: bool, mic_ok: bool) -> (MeetingsApp, tempfile::TempDir) {
        let temp = tempfile::tempdir().unwrap();
        let s = super::super::tests::service_with(
            temp.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let counter = Arc::new(AtomicUsize::new(0));
        let attempts = counter.clone();
        s.set_capture_recorder(Arc::new(move |system: bool| {
            let attempt = attempts.fetch_add(1, Ordering::SeqCst);
            let microphone: Box<dyn MicrophoneSource> = if mic_ok {
                Box::new(speech())
            } else {
                Box::new(BrokenSource)
            };
            let system_audio: Option<Box<dyn SystemAudioSource>> = if !system {
                None
            } else if system_ok && attempt == 0 {
                Some(Box::new(speech()))
            } else {
                Some(Box::new(BrokenSource))
            };
            Recording::new(microphone, system_audio, Box::new(ManualClock::default()))
        }));
        (s, temp)
    }

    async fn run(app: &MeetingsApp, action: &str) -> Result<Json<Value>> {
        command(
            State(app.clone()),
            Path(action.to_owned()),
            Json(Choice::default()),
        )
        .await
    }

    /// The page sends the day the button was pressed.
    async fn run_on(app: &MeetingsApp, action: &str, date: &str) -> Result<Json<Value>> {
        let choice = json!({"date":date,"timezone":"Asia/Seoul"});
        command(
            State(app.clone()),
            Path(action.to_owned()),
            Json(serde_json::from_value(choice).unwrap()),
        )
        .await
    }

    #[tokio::test]
    async fn a_delayed_stop_cannot_end_a_new_session_or_quote_a_stale_draft() {
        let (app, _temp) = fixture_service(true, true);
        let _worker = app.worker.lock().await;
        let status = run(&app, "start").await.unwrap().0;
        let id = Uuid::parse_str(status["sessionId"].as_str().unwrap()).unwrap();
        assert!(poll(&app, id).await);
        fs::create_dir_all(app.folder(id)).unwrap();
        let path = app.folder(id).join("draft.json");
        let previous = json!({"text":"private typed text","includeInNotes":true});
        write(&path, &previous).unwrap();
        let stop = |expected| {
            command(
                State(app.clone()),
                Path("stop".into()),
                Json(
                    serde_json::from_value(json!({"expectedSessionId":expected,"omitDraft":true}))
                        .unwrap(),
                ),
            )
        };
        assert!(stop(Uuid::new_v4()).await.is_err());
        assert_eq!(run(&app, "status").await.unwrap().0["sessionId"], json!(id));
        assert_eq!(stop(id).await.unwrap().0, json!(id));
        assert_eq!(draft::load(&app, id).text, "private typed text");
        assert!(draft::for_notes(&app, id).is_empty());
        // A late autosave cannot turn consent back on, even after a restart.
        write(&path, &previous).unwrap();
        assert!(draft::for_notes(&app, id).is_empty());
        assert_eq!(
            draft::read(State(app.clone()), None, Path(id))
                .await
                .unwrap()
                .0["includeInNotes"],
            false
        );
    }

    #[test]
    fn empty_failed_captures_do_not_offer_recovery() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = OwnerSessions::open(temp.path(), "desktop").unwrap();
        let id = Uuid::new_v4().to_string();
        sessions.create(&id).unwrap();
        let s = super::super::tests::service_with(
            temp.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        assert!(recoverable_sessions(&s, &sessions).unwrap().is_empty());
        assert!(sessions.candidates().unwrap().is_empty());
    }

    fn set_pcm_end(dir: &arca_audio::SessionDir, ended_at_ms: u64) {
        let file = fs::File::options()
            .write(true)
            .open(dir.path().join("microphone.caf"))
            .unwrap();
        file.set_times(
            fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_millis(ended_at_ms)),
        )
        .unwrap();
    }

    #[tokio::test]
    async fn interruption_reports_once_and_recovers_the_original_pre_midnight_window() {
        let temp = tempfile::tempdir().unwrap();
        let app = super::super::tests::service_with(
            temp.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let _worker = app.worker.lock().await;
        let clock = ManualClock::default();
        let source_clock = clock.clone();
        app.set_capture_recorder(Arc::new(move |_| {
            Recording::new(Box::new(speech()), None, Box::new(source_clock.clone()))
        }));
        let status = run(&app, "start").await.unwrap().0;
        let id = Uuid::parse_str(status["sessionId"].as_str().unwrap()).unwrap();
        assert!(poll(&app, id).await);
        let sessions = OwnerSessions::open(&app.chat.state, "desktop").unwrap();
        let dir = sessions.open_prepared(&id.to_string()).unwrap();
        let midnight = 1_796_396_400_000u64;
        let start = midnight - 1_800_000;
        let end = midnight - 5_000;
        dir.mark_capture_started(start as i64).unwrap();
        set_pcm_end(&dir, end);
        clock.advance(Duration::from_secs(3));
        assert!(!poll(&app, id).await);
        assert!(!poll(&app, id).await);
        let status = run(&app, "status").await.unwrap().0;
        assert_eq!(status["phase"], "idle");
        assert_eq!(status["recoverableSessionId"], json!(id));
        let signals = app.meeting_events.lock().unwrap().clone();
        assert_eq!(signals.len(), 1);
        let signal: Value =
            serde_json::from_str(signals[0].strip_prefix("chat-event ").unwrap()).unwrap();
        assert_eq!(signal["outcome"], "interrupted");
        assert_eq!(signal["thread"], json!(id));
        // The wall clock of this recovery command is unrelated to the saved media.
        let recovered = run_on(&app, "recover", "2026-12-10").await.unwrap().0;
        assert_eq!(recovered, json!(id));
        let saved = app.get(id).unwrap();
        assert_eq!(saved.created_at, start as i64);
        // "Tomorrow" counts from the evening of the meeting, not from today.
        assert_eq!(saved.choice.date, "2026-12-04");
        assert_eq!(saved.recording_window.unwrap().ended_at_ms, end as i64);
        assert_eq!(run(&app, "status").await.unwrap().0["recoverable"], false);
    }

    #[tokio::test]
    async fn stopping_while_paused_keeps_stop_time_and_the_last_captured_end() {
        let temp = tempfile::tempdir().unwrap();
        let app = super::super::tests::service_with(
            temp.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let _worker = app.worker.lock().await;
        app.set_capture_recorder(Arc::new(|_| {
            Recording::new(Box::new(speech()), None, Box::<ManualClock>::default())
        }));
        let status = run(&app, "start").await.unwrap().0;
        let id = Uuid::parse_str(status["sessionId"].as_str().unwrap()).unwrap();
        assert!(poll(&app, id).await);
        let _ = run(&app, "pause").await.unwrap();
        // Resuming into an empty part does not overwrite the old audio boundary.
        let _ = run(&app, "resume").await.unwrap();
        let _ = run(&app, "pause").await.unwrap();
        let sessions = OwnerSessions::open(&app.chat.state, "desktop").unwrap();
        let dir = sessions.open_prepared(&id.to_string()).unwrap();
        let start = 1_796_394_600_000;
        let end = 1_796_396_400_000;
        dir.mark_capture_started(start).unwrap();
        set_pcm_end(&dir, end as u64);
        let before = now();
        let stopped = run_on(&app, "stop", "2026-12-05").await.unwrap().0;
        assert_eq!(stopped, json!(id));
        let saved = app.get(id).unwrap();
        assert!((before..=now()).contains(&saved.created_at));
        // It began before midnight, so that evening is the day of the meeting.
        assert_eq!(saved.choice.date, "2026-12-04");
        assert_eq!(
            saved.recording_window,
            Some(arca_audio::RecordingWindow {
                started_at_ms: start,
                ended_at_ms: end
            })
        );
    }

    #[tokio::test]
    async fn falling_back_to_microphone_only_is_reported_while_recording() {
        let (app, _temp) = fixture_service(false, true);
        let started = run(&app, "start").await.unwrap().0;
        // The recorder itself fell back; the status says so from the first read.
        assert_eq!(started["systemAudio"], false);
        assert_eq!(started["live"], serde_json::Value::Null);
        // Let the poll loop write the fixture frames, as a real recording would.
        tokio::time::sleep(Duration::from_millis(120)).await;
        let reopened = run(&app, "status").await.unwrap().0;
        assert_eq!(reopened["phase"], "recording");
        assert_eq!(reopened["systemAudio"], false);
        let Json(id) = run(&app, "stop").await.unwrap();
        // The audio captured before and during the fallback is preserved.
        let sessions = OwnerSessions::open(&app.chat.state, "desktop").unwrap();
        let dir = sessions.open_prepared(id.as_str().unwrap()).unwrap();
        let artifacts = RecordingArtifacts::open_finished(dir.path()).unwrap();
        assert!(
            artifacts
                .files
                .iter()
                .all(|file| file.channel == Channel::Microphone)
        );
        assert!(artifacts.files.iter().any(|file| file.frames >= 1600));
    }

    #[tokio::test]
    async fn dual_source_success_reports_system_audio() {
        let (app, _temp) = fixture_service(true, true);
        let started = run(&app, "start").await.unwrap().0;
        assert_eq!(started["systemAudio"], true);
        tokio::time::sleep(Duration::from_millis(120)).await;
        let Json(id) = run(&app, "stop").await.unwrap();
        let sessions = OwnerSessions::open(&app.chat.state, "desktop").unwrap();
        let dir = sessions.open_prepared(id.as_str().unwrap()).unwrap();
        let artifacts = RecordingArtifacts::open_finished(dir.path()).unwrap();
        for channel in [Channel::Microphone, Channel::SystemAudio] {
            assert!(artifacts.files.iter().any(|file| file.channel == channel));
        }
    }

    #[tokio::test]
    async fn total_microphone_failure_never_becomes_a_recording() {
        let (app, _temp) = fixture_service(false, false);
        assert!(run(&app, "start").await.is_err());
        let status = run(&app, "status").await.unwrap().0;
        assert_eq!(status["phase"], "idle");
        assert_eq!(status["sessionId"], serde_json::Value::Null);
        assert_eq!(status["live"], serde_json::Value::Null);
        let sessions = OwnerSessions::open(&app.chat.state, "desktop").unwrap();
        assert!(sessions.candidates().unwrap().is_empty());
    }
}
