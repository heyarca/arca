use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use arca_audio::{
    AudioSource, CaptureGate, MicrophoneSource, PcmPacket, SAMPLE_RATE, SourceEvent,
    SystemAudioSource,
    fake::{FixtureSource, ManualClock},
};
use tempfile::tempdir;
use tokio::sync::{Notify, mpsc};

use super::*;

const OWNER: &str = "owner-a";
const OTHER_OWNER: &str = "owner-b";
const PACKET_FRAMES: usize = 1_600;
const ID_1: &str = "10000000-0000-4000-8000-000000000001";
const ID_2: &str = "20000000-0000-4000-8000-000000000002";

/// A run of 0.1 second packets, all of them ready at once.
fn packets(count: usize) -> Vec<SourceEvent> {
    (0..count)
        .map(|_| {
            SourceEvent::Pcm(PcmPacket {
                sample_rate: SAMPLE_RATE,
                channels: 1,
                samples: vec![0.25; PACKET_FRAMES],
            })
        })
        .collect()
}

fn sessions_dir(app_data: &Path) -> PathBuf {
    app_data
        .join("recordings")
        .join("owners")
        .join(OWNER)
        .join("sessions")
}

fn manifest_for(owner: &str) -> String {
    format!("{{\"formatVersion\":1,\"owner\":\"{owner}\"}}")
}

/// Seeds the owner's sessions tree with private directory modes, as the
/// service itself would create it.
fn seed_tree(app_data: &Path, owner: &str) -> PathBuf {
    let mut path = app_data.to_path_buf();
    for component in ["recordings", "owners", owner, "sessions"] {
        path.push(component);
        match std::fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => panic!("Could not seed {path:?}: {error}"),
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    path
}

fn seed_session(app_data: &Path, owner: &str, session_id: &str) -> PathBuf {
    let directory = seed_tree(app_data, owner).join(session_id);
    std::fs::create_dir(&directory).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(directory.join("session.json"), manifest_for(owner)).unwrap();
    directory
}

/// Seeds a crashed session that really holds audio, without a completion marker.
fn seed_crashed_audio(app_data: &Path, owner: &str, session_id: &str) {
    use arca_audio::Recording as AudioRecording;
    let directory = arca_audio::OwnerSessions::open(app_data, owner)
        .unwrap()
        .create(session_id)
        .unwrap();
    let mut recording = AudioRecording::new(
        Box::new(FixtureSource::new([packets(32)])),
        None,
        Box::new(ManualClock::default()),
    );
    recording.start(&directory).unwrap();
    recording.poll().unwrap();
    drop(recording);
}

/// Counts device prepare and start calls, so tests can assert devices never
/// opened.
#[derive(Clone, Default)]
struct CountingFixture {
    opens: Arc<AtomicUsize>,
    starts: Arc<AtomicUsize>,
}

impl AudioSource for CountingFixture {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        Ok(None)
    }
    fn stop(&mut self) {}
}

impl MicrophoneSource for CountingFixture {}
impl SystemAudioSource for CountingFixture {}

/// The microphone prepares but refuses to start, so the first attempt fails
/// after the session directory was created. System audio cannot fail a start.
#[derive(Default, Clone)]
struct FailingStartMicrophone {
    opens: Arc<AtomicUsize>,
}

impl AudioSource for FailingStartMicrophone {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        Ok(None)
    }
    fn stop(&mut self) {}
}

impl MicrophoneSource for FailingStartMicrophone {}

/// Three polls of 32 packets each. One poll takes everything that is ready.
struct PacedSpeech {
    ready: Vec<SourceEvent>,
    polls: usize,
}

impl AudioSource for PacedSpeech {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        self.ready = packets(32);
        self.polls = 2;
        Ok(())
    }
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        let event = self.ready.pop();
        if event.is_none() && self.polls > 0 {
            self.polls -= 1;
            self.ready = packets(32);
        }
        Ok(event)
    }
    fn stop(&mut self) {}
}

impl MicrophoneSource for PacedSpeech {}

fn paced_clock_and_factories() -> (ManualClock, SourceFactories) {
    let clock = ManualClock::default();
    let factories = factories(
        || {
            Box::new(PacedSpeech {
                ready: Vec::new(),
                polls: 0,
            })
        },
        || Box::new(FixtureSource::new([] as [Vec<SourceEvent>; 0])),
        &clock,
        fixed_permission(true),
    );
    (clock, factories)
}

/// The tap flips the account during its prepare (so the flip lands inside
/// whatever device-open is running at that moment) and serves one packet run
/// so the recording keeps real audio.
#[derive(Clone)]
struct FlipGateOnPrepare {
    gate: GateCell,
    switch: GateSwitch,
    opens: Arc<AtomicUsize>,
    pending: VecDeque<SourceEvent>,
    flip_at_prepare: usize,
    refills: Arc<Vec<Vec<SourceEvent>>>,
}

#[derive(Clone, Copy)]
enum GateSwitch {
    SwitchAccount,
    SignOut,
    RelinkOwner,
}

impl FlipGateOnPrepare {
    /// The switch fires and the per-prepare refill queues starting at
    /// `flip_at_prepare` (0 = the first prepare this fixture serves).
    fn serving(
        gate: GateCell,
        switch: GateSwitch,
        flip_at_prepare: usize,
        refills: Vec<Vec<SourceEvent>>,
    ) -> Self {
        Self {
            gate,
            switch,
            opens: Arc::new(AtomicUsize::new(0)),
            pending: VecDeque::new(),
            flip_at_prepare,
            refills: Arc::new(refills),
        }
    }
}

impl AudioSource for FlipGateOnPrepare {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        // The per-prepare refill queues before the switch fires at
        // `flip_at_prepare` (0 = the first prepare this fixture serves).
        let prepare = self.opens.fetch_add(1, Ordering::SeqCst);
        if let Some(refill) = self.refills.get(prepare) {
            for event in refill.iter().cloned() {
                self.pending.push_back(event);
            }
        }
        if prepare >= self.flip_at_prepare {
            match self.switch {
                GateSwitch::SwitchAccount => self.gate.link(OTHER_OWNER),
                GateSwitch::SignOut => self.gate.unlink(),
                GateSwitch::RelinkOwner => {
                    self.gate.unlink();
                    self.gate.link(OWNER);
                }
            }
        }
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        Ok(self.pending.pop_front())
    }
    fn stop(&mut self) {}
}

impl MicrophoneSource for FlipGateOnPrepare {}
impl SystemAudioSource for FlipGateOnPrepare {}

/// Serves its packets, then flips the account on the first empty read, so the
/// account changes while the stop's finalization runs.
#[derive(Clone)]
struct FlipThenSilence {
    gate: GateCell,
    pending: VecDeque<SourceEvent>,
}

impl FlipThenSilence {
    fn new(gate: GateCell, packets: Vec<SourceEvent>) -> Self {
        Self {
            gate,
            pending: packets.into(),
        }
    }
}

impl AudioSource for FlipThenSilence {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        if let Some(event) = self.pending.pop_front() {
            return Ok(Some(event));
        }
        self.gate.link(OTHER_OWNER);
        Ok(None)
    }
    fn stop(&mut self) {}
}

impl MicrophoneSource for FlipThenSilence {}

