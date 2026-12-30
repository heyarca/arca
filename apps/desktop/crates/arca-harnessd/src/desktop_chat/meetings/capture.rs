use super::*;
use arca_audio::{
    MonotonicClock, OwnerSessions, Phase, Recording, SessionDir,
    macos::{CoreAudioSystemAudio, CpalMicrophone},
};
use std::io;
use tokio::sync::oneshot;
use worker::{Action, Worker};

mod worker;

/// The notch waits 15 seconds for an answer, so this has to end before that.
const START_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });
/// System audio usually joins right behind the microphone. An answer that waits this long for it
/// does not have to begin with "microphone only".
const JOIN_GRACE: Duration = Duration::from_millis(400);
const PAUSE_LIMIT: Duration = Duration::from_secs(5);

// The app tells these and the ones in `refusal` apart by their text (localCapture in meetings.ts).
const ALREADY_RECORDING: Failure = Failure("a recording is already active");
const NOT_RECORDING: Failure = Failure("no active recording");

pub(super) struct Active {
    id: Uuid,
    worker: Worker,
    approval: scribe::Approval,
    ahead: Option<inference::ahead::Job>,
    /// Somebody ends it. It keeps the slot until its audio is saved or gone.
    ending: bool,
    // The capture slot owns this until recording stops or is interrupted, including while paused.
    _chat_activity: Option<super::super::idle::InFlight>,
}
impl Active {
    /// The meeting this recording becomes, and how far into it the recording is now.
    pub(super) fn position(&self) -> (Uuid, u64) {
        (self.id, self.worker.snapshot().elapsed.as_millis() as u64)
    }

    pub(super) fn id(&self) -> Uuid {
        self.id
    }

    pub(super) fn phase(&self) -> Phase {
        if self.ending {
            Phase::Stopping
        } else {
            self.worker.snapshot().phase
        }
    }

