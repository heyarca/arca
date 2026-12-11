use super::*;
use arca_audio::{
    MonotonicClock, OwnerSessions, Recording,
    macos::{CoreAudioSystemAudio, CpalMicrophone},
};

pub(super) struct Active {
    id: Uuid,
    recording: Recording,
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

fn recorder(system: bool) -> Recording {
    Recording::new(
        Box::<CpalMicrophone>::default(),
        system.then(|| {
            Box::<CoreAudioSystemAudio>::default() as Box<dyn arca_audio::SystemAudioSource>
        }),
        Box::<MonotonicClock>::default(),
    )
}
pub(super) async fn command(
    State(s): State<MeetingsApp>,
    Path(action): Path<String>,
    Json(choice): Json<Choice>,
) -> Result<Json<Value>> {
    let mut slot = s.capture.lock().await;
    let sessions = OwnerSessions::open(&s.chat.state, "desktop")?;
    if action == "start" {
        if slot.is_some() {
            return Err(Failure("a recording is already active"));
        }
        let id = Uuid::new_v4();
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
        *slot = Some(Active {
            id,
            recording,
            system_audio,
        });
        s.live.begin(id);
        live::spawn(s.clone(), id);
        let app = s.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(25)).await;
                let mut guard = app.capture.lock().await;
                let Some(a) = guard.as_mut().filter(|a| a.id == id) else {
                    break;
                };
                if a.recording.poll().is_err() {
                    *guard = None;
                    drop(guard);
                    app.live.clear(id);
                    break;
                }
            }
        });
    } else if action == "stop" || action == "recover" {
        let id = if action == "recover" {
            if slot.is_some() {
                return Err(Failure("a recording is already active"));
            }
            let c = recoverable_sessions(&s, &sessions)?
                .into_iter()
                .next()
                .ok_or(Failure("no recoverable recording"))?;
            if !c.finished {
                let mut r = recorder(false);
                r.recover(&sessions.open_prepared(&c.session_id)?)?;
                r.stop()?;
            }
            Uuid::parse_str(&c.session_id).map_err(|_| Failure("invalid capture id"))?
        } else {
            let mut active = slot.take().ok_or(Failure("no active recording"))?;
            s.live.clear(active.id);
            active.recording.stop()?;
            active.id
        };
        fs::create_dir_all(s.folder(id))?;
        s.enqueue(id, choice)?;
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
        let recoverable = !recoverable_sessions(&s, &sessions)?.is_empty();
        json!({"phase":"idle","elapsedMs":0,"sessionId":null,"recoverable":recoverable,"live":null})
    };
    Ok(Json(state))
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