/// The microphone prepare blocks until the test releases it, so a test can
/// hold device admission open across a shutdown.
#[derive(Clone, Default)]
struct BlockingPrepareFixture {
    opens: Arc<AtomicUsize>,
    starts: Arc<AtomicUsize>,
    release: Arc<Mutex<Option<std::sync::mpsc::Receiver<()>>>>,
}

impl AudioSource for BlockingPrepareFixture {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        if let Some(receiver) = self.release.lock().unwrap().take() {
            let _ = receiver.recv();
        }
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        Ok(None)
    }
    fn stop(&mut self) {}
}

impl MicrophoneSource for BlockingPrepareFixture {}
impl SystemAudioSource for BlockingPrepareFixture {}

/// A permission prompt the test answers explicitly; unanswered prompts park
/// the start exactly like a pending TCC dialog.
#[derive(Clone, Default)]
struct PermissionHook {
    answer: Arc<Mutex<Option<Result<(), RecordingError>>>>,
    release: Arc<Notify>,
}

impl PermissionHook {
    fn answer_with(&self, result: Result<(), RecordingError>) {
        *self.answer.lock().unwrap() = Some(result);
        self.release.notify_one();
    }

    fn check(&self) -> PermissionCheck {
        let hook = self.clone();
        Arc::new(move || {
            let hook = hook.clone();
            Box::pin(async move {
                if hook.answer.lock().unwrap().is_none() {
                    hook.release.notified().await;
                }
                hook.answer
                    .lock()
                    .unwrap()
                    .clone()
                    .expect("The permission answer is set")
            }) as PermissionFuture
        })
    }
}

fn fixed_permission(permitted: bool) -> PermissionCheck {
    Arc::new(move || {
        let permitted = permitted;
        Box::pin(async move {
            if permitted {
                Ok(())
            } else {
                Err(RecordingError::MicrophoneDenied)
            }
        }) as PermissionFuture
    })
}

/// The linked owner, switchable mid-test to model sign-out and switching.
/// The generation advances on every link and unlink, exactly like the real
/// owner fence, so masked state carries a comparable value while unlinked.
#[derive(Clone, Default)]
struct GateCell(Arc<Mutex<GateState>>);

#[derive(Clone)]
struct GateState {
    lease: Option<OwnerLease>,
    generation: u64,
    reads: Arc<AtomicUsize>,
}

impl Default for GateState {
    fn default() -> Self {
        // The first link lands on generation 11, matching the assertions.
        Self {
            lease: None,
            generation: 10,
            reads: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl GateCell {
    fn link(&self, owner: &str) {
        let mut state = self.0.lock().unwrap();
        state.generation += 1;
        state.lease = Some(OwnerLease {
            owner: owner.to_owned(),
            generation: state.generation,
        });
    }

    fn unlink(&self) {
        let mut state = self.0.lock().unwrap();
        state.generation += 1;
        state.lease = None;
    }

    fn reads(&self) -> usize {
        self.0.lock().unwrap().reads.load(Ordering::SeqCst)
    }

    fn gate(&self) -> OwnerGate {
        let cell = Arc::clone(&self.0);
        Arc::new(move || {
            let state = cell.lock().unwrap();
            state.reads.fetch_add(1, Ordering::SeqCst);
            GateView {
                lease: state.lease.clone(),
                generation: state.generation,
            }
        })
    }
}

fn factories(
    microphone: impl Fn() -> Box<dyn MicrophoneSource> + Send + Sync + 'static,
    system_audio: impl Fn() -> Box<dyn SystemAudioSource> + Send + Sync + 'static,
    clock: &ManualClock,
    permission: PermissionCheck,
) -> SourceFactories {
    let cloned_clock = clock.clone();
    SourceFactories {
        microphone: Arc::new(microphone),
        system_audio: Arc::new(system_audio),
        clock: Arc::new(move || Box::new(cloned_clock.clone())),
        microphone_permission: permission,
    }
}

fn speech_clock_and_factories(
    permitted: bool,
    runs: Vec<Vec<SourceEvent>>,
) -> (ManualClock, SourceFactories) {
    let clock = ManualClock::default();
    let speech = Arc::new(runs);
    let factories = factories(
        move || Box::new(FixtureSource::new(speech.as_ref().clone())),
        || Box::new(FixtureSource::new([] as [Vec<SourceEvent>; 0])),
        &clock,
        fixed_permission(permitted),
    );
    (clock, factories)
}

fn service(
    app_data: &Path,
    factories: SourceFactories,
    gate: &GateCell,
) -> (
    Arc<RecordingService>,
    mpsc::UnboundedReceiver<RecordingStateChanged>,
) {
    let (events, receiver) = mpsc::unbounded_channel();
    (
        Arc::new(RecordingService::new(
            app_data.to_path_buf(),
            factories,
            gate.gate(),
            events,
        )),
        receiver,
    )
}

fn drain_events(
    events: &mut mpsc::UnboundedReceiver<RecordingStateChanged>,
) -> Vec<RecordingStateChanged> {
    let mut received = Vec::new();
    while let Ok(event) = events.try_recv() {
        received.push(event);
    }
    received
}

fn service_with_gate(
    app_data: &Path,
    factories: SourceFactories,
    gate: OwnerGate,
) -> (
    Arc<RecordingService>,
    mpsc::UnboundedReceiver<RecordingStateChanged>,
) {
    let (events, receiver) = mpsc::unbounded_channel();
    (
        Arc::new(RecordingService::new(
            app_data.to_path_buf(),
            factories,
            gate,
            events,
        )),
        receiver,
    )
}

/// A gate that answers `first` for the first `flip_at` reads and `then`
/// afterwards, so tests can flip the account between two internal reads.
fn flipping_gate(first: OwnerLease, then: OwnerLease, flip_at: usize) -> OwnerGate {
    let calls = Arc::new(AtomicUsize::new(0));
    Arc::new(move || {
        let n = calls.fetch_add(1, Ordering::SeqCst);
        let lease = if n < flip_at {
            first.clone()
        } else {
            then.clone()
        };
        let generation = lease.generation;
        GateView {
            lease: Some(lease),
            generation,
        }
    })
}

fn lease(owner: &str, generation: u64) -> OwnerLease {
    OwnerLease {
        owner: owner.to_owned(),
        generation,
    }
}

/// Waits until a spawned start has reserved its session.
async fn until_starting(service: &RecordingService) {
    for _ in 0..200 {
        if service.status().phase == RecordingPhase::Starting {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("The start never reserved its session");
}
#[tokio::test]
async fn start_publishes_events_with_increasing_elapsed() {
    let root = tempdir().unwrap();
    let (clock, factories) = paced_clock_and_factories();
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, mut events) = service(root.path(), factories, &gate);
    let started = service.start(false).await.unwrap();
    assert_eq!(started.phase, RecordingPhase::Starting);
    let session = started.session_id.expect("A started session has an id");

    for expected in [3_200, 6_400, 9_600] {
        clock.advance(Duration::from_millis(100));
        service.poll_tick().await;
        let status = service.status();
        assert_eq!(status.session_id.as_deref(), Some(session.as_str()));
        assert_eq!(status.phase, RecordingPhase::Recording);
        assert_eq!(status.elapsed_ms, expected);
    }

    // The first poll already delivered frames, so the worker publishes the
    // open recording directly; start's own reply carried the Starting phase.
    let received = drain_events(&mut events);
    assert_eq!(
        received.first().map(|event| event.phase),
        Some(RecordingPhase::Recording)
    );
    assert!(
        received
            .windows(2)
            .all(|pair| pair[0].elapsed_ms <= pair[1].elapsed_ms),
        "elapsed time never rewinds: {received:?}"
    );
    assert_eq!(received.last().map(|event| event.elapsed_ms), Some(9_600));
}

#[tokio::test]
async fn pause_freezes_elapsed_and_resume_keeps_counting() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32), packets(16)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, mut events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    assert_eq!(service.status().elapsed_ms, 3_200);

    let paused = service.pause().await.unwrap();
    assert_eq!(paused.phase, RecordingPhase::Paused);
    clock.advance(Duration::from_secs(30));
    service.poll_tick().await;
    assert_eq!(service.status().elapsed_ms, 3_200);
    assert_eq!(
        drain_events(&mut events).last().map(|event| event.phase),
        Some(RecordingPhase::Paused)
    );

    let resumed = service.resume().await.unwrap();
    assert_eq!(resumed.phase, RecordingPhase::Recovering);
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    let status = service.status();
    assert_eq!(status.phase, RecordingPhase::Recording);
    assert_eq!(status.elapsed_ms, 4_800);
    assert_eq!(
        drain_events(&mut events)
            .last()
            .map(|event| event.elapsed_ms),
        Some(4_800)
    );
}

#[tokio::test]
async fn stop_returns_the_session_and_writes_the_finished_marker() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, mut events) = service(root.path(), factories, &gate);
    let started = service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;