    #[cfg(test)]
    pub(super) fn occupying(id: Uuid) -> Self {
        Self {
            id,
            worker: Worker::idle(&recorder(false)),
            approval: scribe::Approval::Local,
            ahead: None,
            ending: false,
            _chat_activity: None,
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

/// Saves what an unfinished session holds, without opening a device.
fn finish_on_disk(directory: &SessionDir) -> io::Result<()> {
    let mut recording = recorder(false);
    recording.recover(directory)?;
    recording.stop().map(drop)
}

/// The shell tells the window and the notch, so both show at once what happened in the other.
fn announce() {
    println!("recording-changed");
}

/// What the person is told. The details are in the daemon log.
fn refusal(error: &io::Error) -> Failure {
    Failure(match error.kind() {
        io::ErrorKind::NotFound => "no microphone is available",
        io::ErrorKind::ResourceBusy => "the microphone is in use by another app",
        io::ErrorKind::PermissionDenied => "microphone access is denied",
        io::ErrorKind::Interrupted => "the recording was cancelled",
        _ => "microphone could not start",
    })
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
    Json(choice): Json<Choice>,
) -> Result<Json<Value>> {
    match action.as_str() {
        "start" => start(&s, choice).await?,
        "stop" => return stop(&s, choice).await,
        "recover" => return recover(&s, choice).await,
        "pause" => change(&s, Action::Pause).await?,
        "resume" => change(&s, Action::Resume).await?,
        "status" => {}
        _ => return Err(Failure("unknown recording command")),
    }
    status(&s).await
}

/// Nobody holds the slot while talking to a device, so this never waits for one.
async fn status(s: &MeetingsApp) -> Result<Json<Value>> {
    let slot = s.capture.lock().await;
    let state = if let Some(a) = slot.as_ref() {
        let snap = a.worker.snapshot();
        let phase = a.phase();
        // Before the microphone is heard there is nothing to say about the sources.
        let system_audio = (phase != Phase::Starting).then_some(snap.system_audio);
        // While it is saved or opened again, there is no microphone to unmute.
        let microphone_silent = phase == Phase::Recording && snap.microphone_silent;
        json!({"phase":format!("{phase:?}").to_lowercase(),"elapsedMs":snap.elapsed.as_millis(),"sessionId":a.id,"recoverable":false,"systemAudio":system_audio,"microphoneSilent":microphone_silent,"live":s.live.snapshot(a.id)})
    } else {
        let sessions = OwnerSessions::open(&s.chat.state, "desktop")?;
        let recoverable = recoverable_sessions(s, &sessions)?.into_iter().next();
        json!({"phase":"idle","elapsedMs":0,"sessionId":null,"recoverable":recoverable.is_some(),"recoverableSessionId":recoverable.map(|c| c.session_id),"live":null})
    };
    let mut state = state;
    state["speechDownload"] = inference::prefetch::progress(s).unwrap_or(Value::Null);
    Ok(Json(state))
}

/// Answers when the microphone was heard. A request that ends earlier, because it was cancelled or
/// nobody waits any more, takes the recording with it.
async fn start(s: &MeetingsApp, choice: Choice) -> Result<()> {
    let mut slot = s.capture.lock().await;
    if slot.is_some() {
        return Err(ALREADY_RECORDING);
    }
    let sessions = OwnerSessions::open(&s.chat.state, "desktop")?;
    let id = Uuid::new_v4();
    let transfer_admission = device::Admission::snapshot(s);
    let approval = scribe::admit(s, id, &choice)?;
    let dir = sessions.create(&id.to_string())?;
    let recording = match s.capture_recorder.get() {
        Some(factory) => factory(true),
        None => recorder(true),
    };
    let chat_activity = s.chat.idle.track();
    let capture_path = dir.path().to_owned();
    let worker = Worker::start(recording, dir)?;
    *slot = Some(Active {
        id,
        worker: worker.clone(),
        approval,
        ahead: None,
        ending: false,
        _chat_activity: Some(chat_activity),
    });
    drop(slot);
    announce();
    // Dropped together with this request.
    let (_asking, gone) = oneshot::channel();
    tokio::spawn(settle(
        s.clone(),
        id,
        worker,
        transfer_admission,
        capture_path,
        gone,
    ))
    .await
    .map_err(|_| Failure("microphone could not start"))?
}

/// Waits for the microphone, and takes back a start that failed or that nobody waits for.
async fn settle(
    s: MeetingsApp,
    id: Uuid,
    worker: Worker,
    transfer_admission: device::Admission,
    capture_path: PathBuf,
    mut gone: oneshot::Receiver<()>,
) -> Result<()> {
    let nobody_waits = || io::Error::new(io::ErrorKind::Interrupted, "Nobody waits for it");
    let mut started = tokio::select! {
        started = worker.started() => started,
        () = tokio::time::sleep(START_LIMIT) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "The microphone did not open in time",
        )),
        _ = &mut gone => Err(nobody_waits()),
    };
    if started.is_ok() {
        if let Some(active) = s
            .capture
            .lock()
            .await
            .as_mut()
            .filter(|active| active.id == id && !active.ending)
        {
            inference::prefetch::Prefetch::warm(&s, true);
            if matches!(active.approval, scribe::Approval::Local) {
                active.ahead = Some(inference::ahead::Job::start(s.clone(), capture_path));
            }
            s.live.begin(id);
            live::spawn(s.clone(), id);
            tokio::spawn(supervise(s.clone(), id, worker.clone()));
        }
        tokio::select! {
            () = worker.joined() => {}
            () = tokio::time::sleep(JOIN_GRACE) => {}
            _ = &mut gone => started = Err(nobody_waits()),
        }
    }
    if let Err(error) = started {
        eprintln!("Arca recording: could not start ({error})");
        withdraw(&s, id, &worker).await;
        return Err(refusal(&error));
    }
    // Only now, because it makes the folder of the meeting this recording becomes.
    if transfer_admission.persist(&s, id).is_err() {
        eprintln!("Could not persist private transfer admission");
    }
    Ok(())
}

/// Ends a recording that never really began, and leaves nothing of it behind.
async fn withdraw(s: &MeetingsApp, id: Uuid, worker: &Worker) {
    if let Some(active) = s.capture.lock().await.as_mut()
        && active.id == id
    {
        active.ending = true;
        s.prefetch.recording_ended();
    }
    worker.discard().await;
    let mut slot = s.capture.lock().await;
    if slot.take_if(|active| active.id == id).is_none() {
        return;
    }
    s.prefetch.recording_ended();
    s.live.clear(id);
    let removed = OwnerSessions::open(&s.chat.state, "desktop")
        .and_then(|sessions| sessions.remove_recording(&id.to_string()));
    if let Err(error) = removed {
        eprintln!("Arca recording: could not remove what a failed start left ({error})");
    }
    announce();
}

/// Passes on what happens to a recording, and lets go of it when its microphone is lost for good.
async fn supervise(s: MeetingsApp, id: Uuid, mut worker: Worker) {
    while worker.changed().await {
        announce();
    }
    let mut slot = s.capture.lock().await;
    if slot
        .take_if(|active| active.id == id && !active.ending)
        .is_none()
    {
        return;
    }
    s.prefetch.recording_ended();
    s.live.clear(id);
    if let Some(error) = worker.interruption() {
        eprintln!("Arca recording: interrupted ({error}). What was recorded is kept");
    }
    s.report(id, "interrupted");
    announce();
}

async fn stop(s: &MeetingsApp, choice: Choice) -> Result<Json<Value>> {
    let local = matches!(choice.transcription, scribe::Mode::Local);
    let mut slot = s.capture.lock().await;
    let active = slot
        .as_mut()
        .filter(|active| !active.ending)
        .ok_or(NOT_RECORDING)?;
    // A draft flush may finish after another control ended the earlier session.
    if choice.expected_session_id.is_some_and(|id| id != active.id) {
        return Err(Failure(RECORDING_CHANGED));
    }
    if local {
        auto_yes::set_private(s, active.id, true)?;
    }
    let (id, worker) = (active.id, active.worker.clone());
    let heard = active.phase() != Phase::Starting;
    active.ending = true;
    s.prefetch.recording_ended();
    drop(slot);
    announce();
    let s = s.clone();
    // On its own, so that it is also saved when whoever asked is gone.
    tokio::spawn(async move {
        if heard {
            save(&s, id, &worker, choice, local).await
        } else {
            withdraw(&s, id, &worker).await;
            Ok(Json(Value::Null))
        }
    })
    .await
    .map_err(|_| Failure("the recording could not be saved"))?
}

async fn save(
    s: &MeetingsApp,
    id: Uuid,
    worker: &Worker,
    mut choice: Choice,
    local: bool,
) -> Result<Json<Value>> {
    let session = OwnerSessions::open(&s.chat.state, "desktop")
        .and_then(|sessions| sessions.open_prepared(&id.to_string()));
    let saved = match session {
        Ok(dir) => worker.finish(&dir).await.map(|()| dir),
        Err(error) => {
            worker.discard().await;
            Err(error)
        }
    };
    let stopped_at = now();
    // Held until the meeting exists. Before that, status would offer to recover it.
    let mut slot = s.capture.lock().await;
    let active = slot
        .take_if(|active| active.id == id)
        .ok_or(NOT_RECORDING)?;
    s.prefetch.recording_ended();
    let capture = inference::ahead::Capture {
        labels: s.live.finish(id),
        transcript: active
            .ahead
            .map_or_else(Default::default, inference::ahead::Job::finish),
    };
    announce();
    let dir = saved.map_err(|error| {
        eprintln!("Arca recording: could not stop ({error}). What was recorded is kept");
        s.report(id, "interrupted");
        Failure("the recording could not be saved")
    })?;
    let window = dir.recording_window(false).unwrap_or_else(|_| {
        eprintln!("Could not read recording timing");
        None
    });
    let approval = if local {
        scribe::Approval::Local
    } else {
        active.approval
    };
    fs::create_dir_all(s.folder(id))?;
    // The page sends the day the button was pressed, which can be after midnight.
    if let Some(day) = window.and_then(|w| local_day(&choice.timezone, w.started_at_ms)) {
        choice.date = day;
    }
    s.enqueue(id, choice, stopped_at, window, approval, capture)?;
    // The first announce came before the row existed; this one lets the notch show "writing up" now.
    announce();
    Ok(Json(json!(id)))
}

async fn recover(s: &MeetingsApp, mut choice: Choice) -> Result<Json<Value>> {
    let slot = s.capture.lock().await;
    if slot.is_some() {
        return Err(ALREADY_RECORDING);
    }
    let sessions = OwnerSessions::open(&s.chat.state, "desktop")?;
    let c = recoverable_sessions(s, &sessions)?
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
        finish_on_disk(&dir).inspect_err(|error| {
            eprintln!("Arca recording: could not recover ({error})");
        })?;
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
    fs::create_dir_all(s.folder(id))?;
    if let Some(day) = local_day(&choice.timezone, created_at) {
        choice.date = day;
    }
    s.enqueue(
        id,
        choice,
        created_at,
        window,
        scribe::Approval::Local,
        Default::default(),
    )?;
    Ok(Json(json!(id)))
}

/// Pauses or resumes. The slot is free meanwhile, because both can wait for the audio server.
async fn change(s: &MeetingsApp, action: Action) -> Result<()> {
    let slot = s.capture.lock().await;
    let active = slot
        .as_ref()
        .filter(|active| !active.ending)
        .ok_or(NOT_RECORDING)?;
    let (id, worker) = (active.id, active.worker.clone());
    drop(slot);
    let resume = action == Action::Resume;
    let limit = if resume { START_LIMIT } else { PAUSE_LIMIT };
    let changed = tokio::time::timeout(limit, worker.ask(action))
        .await
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
    if let Err(error) = changed {
        let what = if resume { "resume" } else { "pause" };
        eprintln!("Arca recording: could not {what} ({error})");
        return Err(if resume {
            refusal(&error)
        } else {
            Failure("the recording could not be paused")
        });
    }
    if !resume {
        s.live.pause(id);
    }
    Ok(())
}

/// Sessions with audio that did not become a meeting yet, newest first. Call it only while nothing
/// records: it removes sessions without audio.
pub(super) fn recoverable_sessions(
    s: &Meetings,
    sessions: &OwnerSessions,
) -> Result<Vec<arca_audio::SessionCandidate>> {
    let mut recoverable = Vec::new();
    for candidate in sessions.candidates()? {
        let session = &candidate.session_id;
        let id = Uuid::parse_str(session).map_err(|_| Failure("invalid capture id"))?;
        if recording_tools::is_deleted(s, id)? {
            continue;
        }
        let waiting = if candidate.finished {
            !s.folder(id).join("meeting.json").try_exists()?
        } else {
            // One folder that cannot be cleaned up must not fail every status.
            !sessions.remove_empty_session(session).unwrap_or(false)
                && sessions.may_have_audio(session).unwrap_or(true)
        };
        if waiting {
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
        AudioSource, CaptureGate, Channel, MicrophoneSource, PcmPacket, RecordingArtifacts,
        SourceEvent, SystemAudioSource,
    };
    use std::sync::{Condvar, Mutex as SyncMutex};
    use std::time::Instant;

    fn speech() -> FixtureSource {
        FixtureSource::new([vec![SourceEvent::Pcm(arca_audio::PcmPacket {
            sample_rate: 16000,
            channels: 1,
            samples: vec![0.1; 1600],
        })]])
    }

    #[derive(Default)]
    struct Device {
        /// Core Audio holds it back while it opens.
        stuck: bool,
        /// It cannot be opened, or is lost when it runs.
        error: Option<io::ErrorKind>,
        /// It delivers digital silence, a second at a time so that no test has to wait for ten.
        muted: bool,
        opened: usize,
        closed: usize,
        ready: bool,
    }

    /// A microphone or system source that a test holds up, takes away and gives back. It delivers
    /// 100 ms with every other read.
    #[derive(Clone, Default)]
    struct Fake(Arc<(SyncMutex<Device>, Condvar)>);

    impl Fake {
        fn edit<T>(&self, change: impl FnOnce(&mut Device) -> T) -> T {
            let result = change(&mut self.0.0.lock().unwrap());
            self.0.1.notify_all();
            result
        }

        fn stuck() -> Self {
            let fake = Self::default();
            fake.edit(|device| device.stuck = true);
            fake
        }

        fn refusing(error: io::ErrorKind) -> Self {
            let fake = Self::default();
            fake.edit(|device| device.error = Some(error));
            fake
        }

        /// It lets the test's own thread go on, so nothing waits for it at the end.
        fn release(&self) {
            self.edit(|device| device.stuck = false);
        }
    }

    impl AudioSource for Fake {
        fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
            Ok(())
        }
        fn start(&mut self) -> io::Result<()> {
            self.edit(|device| device.opened += 1);
            let (device, changed) = &*self.0;
            let device = changed
                .wait_while(device.lock().unwrap(), |device| device.stuck)
                .unwrap();
            device.error.map_or(Ok(()), |error| Err(error.into()))
        }
        fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
            self.edit(|device| {
                if let Some(error) = device.error {
                    return Err(error.into());
                }
                device.ready = !device.ready;
                let samples = if device.muted {
                    vec![0.0; 16000]
                } else {
                    vec![0.1; 1600]
                };
                Ok(device.ready.then_some(SourceEvent::Pcm(PcmPacket {
                    sample_rate: 16000,
                    channels: 1,
                    samples,
                })))
            })
        }
        fn stop(&mut self) {
            self.edit(|device| device.closed += 1);
        }
    }
    impl MicrophoneSource for Fake {}
    impl SystemAudioSource for Fake {}

    /// Each recording takes the next pair of sources, and the last pair again and again.
    fn service(sources: &[(&Fake, Option<&Fake>)]) -> (MeetingsApp, tempfile::TempDir) {
        let temp = tempfile::tempdir().unwrap();
        let s = super::super::tests::service_with(
            temp.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let sources: Vec<_> = sources
            .iter()
            .map(|(mic, system)| ((*mic).clone(), system.cloned()))
            .collect();
        let next = SyncMutex::new(0);
        s.set_capture_recorder(Arc::new(move |_| {
            let mut next = next.lock().unwrap();
            let (mic, system) = sources[(*next).min(sources.len() - 1)].clone();
            *next += 1;
            Recording::new(
                Box::new(mic),
                system.map(|system| Box::new(system) as Box<dyn SystemAudioSource>),
                Box::<MonotonicClock>::default(),
            )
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

    #[tokio::test]
    async fn starting_and_stopping_capture_controls_engine_idle_reaping() {
        use crate::desktop_chat::idle::tests::{fixture, reap_after_hidden_timeout};

        let (_temp, chat, _db) = fixture().await;
        let app = super::super::tests::service_with_chat(
            chat.clone(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let _worker = app.worker.lock().await;
        app.set_capture_recorder(Arc::new(|_| {
            Recording::new(Box::new(speech()), None, Box::<ManualClock>::default())
        }));

        let started = run(&app, "start").await.unwrap().0;
        let id = Uuid::parse_str(started["sessionId"].as_str().unwrap()).unwrap();
        assert!(poll(&app, id).await);
        assert_eq!(run(&app, "status").await.unwrap().0["phase"], "recording");
        assert!(!reap_after_hidden_timeout(&chat).await);

        let stopped = run(&app, "stop").await.unwrap().0;
        assert_eq!(stopped, json!(id));
        assert!(reap_after_hidden_timeout(&chat).await);
    }

    async fn refused(app: &MeetingsApp, action: &str) -> &'static str {
        match run(app, action).await {
            Err(refusal) => refusal.0,
            Ok(Json(answer)) => panic!("{action} was not refused: {answer}"),
        }
    }

    /// Gives the recorder a moment, and says whether this recording still runs.
    async fn poll(app: &MeetingsApp, id: Uuid) -> bool {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let slot = app.capture.lock().await;
        slot.as_ref().is_some_and(|active| active.id == id)
    }

    async fn wait_for(app: &MeetingsApp, phase: &str) -> Value {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            let status = run(app, "status").await.unwrap().0;
            if status["phase"] == phase {
                return status;
            }
            assert!(Instant::now() < limit, "still {status}, not {phase}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn session_id(status: &Value) -> Uuid {
        Uuid::parse_str(status["sessionId"].as_str().unwrap()).unwrap()
    }

    fn sessions(app: &MeetingsApp) -> OwnerSessions {
        OwnerSessions::open(&app.chat.state, "desktop").unwrap()
    }

    fn saved(app: &MeetingsApp, id: &Value) -> RecordingArtifacts {
        let dir = sessions(app).open_prepared(id.as_str().unwrap()).unwrap();
        RecordingArtifacts::open_finished(dir.path()).unwrap()
    }

    fn interruptions(app: &MeetingsApp) -> Vec<Value> {
        let events = app.meeting_events.lock().unwrap().clone();
        events
            .iter()
            .map(|line| serde_json::from_str(line.strip_prefix("chat-event ").unwrap()).unwrap())
            .collect()
    }

    /// Nothing records, and nothing is left on disk or offered.
    async fn assert_nothing_left(app: &MeetingsApp) {
        let status = wait_for(app, "idle").await;
        assert_eq!(status["sessionId"], Value::Null);
        assert_eq!(status["live"], Value::Null);
        assert_eq!(status["recoverable"], false);
        assert_eq!(fs::read_dir(sessions(app).path()).unwrap().count(), 0);
        assert!(app.ids().unwrap().is_empty());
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
        let mic = Fake::default();
        let (app, _temp) = service(&[(&mic, None)]);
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

        // Finder leaves its own file in a folder someone looked at. It stays, and is not audio.
        let dir = sessions.create(&id).unwrap();
        fs::write(dir.path().join(".DS_Store"), b"Finder").unwrap();
        assert!(recoverable_sessions(&s, &sessions).unwrap().is_empty());
        assert!(dir.path().join(".DS_Store").exists());
        fs::write(dir.path().join("microphone.caf"), [0u8; 128]).unwrap();
        assert_eq!(recoverable_sessions(&s, &sessions).unwrap().len(), 1);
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
        let mic = Fake::default();
        let (app, _temp) = service(&[(&mic, None)]);
        let _worker = app.worker.lock().await;
        let id = session_id(&run(&app, "start").await.unwrap().0);
        assert!(poll(&app, id).await);
        // The microphone is unplugged, and does not come back.
        mic.edit(|device| device.error = Some(io::ErrorKind::NotFound));
        wait_for(&app, "recovering").await;
        let dir = sessions(&app).open_prepared(&id.to_string()).unwrap();
        let midnight = 1_796_396_400_000u64;
        let start = midnight - 1_800_000;
        let end = midnight - 5_000;
        dir.mark_capture_started(start as i64).unwrap();
        set_pcm_end(&dir, end);
        let status = wait_for(&app, "idle").await;
        assert!(mic.edit(|device| device.opened) > 2, "it was opened again");
        assert!(!poll(&app, id).await);
        assert_eq!(status["recoverableSessionId"], json!(id));
        let signals = interruptions(&app);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0]["outcome"], "interrupted");
        assert_eq!(signals[0]["thread"], json!(id));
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
        let id = session_id(&run(&app, "start").await.unwrap().0);
        assert!(poll(&app, id).await);
        let _ = run(&app, "pause").await.unwrap();
        // Resuming into an empty part does not overwrite the old audio boundary.
        let _ = run(&app, "resume").await.unwrap();
        let _ = run(&app, "pause").await.unwrap();
        let dir = sessions(&app).open_prepared(&id.to_string()).unwrap();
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
    async fn system_audio_that_never_opens_leaves_a_microphone_recording_that_says_so() {
        let (mic, system) = (Fake::default(), Fake::stuck());
        let (app, _temp) = service(&[(&mic, Some(&system))]);
        let _worker = app.worker.lock().await;
        let started = run(&app, "start").await.unwrap().0;
        assert_eq!(started["phase"], "recording");
        assert_eq!(started["systemAudio"], false);
        let _ = run(&app, "pause").await.unwrap();
        assert_eq!(run(&app, "status").await.unwrap().0["phase"], "paused");
        let _ = run(&app, "resume").await.unwrap();
        assert_eq!(wait_for(&app, "recording").await["systemAudio"], false);
        let id = run(&app, "stop").await.unwrap().0;
        let artifacts = saved(&app, &id);
        assert!(
            artifacts
                .files
                .iter()
                .all(|file| file.channel == Channel::Microphone && file.frames >= 1600)
        );
        assert!(interruptions(&app).is_empty());
        system.release();
    }

    #[tokio::test]
    async fn dual_source_success_reports_system_audio() {
        let (mic, system) = (Fake::default(), Fake::default());
        let (app, _temp) = service(&[(&mic, Some(&system))]);
        let _worker = app.worker.lock().await;
        let _ = run(&app, "start").await.unwrap();
        let limit = Instant::now() + Duration::from_secs(20);
        while run(&app, "status").await.unwrap().0["systemAudio"] != true {
            assert!(Instant::now() < limit, "system audio never joined");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let id = run(&app, "stop").await.unwrap().0;
        let artifacts = saved(&app, &id);
        for channel in [Channel::Microphone, Channel::SystemAudio] {
            assert!(artifacts.files.iter().any(|file| file.channel == channel));
        }
    }

    #[tokio::test]
    async fn each_microphone_failure_has_its_own_answer_and_leaves_nothing() {
        for (kind, message) in [
            (io::ErrorKind::NotFound, "no microphone is available"),
            (
                io::ErrorKind::ResourceBusy,
                "the microphone is in use by another app",
            ),
            (
                io::ErrorKind::PermissionDenied,
                "microphone access is denied",
            ),
            (io::ErrorKind::Other, "microphone could not start"),
        ] {
            let mic = Fake::refusing(kind);
            let (app, _temp) = service(&[(&mic, None)]);
            assert_eq!(refused(&app, "start").await, message);
            assert_nothing_left(&app).await;
            assert!(interruptions(&app).is_empty());
        }
    }

    #[tokio::test]
    async fn status_answers_during_a_start_and_a_cancel_leaves_nothing_even_later() {
        let (stuck, works) = (Fake::stuck(), Fake::default());
        let (app, _temp) = service(&[(&stuck, None), (&works, None)]);
        let _worker = app.worker.lock().await;
        let starting = tokio::spawn({
            let app = app.clone();
            async move { refused(&app, "start").await }
        });
        let status = wait_for(&app, "starting").await;
        assert_eq!(status["systemAudio"], Value::Null);
        assert_eq!(
            refused(&app, "start").await,
            "a recording is already active"
        );
        let cancelled = Instant::now();
        assert_eq!(run(&app, "stop").await.unwrap().0, Value::Null);
        assert_eq!(starting.await.unwrap(), "the recording was cancelled");
        assert!(cancelled.elapsed() < START_LIMIT, "it did not wait it out");
        assert_nothing_left(&app).await;

        // The next one works at once, whatever becomes of the first.
        let id = session_id(&run(&app, "start").await.unwrap().0);
        stuck.release();
        let limit = Instant::now() + Duration::from_secs(20);
        while stuck.edit(|device| device.closed) == 0 {
            assert!(Instant::now() < limit, "the late microphone stayed open");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(poll(&app, id).await);
        assert_eq!(fs::read_dir(sessions(&app).path()).unwrap().count(), 1);
        assert_eq!(run(&app, "stop").await.unwrap().0, json!(id));
        assert!(interruptions(&app).is_empty());
    }

    #[tokio::test]
    async fn a_microphone_that_settles_after_stop_does_not_request_a_model() {
        let mic = Fake::default();
        let (app, _temp) = service(&[(&mic, None)]);
        let id = Uuid::new_v4();
        let dir = sessions(&app).create(&id.to_string()).unwrap();
        let capture_path = dir.path().to_owned();
        let worker = Worker::start(app.capture_recorder.get().unwrap()(true), dir).unwrap();
        let mut active = Active::occupying(id);
        active.worker = worker.clone();
        *app.capture.lock().await = Some(active);
        worker.started().await.unwrap();
        assert_eq!(run(&app, "stop").await.unwrap().0, json!(id));
        let (_asking, gone) = oneshot::channel();
        settle(
            app.clone(),
            id,
            worker.clone(),
            device::Admission::snapshot(&app),
            capture_path,
            gone,
        )
        .await
        .unwrap();
        assert!(!app.prefetch.recording_requested());
    }

    #[tokio::test]
    async fn a_start_nobody_waits_for_never_becomes_a_hidden_recording() {
        let mic = Fake::stuck();
        let (app, _temp) = service(&[(&mic, None)]);
        // Over a real connection, because what matters is that the server notices the hang-up.
        let routes = Router::new()
            .route("/v3/meetings/capture/{action}", post(command_http))
            .with_state(app.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, routes).await });
        let mut caller = tokio::net::TcpStream::connect(address).await.unwrap();
        let request = concat!(
            "POST /v3/meetings/capture/start HTTP/1.1\r\n",
            "host: localhost\r\n",
            "content-type: application/json\r\n",
            "content-length: 2\r\n\r\n",
            "{}",
        );
        assert!(request.ends_with("\r\n\r\n{}"));
        assert!(
            request
                .lines()
                .take(4)
                .all(|line| request.contains(&format!("{line}\r\n")))
        );
        tokio::io::AsyncWriteExt::write_all(&mut caller, request.as_bytes())
            .await
            .unwrap();
        wait_for(&app, "starting").await;
        let hung_up = Instant::now();
        drop(caller);
        assert_nothing_left(&app).await;
        assert!(hung_up.elapsed() < START_LIMIT, "it only ran out of time");
        server.abort();
        mic.release();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_nothing_left(&app).await;
    }

    #[tokio::test]
    async fn a_start_that_takes_too_long_is_refused_and_taken_back() {
        let mic = Fake::stuck();
        let (app, _temp) = service(&[(&mic, None)]);
        assert_eq!(refused(&app, "start").await, "microphone could not start");
        assert_nothing_left(&app).await;
        mic.release();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_nothing_left(&app).await;
    }

    #[tokio::test]
    async fn a_microphone_that_comes_back_continues_the_same_recording() {
        let mic = Fake::default();
        let (app, _temp) = service(&[(&mic, None)]);
        let _worker = app.worker.lock().await;
        let id = session_id(&run(&app, "start").await.unwrap().0);
        mic.edit(|device| device.error = Some(io::ErrorKind::NotFound));
        let lost = wait_for(&app, "recovering").await;
        assert_eq!(lost["sessionId"], json!(id));
        mic.edit(|device| device.error = None);
        wait_for(&app, "recording").await;
        assert!(poll(&app, id).await);
        assert_eq!(run(&app, "stop").await.unwrap().0, json!(id));
        let parts: Vec<_> = saved(&app, &json!(id))
            .files
            .iter()
            .map(|file| file.part)
            .collect();
        assert_eq!(parts.len(), 2);
        assert!(interruptions(&app).is_empty());
    }

    #[tokio::test]
    async fn a_microphone_without_sound_is_news_and_the_recording_goes_on() {
        let mic = Fake::default();
        let (app, _temp) = service(&[(&mic, None)]);
        let _worker = app.worker.lock().await;
        let started = run(&app, "start").await.unwrap().0;
        assert_eq!(started["microphoneSilent"], false);
        let mut recorder = {
            let slot = app.capture.lock().await;
            slot.as_ref().unwrap().worker.clone()
        };
        for silent in [true, false, true] {
            mic.edit(|device| device.muted = silent);
            // The window and the notch are told, and do not have to find out at their next poll.
            while recorder.snapshot().microphone_silent != silent {
                let news = tokio::time::timeout(Duration::from_secs(20), recorder.changed());
                assert!(news.await.expect("nobody was told"));
            }
            let status = run(&app, "status").await.unwrap().0;
            assert_eq!(status["phase"], "recording");
            assert_eq!(status["microphoneSilent"], silent);
        }
        let paused = run(&app, "pause").await.unwrap().0;
        assert_eq!(paused["microphoneSilent"], false);
        let id = run(&app, "stop").await.unwrap().0;
        assert!(saved(&app, &id).elapsed() >= Duration::from_secs(20));
        assert_eq!(mic.edit(|device| device.opened), 1);
        assert!(interruptions(&app).is_empty());
    }

    #[tokio::test]
    async fn stop_saves_the_recording_while_its_microphone_is_stuck() {
        let mic = Fake::default();
        let (app, _temp) = service(&[(&mic, None)]);
        let _worker = app.worker.lock().await;
        let id = session_id(&run(&app, "start").await.unwrap().0);
        let _ = run(&app, "pause").await.unwrap();
        mic.edit(|device| device.stuck = true);
        let resuming = tokio::spawn({
            let app = app.clone();
            async move { refused(&app, "resume").await }
        });
        while mic.edit(|device| device.opened) < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(run(&app, "status").await.unwrap().0["phase"], "paused");
        assert_eq!(run(&app, "stop").await.unwrap().0, json!(id));
        let before = saved(&app, &json!(id));
        assert!(!before.files.is_empty());
        mic.release();
        assert_eq!(resuming.await.unwrap(), "microphone could not start");
        assert_eq!(
            saved(&app, &json!(id)),
            before,
            "nothing was written after it"
        );
        assert!(app.get(id).is_ok());
    }
}