    let session = service
        .stop()
        .await
        .unwrap()
        .expect("The linked owner sees the finished session id");
    assert_eq!(Some(&session), started.session_id.as_ref());
    let directory = sessions_dir(root.path()).join(&session);
    assert!(directory.join("finished").is_file());
    let status = service.status();
    assert_eq!(status.phase, RecordingPhase::Finished);
    assert_eq!(status.elapsed_ms, 3_200);
    assert_eq!(status.session_id.as_deref(), Some(session.as_str()));
    assert!(!status.recoverable);
    // The worker publishes the finished state on its next step.
    service.poll_tick().await;
    assert_eq!(
        drain_events(&mut events).last().map(|event| event.phase),
        Some(RecordingPhase::Finished)
    );

    assert!(service.pause().await.is_err());
    assert!(service.resume().await.is_err());
    assert!(service.stop().await.unwrap_err() == RecordingError::NoRecording);
}

#[tokio::test]
async fn second_start_while_a_recording_is_active_is_refused() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32), packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let started = service.start(false).await.unwrap();
    assert!(service.start(true).await.unwrap_err() == RecordingError::AlreadyRecording);
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    let status = service.status();
    assert_eq!(status.session_id, started.session_id);
    assert_eq!(status.elapsed_ms, 3_200);
    let session_directories = std::fs::read_dir(sessions_dir(root.path()))
        .unwrap()
        .count();
    assert_eq!(session_directories, 1);
}

#[tokio::test]
async fn start_requires_the_linked_sign_in() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    let (service, _events) = service(root.path(), factories, &gate);
    assert!(service.start(false).await.unwrap_err() == RecordingError::NotLinked);
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    assert!(!service.status().recoverable);
    assert!(service.recover().await.unwrap_err() == RecordingError::NotLinked);
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn denied_microphone_permission_is_reported_before_capture() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(false, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    assert!(service.start(false).await.unwrap_err() == RecordingError::MicrophoneDenied);
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn system_audio_failure_keeps_the_microphone_recording() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let speech = Arc::new(vec![packets(32)]);
    let factories = factories(
        move || Box::new(FixtureSource::new(speech.as_ref().clone())),
        || Box::new(BrokenSystemAudio),
        &clock,
        fixed_permission(true),
    );
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    // System audio joins on its own, so a broken tap no longer fails the start.
    service.start(true).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    let status = service.status();
    assert_eq!(status.phase, RecordingPhase::Recording);
    assert_eq!(status.elapsed_ms, 3_200);
    let session = status.session_id.expect("The microphone session is active");
    let directory = sessions_dir(root.path()).join(&session);
    assert!(directory.join("microphone.caf").is_file());
    assert!(!directory.join("systemAudio.caf").exists());
    assert_eq!(
        std::fs::read_dir(sessions_dir(root.path()))
            .unwrap()
            .count(),
        1
    );
}

struct BrokenSystemAudio;

impl AudioSource for BrokenSystemAudio {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        Err(io::Error::other("Synthetic tap failure"))
    }
    fn start(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        Ok(None)
    }
    fn stop(&mut self) {}
}

impl SystemAudioSource for BrokenSystemAudio {}
#[tokio::test]
async fn recover_finalizes_a_crashed_session() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (captured, _events) = service(root.path(), factories, &gate);
    captured.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    captured.poll_tick().await;
    // Simulate a process kill: the active recording is dropped without stop,
    // leaving the manifest and audio in the owner's sessions directory.
    let session = captured.status().session_id.expect("The session is active");
    drop(captured);
    let directory = sessions_dir(root.path()).join(&session);
    assert!(!directory.join("finished").exists());
    assert!(directory.join("session.json").is_file());

    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let (recovery, mut events) = service(root.path(), factories, &gate);
    recovery.poll_tick().await;
    assert!(recovery.status().recoverable);
    assert_eq!(recovery.recover().await.unwrap(), session);
    assert!(directory.join("finished").is_file());
    recovery.poll_tick().await;
    let status = recovery.status();
    assert_eq!(status.phase, RecordingPhase::Finished);
    assert_eq!(status.session_id.as_deref(), Some(session.as_str()));
    assert_eq!(status.elapsed_ms, 3_200);
    assert_eq!(status.generation, 11);
    assert!(!status.recoverable);
    assert!(recovery.recover().await.unwrap_err() == RecordingError::NothingToRecover);
    // Availability is published as events: offered before the recovery, and
    // cleared after it, without a scan per tick.
    let published = drain_events(&mut events);
    assert_eq!(
        published
            .iter()
            .map(|event| event.recoverable)
            .collect::<Vec<_>>(),
        [true, false]
    );
    assert!(published.iter().all(|event| event.generation == 11));
}

#[tokio::test]
async fn a_directory_without_a_manifest_is_not_a_session() {
    let root = tempdir().unwrap();
    let stray = seed_tree(root.path(), OWNER).join("crashed-session");
    std::fs::create_dir(&stray).unwrap();
    std::fs::create_dir(stray.join("part-1")).unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (recovery, _events) = service(root.path(), factories, &gate);
    assert!(!recovery.status().recoverable);
    assert!(recovery.recover().await.unwrap_err() == RecordingError::NothingToRecover);
    assert!(stray.join("part-1").is_dir());
}

#[tokio::test]
async fn first_start_creates_the_private_owner_sessions_tree() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let started = service.start(false).await.unwrap();
    let session = started.session_id.expect("The start succeeded");
    let mut path = root.path().to_path_buf();
    let reference = std::fs::metadata(root.path()).unwrap();
    for component in ["recordings", "owners", OWNER, "sessions", session.as_str()] {
        path.push(component);
        let metadata = std::fs::metadata(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            assert_eq!(metadata.mode() & 0o777, 0o700, "mode of {path:?}");
            assert_eq!(metadata.uid(), reference.uid(), "owner of {path:?}");
        }
    }
    let manifest = std::fs::read_to_string(
        sessions_dir(root.path())
            .join(&session)
            .join("session.json"),
    )
    .unwrap();
    assert_eq!(manifest, manifest_for(OWNER));
}

#[cfg(unix)]
#[tokio::test]
async fn substituted_recording_directories_are_refused() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("recordings")).unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let started = service.start(false).await;
    assert!(
        matches!(started, Err(RecordingError::StartFailed)),
        "a substituted recordings tree must refuse to start: {started:?}"
    );
    assert!(service.recover().await.is_err());
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[tokio::test]
async fn a_substituted_sessions_directory_is_refused() {
    let root = tempdir().unwrap();
    let owner_tree = root.path().join("recordings").join("owners").join(OWNER);
    std::fs::create_dir_all(&owner_tree).unwrap();
    let outside = tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), owner_tree.join("sessions")).unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let started = service.start(false).await;
    assert!(
        matches!(started, Err(RecordingError::StartFailed)),
        "a substituted sessions directory must refuse to start: {started:?}"
    );
    let recovered = service.recover().await;
    assert!(
        matches!(recovered, Err(RecordingError::OperationFailed)),
        "a substituted sessions directory must refuse recovery: {recovered:?}"
    );
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn unrelated_files_in_a_candidate_directory_survive_recovery() {
    let root = tempdir().unwrap();
    let directory = seed_session(root.path(), OWNER, ID_1);
    std::fs::write(directory.join("microphone.caf"), b"").unwrap();
    std::fs::write(directory.join("notes.txt"), "unrelated evidence").unwrap();

    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    service.poll_tick().await;
    assert!(service.status().recoverable);
    let outcome = service.recover().await;
    assert!(
        matches!(outcome, Err(RecordingError::OperationFailed)),
        "recovery of unrelated contents must fail, not clean: {outcome:?}"
    );
    assert!(
        directory.join("notes.txt").is_file(),
        "unrelated contents were deleted"
    );
    assert!(
        directory.join("session.json").is_file(),
        "the session was deregistered"
    );
    // The failed candidate is hidden for the rest of this app run; the audio
    // candidate of the remaining tests stays reachable behind it.
    service.poll_tick().await;
    assert!(!service.status().recoverable);
}

#[tokio::test]
async fn a_corrupt_track_beside_a_valid_track_recovers_the_valid_track() {
    let root = tempdir().unwrap();
    seed_crashed_audio(root.path(), OWNER, ID_1);
    let directory = sessions_dir(root.path()).join(ID_1);
    let corrupt = vec![0x2a; 96];
    std::fs::write(directory.join("systemAudio.caf"), &corrupt).unwrap();

    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    assert_eq!(service.recover().await.unwrap(), ID_1);
    assert!(directory.join("finished").is_file());
    assert_eq!(service.status().elapsed_ms, 3_200);
    // The damaged track is kept beside its old name, never deleted.
    assert!(!directory.join("systemAudio.caf").exists());
    assert_eq!(
        std::fs::read(directory.join("systemAudio.caf.damaged")).unwrap(),
        corrupt
    );
    assert!(directory.join("microphone.caf").is_file());
}
#[tokio::test]
async fn sign_out_during_a_pending_permission_answer_aborts() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let hook = PermissionHook::default();
    let mic = CountingFixture::default();
    let opens = Arc::clone(&mic.opens);
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        hook.check(),
    );
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let starter = Arc::clone(&service);
    let pending = tokio::spawn(async move { starter.start(false).await });
    until_starting(&service).await;

    gate.unlink();
    hook.answer_with(Ok(()));
    let started = pending.await.unwrap();
    assert!(
        matches!(started, Err(RecordingError::NotLinked)),
        "a start that outlived its owner must be refused: {started:?}"
    );
    assert_eq!(opens.load(Ordering::SeqCst), 0, "no device may open");
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn a_stop_takes_back_a_start_that_still_waits_for_permission() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let hook = PermissionHook::default();
    let mic = CountingFixture::default();
    let opens = Arc::clone(&mic.opens);
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        hook.check(),
    );
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let starter = Arc::clone(&service);
    let pending = tokio::spawn(async move { starter.start(false).await });
    until_starting(&service).await;

    assert_eq!(service.stop().await, Ok(None));
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    hook.answer_with(Ok(()));
    assert_eq!(pending.await.unwrap(), Err(RecordingError::StartFailed));
    assert_eq!(opens.load(Ordering::SeqCst), 0, "no device may open");
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn two_overlapping_starts_open_devices_once() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let hook = PermissionHook::default();
    let mic = CountingFixture::default();
    let opens = Arc::clone(&mic.opens);
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        hook.check(),
    );
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let starter = Arc::clone(&service);
    let first = tokio::spawn(async move { starter.start(false).await });
    until_starting(&service).await;

    let second = service.start(false).await;
    assert!(
        matches!(second, Err(RecordingError::AlreadyRecording)),
        "a second pending start must be refused: {second:?}"
    );
    assert_eq!(opens.load(Ordering::SeqCst), 0, "no device may open yet");

    hook.answer_with(Ok(()));
    let started = first.await.unwrap().unwrap();
    assert_eq!(opens.load(Ordering::SeqCst), 1, "devices opened once");
    assert_eq!(started.phase, RecordingPhase::Starting);
    assert!(
        service.status().session_id.is_some(),
        "the session is armed"
    );
}

#[tokio::test]
async fn a_second_owner_sees_none_of_the_first_owners_sessions() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let first_gate = GateCell::default();
    first_gate.link(OWNER);
    let (first, _events) = service(root.path(), factories, &first_gate);
    first.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    first.poll_tick().await;
    drop(first);

    // A restart, signed in as a different owner: nothing of the first owner.
    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let second_gate = GateCell::default();
    second_gate.link(OTHER_OWNER);
    let (second, _events) = service(root.path(), factories, &second_gate);
    assert!(!second.status().recoverable);
    assert!(
        second.recover().await.unwrap_err() == RecordingError::NothingToRecover,
        "another owner must not recover a foreign session"
    );
    assert_eq!(
        std::fs::read_dir(sessions_dir(root.path()))
            .unwrap()
            .count(),
        1,
        "the first owner's audio stays in place"
    );

    // The first owner, back after a restart, can still recover it.
    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let again_gate = GateCell::default();
    again_gate.link(OWNER);
    let (again, _events) = service(root.path(), factories, &again_gate);
    again.poll_tick().await;
    assert!(again.status().recoverable);
    assert_eq!(
        again.recover().await.unwrap(),
        first_session_id(root.path())
    );
}

fn first_session_id(root: &Path) -> String {
    let mut entries: Vec<_> = std::fs::read_dir(sessions_dir(root))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    entries.remove(0)
}

#[tokio::test]
async fn status_while_unlinked_shows_no_session_ids() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    assert!(service.status().session_id.is_some());

    gate.unlink();
    let status = service.status();
    assert_eq!(status.phase, RecordingPhase::Recording);
    assert_eq!(status.elapsed_ms, 3_200);
    assert_eq!(status.session_id, None);
    assert!(!status.recoverable);

    service.stop().await.unwrap();
    let finished = service.status();
    assert_eq!(finished.phase, RecordingPhase::Finished);
    assert_eq!(finished.session_id, None);
    gate.link(OWNER);
    assert!(service.status().session_id.is_some());
}

#[tokio::test]
async fn resume_requires_the_current_owner() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;

    gate.unlink();
    // Pause and stop are safety operations that work without a linked owner.
    assert_eq!(service.pause().await.unwrap().phase, RecordingPhase::Paused);
    assert!(
        service.resume().await.unwrap_err() == RecordingError::NotLinked,
        "resume is for the current owner only"
    );
    clock.advance(Duration::from_millis(100));
    assert!(service.stop().await.is_ok());
}
#[tokio::test]
async fn recovery_picks_one_candidate_per_action() {
    let root = tempdir().unwrap();
    seed_crashed_audio(root.path(), OWNER, ID_1);
    seed_crashed_audio(root.path(), OWNER, ID_2);

    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, mut events) = service(root.path(), factories, &gate);
    service.poll_tick().await;
    assert!(service.status().recoverable);

    let first = service.recover().await.unwrap();
    // Oldest manifest creation time first, ties by session id.
    let expected_first = older_candidate(root.path(), ID_1, ID_2);
    assert_eq!(first, expected_first);
    assert!(
        sessions_dir(root.path())
            .join(first)
            .join("finished")
            .is_file()
    );
    // The refreshed availability reaches the UI as an event, without scanning
    // on every tick and without remounting.
    service.poll_tick().await;
    let refreshed = drain_events(&mut events).last().cloned();
    assert!(
        refreshed
            .as_ref()
            .is_some_and(|event| event.recoverable && event.generation == 11),
        "availability stays published after the first recovery: {refreshed:?}"
    );

    let second = service.recover().await.unwrap();
    assert_eq!(second, if expected_first == ID_1 { ID_2 } else { ID_1 });
    assert!(
        sessions_dir(root.path())
            .join(second)
            .join("finished")
            .is_file()
    );
    service.poll_tick().await;
    let drained = drain_events(&mut events);
    assert!(
        drained.last().is_some_and(|event| !event.recoverable),
        "availability is cleared after the second recovery: {drained:?}"
    );
    assert!(!service.status().recoverable);
    assert!(service.recover().await.unwrap_err() == RecordingError::NothingToRecover);
}

fn older_candidate(app_data: &Path, first: &str, second: &str) -> String {
    let created = |session_id: &str| {
        let manifest = sessions_dir(app_data).join(session_id).join("session.json");
        let metadata = std::fs::metadata(&manifest).unwrap();
        metadata
            .created()
            .unwrap_or_else(|_| metadata.modified().unwrap())
    };
    let (first_time, second_time) = (created(first), created(second));
    if first_time < second_time || (first_time == second_time && first < second) {
        first.to_owned()
    } else {
        second.to_owned()
    }
}

#[tokio::test]
async fn a_failed_recovery_keeps_the_remaining_audio() {
    let root = tempdir().unwrap();
    // An unreadable candidate that can never recover, seeded first so its
    // manifest is the oldest.
    let stuck = seed_session(root.path(), OWNER, ID_1);
    std::fs::write(stuck.join("notes.txt"), "unrelated evidence").unwrap();
    seed_crashed_audio(root.path(), OWNER, ID_2);

    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    service.poll_tick().await;
    assert_eq!(older_candidate(root.path(), ID_1, ID_2), ID_1);

    let failed = service.recover().await;
    assert!(
        matches!(failed, Err(RecordingError::OperationFailed)),
        "the stuck candidate must fail without data loss: {failed:?}"
    );
    assert!(
        stuck.join("notes.txt").is_file(),
        "the stuck session survives"
    );
    service.poll_tick().await;
    assert!(service.status().recoverable, "the audio candidate remains");

    // The failed candidate is skipped, so the audio still recovers.
    let recovered = service.recover().await.unwrap();
    assert_eq!(recovered, ID_2);
    assert!(
        sessions_dir(root.path())
            .join(ID_2)
            .join("finished")
            .is_file()
    );
    assert_eq!(
        std::fs::read(stuck.join("notes.txt")).unwrap(),
        b"unrelated evidence"
    );
}

#[tokio::test]
async fn shutdown_while_active_drains_and_writes_the_marker() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, mut events) = service(root.path(), factories, &gate);
    let session = service.start(false).await.unwrap().session_id.unwrap();
    // Frames are pending in the source but not polled yet.
    clock.advance(Duration::from_millis(100));

    Arc::clone(&service).shutdown().await;
    let directory = sessions_dir(root.path()).join(&session);
    assert!(
        directory.join("finished").is_file(),
        "the final drain is saved"
    );
    let status = service.status();
    assert_eq!(status.phase, RecordingPhase::Finished);
    assert_eq!(status.elapsed_ms, 3_200);
    assert_eq!(status.session_id.as_deref(), Some(session.as_str()));

    // Nothing is emitted after shutdown, and the worker step stops.
    clock.advance(Duration::from_secs(60));
    assert!(service.poll_tick().await.is_none());
    assert_eq!(drain_events(&mut events), Vec::new());
}

#[tokio::test]
async fn shutdown_while_idle_returns_promptly_with_no_events() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, mut events) = service(root.path(), factories, &gate);

    let started = std::time::Instant::now();
    Arc::clone(&service).shutdown().await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "an idle shutdown must return promptly, took {:?}",
        started.elapsed()
    );
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    assert!(service.poll_tick().await.is_none());
    assert_eq!(drain_events(&mut events), Vec::new());
}

#[tokio::test]
async fn a_start_is_refused_once_shutdown_begins() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    Arc::clone(&service).shutdown().await;
    let started = service.start(false).await;
    assert!(
        matches!(started, Err(RecordingError::StartFailed)),
        "no new start after shutdown: {started:?}"
    );
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn a_signed_out_stop_returns_no_session_id() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;

    gate.unlink();
    let stopped = service.stop().await.unwrap();
    assert_eq!(stopped, None, "a signed-out stop reports no session id");
    assert_eq!(service.status().session_id, None);

    gate.link(OWNER);
    service.poll_tick().await;
    assert!(service.status().session_id.is_some());
}

#[tokio::test]
async fn an_account_change_during_the_fallback_refuses_the_retry() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    // The account changes the moment the tap factory runs, before the tap
    // fails and the microphone-only retry re-authorizes.
    let flipped = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = Arc::clone(&flipped);
    let gate: OwnerGate = Arc::new(move || {
        if flag.load(Ordering::SeqCst) {
            GateView {
                lease: Some(lease(OTHER_OWNER, 12)),
                generation: 12,
            }
        } else {
            GateView {
                lease: Some(lease(OWNER, 11)),
                generation: 11,
            }
        }
    });
    let mic = CountingFixture::default();
    let opens = Arc::clone(&mic.opens);
    let flip = Arc::clone(&flipped);
    let factories = factories(
        move || Box::new(mic.clone()),
        move || {
            flip.store(true, Ordering::SeqCst);
            Box::new(BrokenSystemAudio) as Box<dyn SystemAudioSource>
        },
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service_with_gate(root.path(), factories, gate);
    let started = service.start(true).await;
    assert!(
        matches!(started, Err(RecordingError::NotLinked)),
        "the microphone-only retry must run under the original lease: {started:?}"
    );
    assert_eq!(
        opens.load(Ordering::SeqCst),
        0,
        "no device opens once the account changed before admission"
    );
    assert_eq!(service.status().phase, RecordingPhase::Idle);
}

#[tokio::test]
async fn an_account_change_during_event_delivery_drops_stale_events() {
    let root = tempdir().unwrap();
    let (clock, factories) = paced_clock_and_factories();
    let gate = flipping_gate(lease(OWNER, 11), lease(OTHER_OWNER, 12), 8);
    let (service, mut events) = service_with_gate(root.path(), factories, gate);
    let started = service.start(false).await.unwrap();
    assert_eq!(
        started.generation, 11,
        "the start ran under the first lease"
    );
    let session = started.session_id.unwrap();

    // The account changes between the two lease samples of this tick: the
    // event computed under the stale lease is dropped, never delivered.
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    assert_eq!(
        drain_events(&mut events),
        Vec::new(),
        "a stale event never reaches the webview"
    );

    // The next tick publishes the masked state under the new generation.
    service.poll_tick().await;
    let delivered = drain_events(&mut events);
    assert_eq!(delivered.len(), 1, "exactly the fresh event is delivered");
    let event = &delivered[0];
    assert_eq!(event.generation, 12);
    assert_eq!(event.session_id, None);
    assert_eq!(event.phase, RecordingPhase::Recording);
    // The delivered event is the fresh masked state, not the dropped one.
    assert_eq!(event.elapsed_ms, 6_400);
    drop(session);
}

#[tokio::test]
async fn a_stale_recovery_reply_is_dropped() {
    let root = tempdir().unwrap();
    seed_crashed_audio(root.path(), OWNER, ID_1);
    let flipped = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = Arc::clone(&flipped);
    let gate: OwnerGate = Arc::new(move || {
        if flag.load(Ordering::SeqCst) {
            GateView {
                lease: Some(lease(OTHER_OWNER, 12)),
                generation: 12,
            }
        } else {
            GateView {
                lease: Some(lease(OWNER, 11)),
                generation: 11,
            }
        }
    });
    let flip = Arc::clone(&flipped);
    let factories = factories(
        move || {
            flip.store(true, Ordering::SeqCst);
            Box::new(FixtureSource::new([] as [Vec<SourceEvent>; 0]))
        },
        || Box::new(FixtureSource::new([] as [Vec<SourceEvent>; 0])),
        &ManualClock::default(),
        fixed_permission(true),
    );
    let (service, _events) = service_with_gate(root.path(), factories, gate);
    service.poll_tick().await;
    assert!(service.status().recoverable);

    // Recovery flips the account while it runs; the reply is dropped.
    let outcome = service.recover().await;
    assert!(
        matches!(outcome, Err(RecordingError::NotLinked)),
        "a reply from a stale lease must be dropped: {outcome:?}"
    );
    assert_eq!(service.status().session_id, None);
    assert!(!service.status().recoverable);
    // The audio was still finalized, inside the original owner's directory.
    assert!(
        sessions_dir(root.path())
            .join(ID_1)
            .join("finished")
            .is_file()
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn shutdown_bounded_bounds_the_drain_with_a_held_capture_lock() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));

    // The guard is deliberately held across the await: the bound must hold
    // while the drain waits for the capture lock.
    let held = service.state.lock().unwrap();
    service.shutdown.store(true, Ordering::SeqCst);
    let started = std::time::Instant::now();
    let outcome =
        tokio::time::timeout(Duration::from_millis(200), Arc::clone(&service).shutdown()).await;
    assert!(
        outcome.is_err(),
        "the drain waits for the held capture lock"
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the drain stayed inside its bound: {:?}",
        started.elapsed()
    );
    drop(held);
    Arc::clone(&service).shutdown().await;
    assert_eq!(service.status().phase, RecordingPhase::Finished);
}

#[tokio::test]
async fn shutdown_cancels_a_pending_reservation_before_devices_open() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let hook = PermissionHook::default();
    let mic = CountingFixture::default();
    let opens = Arc::clone(&mic.opens);
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        hook.check(),
    );
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let starter = Arc::clone(&service);
    let pending = tokio::spawn(async move { starter.start(false).await });
    until_starting(&service).await;

    Arc::clone(&service).shutdown().await;
    hook.answer_with(Ok(()));
    let started = pending.await.unwrap();
    assert!(
        matches!(started, Err(RecordingError::StartFailed)),
        "shutdown cancels the reservation: {started:?}"
    );
    assert_eq!(opens.load(Ordering::SeqCst), 0, "no device may open");
    assert_eq!(service.status().phase, RecordingPhase::Idle);
}

#[tokio::test]
async fn a_second_shutdown_signal_returns_at_once() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    assert!(
        service.begin_shutdown(),
        "the first signal drives the drain"
    );
    let started = std::time::Instant::now();
    assert!(
        !service.begin_shutdown(),
        "the second signal returns at once"
    );
    assert!(started.elapsed() < Duration::from_millis(50));
}

#[tokio::test]
async fn a_fallback_reuses_one_session_under_one_lease() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    // The account changes between the failed first attempt and the retry:
    // the pre-fix code re-authorizes by taking a new lease at the second
    // reservation and captures under the new account.
    let gate = flipping_gate(lease(OWNER, 11), lease(OTHER_OWNER, 12), 6);
    let mic = FailingStartMicrophone::default();
    let opens = Arc::clone(&mic.opens);
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(BrokenSystemAudio),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service_with_gate(root.path(), factories, gate);
    let started = service.start(true).await;
    assert!(
        matches!(started, Err(RecordingError::NotLinked)),
        "the retry must not re-authorize under a new lease: {started:?}"
    );
    assert_eq!(
        opens.load(Ordering::SeqCst),
        1,
        "the retry prepared no second microphone under the new account"
    );
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    assert_eq!(
        std::fs::read_dir(sessions_dir(root.path()))
            .unwrap()
            .count(),
        1,
        "one session directory covers both attempts"
    );
}

#[tokio::test]
async fn a_stop_reply_is_scoped_after_finalization() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let mic = FlipThenSilence::new(gate.clone(), packets(32));
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(FixtureSource::new([] as [Vec<SourceEvent>; 0])),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();

    // The account flips inside the stop's finalization; the reply must be
    // scoped afterwards and carry no id for the new account.
    let stopped = service.stop().await.unwrap();
    assert_eq!(stopped, None, "the reply is scoped after finalization");
    assert_eq!(service.status().session_id, None);
    let session_dir = std::fs::read_dir(sessions_dir(root.path()))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(
        session_dir.join("finished").is_file(),
        "the audio stays final"
    );
}

#[tokio::test]
async fn the_publisher_fence_drops_stale_deliveries() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    let current = RecordingStateChanged {
        phase: RecordingPhase::Idle,
        elapsed_ms: 0,
        session_id: None,
        recoverable: false,
        generation: 11,
    };
    assert!(
        service.event_is_current(&current),
        "the current generation delivers"
    );
    gate.unlink();
    assert!(
        !service.event_is_current(&current),
        "a stale generation is dropped at delivery"
    );
    // The masked state carries the advanced owner-fence generation, so the
    // UI's drop-only-older rule accepts it while unlinked.
    let masked = RecordingStateChanged {
        phase: RecordingPhase::Idle,
        elapsed_ms: 0,
        session_id: None,
        recoverable: false,
        generation: 12,
    };
    assert!(
        service.event_is_current(&masked),
        "the unlinked mask delivers"
    );
    let stale = RecordingStateChanged {
        phase: RecordingPhase::Idle,
        elapsed_ms: 0,
        session_id: None,
        recoverable: false,
        generation: 0,
    };
    assert!(
        !service.event_is_current(&stale),
        "a zero generation is never current"
    );
}

#[tokio::test]
async fn no_device_prepare_happens_after_shutdown_begins() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let mic = CountingFixture::default();
    let opens = Arc::clone(&mic.opens);
    let holder: Arc<Mutex<Option<Arc<RecordingService>>>> = Arc::new(Mutex::new(None));
    let cell = Arc::clone(&holder);
    let factories = factories(
        move || {
            // begin_shutdown runs while the factories are built, before the
            // admission gate would allow any prepare.
            if let Some(service) = cell.lock().unwrap().as_ref() {
                service.begin_shutdown();
            }
            Box::new(mic.clone())
        },
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    *holder.lock().unwrap() = Some(Arc::clone(&service));

    let started = service.start(true).await;
    assert!(
        matches!(started, Err(RecordingError::StartFailed)),
        "shutdown refuses the start: {started:?}"
    );
    assert_eq!(
        opens.load(Ordering::SeqCst),
        0,
        "no device prepare may run after shutdown begins"
    );
    assert_eq!(service.status().phase, RecordingPhase::Idle);
}

#[tokio::test]
async fn shutdown_joins_an_admitted_arm_within_its_budget() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let mic = BlockingPrepareFixture::default();
    let opens = Arc::clone(&mic.opens);
    let starts = Arc::clone(&mic.starts);
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    *mic.release.lock().unwrap() = Some(release_rx);
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    let starter = Arc::clone(&service);
    let pending = tokio::spawn(async move { starter.start(false).await });
    let admitted = async {
        for _ in 0..200 {
            if opens.load(Ordering::SeqCst) == 1 {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("prepare never entered");
    };
    admitted.await;

    // The admitted arm holds device admission; the drain waits for it inside
    // the budget instead of finalizing behind its back.
    let started = std::time::Instant::now();
    let outcome =
        tokio::time::timeout(Duration::from_millis(200), Arc::clone(&service).shutdown()).await;
    assert!(outcome.is_err(), "the drain waits for the admitted arm");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the budget held"
    );

    release_tx.send(()).unwrap();
    let finished =
        tokio::time::timeout(Duration::from_secs(2), Arc::clone(&service).shutdown()).await;
    assert!(
        finished.is_ok(),
        "the drain completes once admission is free"
    );
    let started = pending.await.unwrap();
    assert!(
        matches!(started, Err(RecordingError::StartFailed)),
        "the admitted arm is refused at its admission re-check: {started:?}"
    );
    // The admitted arm was joined: it completed the device open it was
    // already running when shutdown began, and the commit refused it.
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert_eq!(opens.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_discovery_blocked_candidate_does_not_block_recovery() {
    let root = tempdir().unwrap();
    // The oldest candidate has the right manifest but is not private:
    // discovery skips it exactly like opening would.
    let stuck = seed_tree(root.path(), OWNER).join(ID_1);
    std::fs::create_dir(&stuck).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(stuck.join("session.json"), manifest_for(OWNER)).unwrap();
    seed_crashed_audio(root.path(), OWNER, ID_2);

    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);
    service.poll_tick().await;
    assert!(service.status().recoverable);

    let recovered = service.recover().await.unwrap();
    assert_eq!(recovered, ID_2, "the healthy candidate recovers first");
    service.poll_tick().await;
    assert!(!service.status().recoverable);
    // The skipped candidate stays untouched.
    assert!(stuck.join("session.json").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(
            std::fs::metadata(&stuck).unwrap().mode() & 0o777,
            0o755,
            "the blocked candidate was never modified"
        );
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn a_status_reply_never_carries_a_stale_id_across_sign_out() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let mic = FlipThenSilence::new(gate.clone(), Vec::new());
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(FixtureSource::new([] as [Vec<SourceEvent>; 0])),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    let reads_before = gate.reads();

    // Hold the capture lock; the reply task can only sample the fence after
    // this guard drops. The sign-out completes while it waits.
    let held = service.state.lock().unwrap();
    let reader = Arc::clone(&service);
    let reply = tokio::task::spawn_blocking(move || reader.status());
    let sampled = async {
        for _ in 0..500 {
            if gate.reads() > reads_before {
                return true;
            }
            tokio::task::yield_now().await;
        }
        false
    };
    let sampled_early = sampled.await;
    gate.unlink();
    drop(held);
    let status = reply.await.unwrap();

    if sampled_early {
        // The pre-lock sample observed the old lease; the reply must still
        // be rebuilt from the post-lock fence.
    }
    assert_eq!(
        status.session_id, None,
        "a stale session id must not cross a sign-out"
    );
    assert_eq!(
        status.generation, 12,
        "masked replies carry the advanced owner-fence generation"
    );
    assert!(!status.recoverable);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn a_status_reply_samples_the_fence_after_the_capture_lock() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let mic = CountingFixture::default();
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    let reads_before = gate.reads();

    // Hold the capture lock; the reply task can only sample the fence after
    // this guard drops. The sign-out completes while it waits.
    let held = service.state.lock().unwrap();
    let reader = Arc::clone(&service);
    let reply = tokio::task::spawn_blocking(move || reader.status());
    let settle = async {
        for _ in 0..500 {
            if gate.reads() > reads_before {
                return true;
            }
            tokio::task::yield_now().await;
        }
        false
    };
    let sampled_early = settle.await;
    gate.unlink();
    drop(held);
    let status = reply.await.unwrap();

    // Whether or not the reply sampled the old lease while blocked, the
    // post-lock fence wins: no stale id crosses, and the masked reply
    // carries the advanced owner-fence generation.
    assert_eq!(status.session_id, None);
    assert_eq!(status.generation, 12);
    assert!(!sampled_early, "the sample happens after the lock");
}

#[tokio::test]
async fn resume_goes_through_device_admission_and_refuses_after_shutdown() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let mic = CountingFixture::default();
    let opens = Arc::clone(&mic.opens);
    let factories = factories(
        move || Box::new(mic.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    assert_eq!(service.pause().await.unwrap().phase, RecordingPhase::Paused);
    let opens_before = opens.load(Ordering::SeqCst);

    service.begin_shutdown();
    let resumed = service.resume().await;
    assert!(
        matches!(resumed, Err(RecordingError::OperationFailed)),
        "resume is refused once shutdown has begun: {resumed:?}"
    );
    assert_eq!(
        opens.load(Ordering::SeqCst),
        opens_before,
        "resume re-opens no device after shutdown"
    );
    assert_eq!(service.status().phase, RecordingPhase::Paused);
}

#[tokio::test]
async fn the_bounded_drain_entry_is_async_and_claims_one_coordinator() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let gate = GateCell::default();
    gate.link(OWNER);
    let (service, _events) = service(root.path(), factories, &gate);

    shutdown_bounded(Arc::clone(&service), Duration::from_secs(5)).await;
    assert_eq!(service.status().phase, RecordingPhase::Idle);

    let started = std::time::Instant::now();
    shutdown_bounded(Arc::clone(&service), Duration::from_secs(5)).await;
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "the second coordinator returns at once: {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn a_resume_reply_is_masked_after_an_account_switch_during_rearm() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let tap = FlipGateOnPrepare::serving(
        gate.clone(),
        GateSwitch::SwitchAccount,
        1,
        vec![packets(32)],
    );
    let opens = Arc::clone(&tap.opens);
    let factories = factories(
        move || Box::new(tap.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    assert_eq!(service.pause().await.unwrap().phase, RecordingPhase::Paused);
    let session = service.status().session_id.expect("paused under A");

    // The account switches while resume's device prepare runs; the reply is
    // masked and carries no id, and the re-armed devices are closed.
    let resumed = service.resume().await.unwrap();
    assert_eq!(resumed.phase, RecordingPhase::Paused);
    assert_eq!(resumed.session_id, None, "no id for the new account");
    assert_eq!(resumed.generation, 12);
    assert_eq!(
        opens.load(Ordering::SeqCst),
        2,
        "prepare ran twice (start + resume)"
    );

    // The audio stays in the original session, stoppable anonymously.
    let stopped = service.stop().await.unwrap();
    assert_eq!(stopped, None);
    let session_dir = std::fs::read_dir(sessions_dir(root.path()))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(session_dir.join("finished").is_file());
    drop(session);
}

#[tokio::test]
async fn a_resume_reply_is_masked_after_a_sign_out_during_rearm() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let tap = FlipGateOnPrepare::serving(gate.clone(), GateSwitch::SignOut, 1, vec![packets(32)]);
    let factories = factories(
        move || Box::new(tap.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    assert_eq!(service.pause().await.unwrap().phase, RecordingPhase::Paused);

    let resumed = service.resume().await.unwrap();
    assert_eq!(resumed.phase, RecordingPhase::Paused);
    assert_eq!(resumed.session_id, None, "no id once signed out");
    assert_eq!(resumed.generation, 12);
    assert!(!resumed.recoverable);

    let stopped = service.stop().await.unwrap();
    assert_eq!(stopped, None);
    let session_dir = std::fs::read_dir(sessions_dir(root.path()))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(session_dir.join("finished").is_file());
}

#[tokio::test]
async fn a_stale_resume_with_a_failing_seal_retires_the_slot() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    // Prepare #1 (the initial start) serves one good packet; prepare #2
    // (resume's re-arm) flips the account and serves an invalid PCM packet,
    // so the rollback's seal fails with a PCM error.
    let tap = FlipGateOnPrepare::serving(
        gate.clone(),
        GateSwitch::SwitchAccount,
        1,
        vec![
            vec![SourceEvent::Pcm(PcmPacket {
                sample_rate: SAMPLE_RATE,
                channels: 1,
                samples: vec![0.25],
            })],
            vec![SourceEvent::Pcm(PcmPacket {
                sample_rate: 16_000,
                channels: 2,
                samples: vec![0.5],
            })],
        ],
    );
    let opens = Arc::clone(&tap.opens);
    let factories = factories(
        move || Box::new(tap.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (events_tx, _events_rx) = mpsc::unbounded_channel();
    let service = Arc::new(RecordingService::new(
        root.path().to_path_buf(),
        factories,
        gate.gate(),
        events_tx,
    ));
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    assert_eq!(service.pause().await.unwrap().phase, RecordingPhase::Paused);
    let session_dir = std::fs::read_dir(sessions_dir(root.path()))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();

    // The account switches during resume's re-arm and the rollback seal
    // fails: the reply is masked and the active slot retires without
    // deleting any audio.
    let resumed = service.resume().await.unwrap();
    assert_eq!(resumed.session_id, None, "masked reply");
    assert_eq!(resumed.generation, 12);
    assert_eq!(opens.load(Ordering::SeqCst), 2);
    // The failed seal retired the slot: the recording is no longer active.
    assert_eq!(resumed.phase, RecordingPhase::Idle);

    // The retired session keeps its audio and is a recovery candidate again:
    // recovery works (once the original owner is linked again) and nothing
    // was deleted.
    assert!(session_dir.join("microphone.caf").is_file());
    gate.link(OWNER);
    service.poll_tick().await;
    assert!(service.status().recoverable);
    let recovered = service.recover().await.unwrap();
    assert_eq!(
        recovered,
        session_dir.file_name().unwrap().to_string_lossy()
    );
}

#[tokio::test]
async fn a_stale_resume_reply_is_masked_for_a_relinked_owner() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    // The re-armed tap relinks the SAME owner under a new generation during
    // its prepare: the reply stays masked even though the owner matches.
    let tap =
        FlipGateOnPrepare::serving(gate.clone(), GateSwitch::RelinkOwner, 1, vec![packets(32)]);
    let factories = factories(
        move || Box::new(tap.clone()),
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories, &gate);
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    assert_eq!(service.pause().await.unwrap().phase, RecordingPhase::Paused);
    let old_session = service.status().session_id.expect("paused under A");

    let resumed = service.resume().await.unwrap();
    assert_eq!(
        resumed.session_id, None,
        "the revoked lease never yields its id"
    );
    assert_eq!(resumed.generation, 13);
    assert_eq!(resumed.phase, RecordingPhase::Paused);

    // The recording itself is intact for the relinked owner.
    let stopped = service.stop().await.unwrap();
    assert_eq!(stopped, Some(old_session));
    assert_eq!(service.status().phase, RecordingPhase::Finished);
}

#[tokio::test]
async fn a_retired_resume_never_reports_an_earlier_finished_snapshot() {
    let root = tempdir().unwrap();
    let clock = ManualClock::default();
    let gate = GateCell::default();
    gate.link(OWNER);
    let factories_a = factories(
        move || Box::new(FixtureSource::new([packets(32)])),
        || Box::new(CountingFixture::default()),
        &clock,
        fixed_permission(true),
    );
    let (service, _events) = service(root.path(), factories_a, &gate);

    // An earlier recording finishes cleanly and leaves a finished snapshot.
    service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    let first = service.stop().await.unwrap();
    assert_eq!(service.status().phase, RecordingPhase::Finished);

    // A second recording pauses, then resume's re-arm switches the account
    // and serves an invalid PCM packet, so the rollback seal fails.
    let tap = FlipGateOnPrepare::serving(
        gate.clone(),
        GateSwitch::SwitchAccount,
        1,
        vec![
            packets(32),
            vec![SourceEvent::Pcm(PcmPacket {
                sample_rate: 16_000,
                channels: 2,
                samples: vec![0.5],
            })],
        ],
    );
    let (events_tx2, _events_rx2) = mpsc::unbounded_channel();
    let service2 = Arc::new(RecordingService::new(
        root.path().to_path_buf(),
        factories(
            move || Box::new(tap.clone()),
            || Box::new(CountingFixture::default()),
            &clock,
            fixed_permission(true),
        ),
        gate.gate(),
        events_tx2,
    ));
    service2.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service2.poll_tick().await;
    assert_eq!(
        service2.pause().await.unwrap().phase,
        RecordingPhase::Paused
    );

    let resumed = service2.resume().await.unwrap();
    // The retired slot must describe the current state - Idle with the
    // retired session pending as a recovery candidate for its owner - and
    // never an earlier finished snapshot.
    assert_eq!(resumed.phase, RecordingPhase::Idle);
    assert_eq!(resumed.session_id, None);
    assert!(!resumed.recoverable);

    // When the original owner is linked again, the retired session is the
    // recovery candidate (the earlier finished one stays finalized).
    gate.link(OWNER);
    service2.poll_tick().await;
    let status = service2.status();
    assert!(status.recoverable);
    let recovered = service2.recover().await.unwrap();
    assert_ne!(recovered, first.expect("the first session finalized"));
}
