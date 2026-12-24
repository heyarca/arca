use std::{
    collections::HashSet,
    future::Future,
    io,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use arca_audio::{
    Clock, MicrophoneSource, MonotonicClock, OwnerSessions, Phase, Recording, SessionCandidate,
    SessionDir, SystemAudioSource,
    macos::{CoreAudioSystemAudio, CpalMicrophone},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, EventTarget, Manager, State};
use tauri_specta::Event;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::sign_in;

/// The worker polls capture on this cadence. The UI reads elapsed time from
/// the resulting events, so no audio samples and no file access cross IPC.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// How long app exit may wait for a final drain and marker.
pub(crate) const SHUTDOWN_BUDGET: Duration = Duration::from_secs(5);

type MicrophoneFactory = Arc<dyn Fn() -> Box<dyn MicrophoneSource> + Send + Sync>;
type SystemAudioFactory = Arc<dyn Fn() -> Box<dyn SystemAudioSource> + Send + Sync>;
type ClockFactory = Arc<dyn Fn() -> Box<dyn Clock> + Send + Sync>;
type PermissionCheck = Arc<dyn Fn() -> PermissionFuture + Send + Sync>;

/// The linked owner a recording belongs to: the hashed key of the sign-in
/// fence and the generation it was leased at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnerLease {
    pub(crate) owner: String,
    pub(crate) generation: u64,
}

/// A sample of the sign-in owner fence: the linked lease, if any, and the
/// current owner generation. The generation advances at sign-out and stays
/// readable while unlinked, so masked replies carry a comparable value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GateView {
    pub(crate) lease: Option<OwnerLease>,
    pub(crate) generation: u64,
}

type OwnerGate = Arc<dyn Fn() -> GateView + Send + Sync>;

pub(crate) type PermissionFuture = Pin<Box<dyn Future<Output = Result<(), RecordingError>> + Send>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecordingPhase {
    Idle,
    Starting,
    Recording,
    Paused,
    Stopping,
    Finished,
    Failed,
    Recovering,
}

impl From<Phase> for RecordingPhase {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Idle => Self::Idle,
            Phase::Starting => Self::Starting,
            Phase::Recording => Self::Recording,
            Phase::Paused => Self::Paused,
            Phase::Stopping => Self::Stopping,
            Phase::Finished => Self::Finished,
            Phase::Failed => Self::Failed,
            Phase::Recovering => Self::Recovering,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type, thiserror::Error)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum RecordingError {
    #[error("Sign in to Arca before recording")]
    NotLinked,
    #[error("A recording is already active")]
    AlreadyRecording,
    #[error("Microphone access is denied")]
    MicrophoneDenied,
    #[error("System audio capture is unavailable")]
    SystemAudioUnavailable,
    #[error("There is no active recording")]
    NoRecording,
    #[error("There is no crashed recording to recover")]
    NothingToRecover,
    #[error("Recording could not be started")]
    StartFailed,
    #[error("The recording operation failed")]
    OperationFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingStatus {
    phase: RecordingPhase,
    elapsed_ms: u32,
    session_id: Option<String>,
    recoverable: bool,
    /// The owner generation this state was produced under; 0 while unlinked.
    /// A reply older than the current generation is stale.
    generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingStateChanged {
    phase: RecordingPhase,
    elapsed_ms: u32,
    session_id: Option<String>,
    recoverable: bool,
    generation: u64,
}

impl From<&RecordingStatus> for RecordingStateChanged {
    fn from(status: &RecordingStatus) -> Self {
        Self {
            phase: status.phase,
            elapsed_ms: status.elapsed_ms,
            session_id: status.session_id.clone(),
            recoverable: status.recoverable,
            generation: status.generation,
        }
    }
}

pub(crate) struct SourceFactories {
    microphone: MicrophoneFactory,
    system_audio: SystemAudioFactory,
    clock: ClockFactory,
    microphone_permission: PermissionCheck,
}

impl SourceFactories {
    /// Real capture on macOS. Each factory call produces fresh adapters so a
    /// failed session never reuses a half-configured device.
    pub(crate) fn production() -> Self {
        Self {
            microphone: Arc::new(|| Box::new(CpalMicrophone::default())),
            system_audio: Arc::new(|| Box::new(CoreAudioSystemAudio::default())),
            clock: Arc::new(|| Box::new(MonotonicClock::default())),
            microphone_permission: Arc::new(|| Box::pin(permissions::authorize_microphone())),
        }
    }
}

/// AVCaptureDevice has no separate consent state for system audio, so only the
/// microphone gets a preflight. A tap failure is diagnosed at start instead.
mod permissions {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};

    use super::RecordingError;

    pub(super) async fn authorize_microphone() -> Result<(), RecordingError> {
        tauri::async_runtime::spawn_blocking(ask_microphone)
            .await
            .map_err(|_| RecordingError::StartFailed)?
    }

    fn ask_microphone() -> Result<(), RecordingError> {
        // SAFETY: the constant never changes and reading it has no side effects.
        let media_type = unsafe { AVMediaTypeAudio }.ok_or(RecordingError::StartFailed)?;
        // SAFETY: AVCaptureDevice class methods are thread safe and only read the consent state.
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) };
        if status == AVAuthorizationStatus::Authorized {
            return Ok(());
        }
        if status == AVAuthorizationStatus::Denied || status == AVAuthorizationStatus::Restricted {
            return Err(RecordingError::MicrophoneDenied);
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let handler = RcBlock::new(move |granted: Bool| {
            let _ = sender.send(granted.as_bool());
        });
        // SAFETY: AVFoundation retains the handler and calls it once with the user's answer.
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media_type, &handler);
        }
        match receiver.recv() {
            Ok(true) => Ok(()),
            Ok(false) => Err(RecordingError::MicrophoneDenied),
            Err(_) => Err(RecordingError::StartFailed),
        }
    }
}

struct ServiceState {
    /// A start that reserved its session before the permission prompt.
    reserved: Option<Reservation>,
    active: Option<ActiveRecording>,
    finished: Option<FinishedRecording>,
    /// Sessions whose recovery failed; skipped until the app restarts.
    failed: HashSet<String>,
    last_emitted: Option<RecordingStateChanged>,
    /// Recovery availability cached per owner and generation, refreshed on
    /// idle and finished transitions, after recovery, and on owner changes.
    recoverable_cache: Option<((String, u64), bool)>,
    recoverable_dirty: bool,
}

#[derive(Clone)]
struct Reservation {
    session_id: String,
    owner: String,
    generation: u64,
}

struct ActiveRecording {
    session_id: String,
    owner: String,
    generation: u64,
    recording: Recording,
}

struct FinishedRecording {
    session_id: String,
    owner: String,
    elapsed_ms: u32,
}

pub(crate) struct RecordingService {
    state: Mutex<ServiceState>,
    events: Mutex<Option<mpsc::UnboundedSender<RecordingStateChanged>>>,
    factories: SourceFactories,
    owner_gate: OwnerGate,
    app_data: PathBuf,
    worker: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Set once for app exit; read without taking the capture lock.
    shutdown: AtomicBool,
    /// Guards the bounded shutdown so a second call returns at once.
    shutdown_started: AtomicBool,
    /// Admission for device open: an arm holds it across prepare and start,
    /// so no device prepare runs after shutdown begins and the drain joins
    /// any admitted arm before finalizing.
    device_gate: tokio::sync::Mutex<()>,
}

impl RecordingService {
    pub(crate) fn new(
        app_data: PathBuf,
        factories: SourceFactories,
        owner_gate: OwnerGate,
        events: mpsc::UnboundedSender<RecordingStateChanged>,
    ) -> Self {
        Self {
            state: Mutex::new(ServiceState {
                reserved: None,
                active: None,
                finished: None,
                failed: HashSet::new(),
                last_emitted: None,
                recoverable_cache: None,
                recoverable_dirty: true,
            }),
            events: Mutex::new(Some(events)),
            factories,
            owner_gate,
            app_data,
            worker: Mutex::new(None),
            shutdown: AtomicBool::new(false),
            shutdown_started: AtomicBool::new(false),
            device_gate: tokio::sync::Mutex::new(()),
        }
    }

    /// Spawns the poll worker. Only the worker publishes events, including the
    /// state changes caused by commands, so events stay ordered.
    pub(crate) fn spawn_worker(self: &Arc<Self>) {
        let service = Arc::clone(self);
        let worker = tauri::async_runtime::spawn(async move {
            let mut ticks = tokio::time::interval(POLL_INTERVAL);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                if service.poll_tick().await.is_none() {
                    break;
                }
            }
        });
        if let Ok(mut slot) = self.worker.lock() {
            *slot = Some(worker);
        }
    }

    /// One worker step: poll capture and publish a changed state. A failed
    /// poll leaves the prior audio recoverable: a timed-out source keeps the
    /// session in `recovering`, while a failed part store keeps the session on
    /// disk as a recoverable candidate for `recording_recover`. Recovery
    /// availability is refreshed only on transitions, after recovery, and on
    /// owner changes, never on every tick. An event whose lease is no longer
    /// current at delivery is dropped.
    async fn poll_tick(&self) -> Option<()> {
        if self.shutdown.load(Ordering::SeqCst) {
            return None;
        }
        let view = (self.owner_gate)();
        let event = {
            let mut state = self.state.lock().ok()?;
            if self.shutdown.load(Ordering::SeqCst) {
                return None;
            }
            let failed_session = if let Some(active) = state.active.as_mut()
                && let Err(error) = active.recording.poll()
            {
                if error.kind() != io::ErrorKind::TimedOut {
                    eprintln!("Recording capture failed: {error}");
                }
                active.recording.snapshot().phase == Phase::Failed
            } else {
                false
            };
            if failed_session {
                state.active = None;
                state.recoverable_dirty = true;
            }
            let idle_or_finished = state.active.is_none() && state.reserved.is_none();
            let key = Self::lease_key(view.lease.as_ref());
            let stale_cache = state
                .recoverable_cache
                .as_ref()
                .is_none_or(|(cached, _)| *cached != key);
            if idle_or_finished && (state.recoverable_dirty || stale_cache) {
                let value = view
                    .lease
                    .as_ref()
                    .map(|lease| self.has_recoverable(&state, lease))
                    .unwrap_or(false);
                state.recoverable_cache = Some((key.clone(), value));
                state.recoverable_dirty = false;
            }
            let event = RecordingStateChanged::from(&Self::status_of(&state, &view));
            // The generation is the delivery fence: it advances at sign-out,
            // so an event computed under a stale lease is dropped here and
            // masked state computed while unlinked still delivers.
            let fresh = (self.owner_gate)().generation == view.generation;
            if !fresh || state.last_emitted.as_ref() == Some(&event) {
                None
            } else {
                state.last_emitted = Some(event.clone());
                Some(event)
            }
        };
        let events = self.events.lock().ok()?;
        let sender = events.as_ref()?;
        if let Some(event) = event {
            let _ = sender.send(event);
        }
        Some(())
    }

    fn lease_key(lease: Option<&OwnerLease>) -> (String, u64) {
        lease.map_or_else(
            || (String::new(), 0),
            |lease| (lease.owner.clone(), lease.generation),
        )
    }

    /// Whether an event queued under its own generation may still be
    /// delivered to the webview.
    fn event_is_current(&self, event: &RecordingStateChanged) -> bool {
        (self.owner_gate)().generation == event.generation
    }

    pub(crate) fn status(&self) -> RecordingStatus {
        // The lease is sampled after acquiring the capture lock: a sign-out
        // that completed while this caller waited must not leak the old id.
        let state = self.state.lock().ok();
        let view = (self.owner_gate)();
        match state {
            Some(state) => Self::status_of(&state, &view),
            None => RecordingStatus {
                phase: RecordingPhase::Failed,
                elapsed_ms: 0,
                session_id: None,
                recoverable: false,
                generation: view.generation,
            },
        }
    }

    fn status_of(state: &ServiceState, view: &GateView) -> RecordingStatus {
        let lease = view.lease.as_ref();
        let visible = |owner: &str| lease.is_some_and(|lease| lease.owner == owner);
        let generation = view.generation;
        let idle_or_finished = state.active.is_none() && state.reserved.is_none();
        let cached = idle_or_finished.then(|| {
            state
                .recoverable_cache
                .as_ref()
                .and_then(|(cached, value)| (*cached == Self::lease_key(lease)).then_some(*value))
                .unwrap_or(false)
        });
        let recoverable = cached.unwrap_or(false);
        if let Some(active) = &state.active {
            let snapshot = active.recording.snapshot();
            RecordingStatus {
                phase: snapshot.phase.into(),
                elapsed_ms: elapsed_ms(snapshot.elapsed),
                session_id: visible(&active.owner).then(|| active.session_id.clone()),
                recoverable: false,
                generation,
            }
        } else if state.reserved.is_some() {
            RecordingStatus {
                phase: RecordingPhase::Starting,
                elapsed_ms: 0,
                session_id: None,
                recoverable: false,
                generation,
            }
        } else if let Some(finished) = &state.finished {
            RecordingStatus {
                phase: RecordingPhase::Finished,
                elapsed_ms: finished.elapsed_ms,
                session_id: visible(&finished.owner).then(|| finished.session_id.clone()),
                recoverable,
                generation,
            }
        } else {
            RecordingStatus {
                phase: RecordingPhase::Idle,
                elapsed_ms: 0,
                session_id: None,
                recoverable,
                generation,
            }
        }
    }

    /// Whether the linked owner holds a recoverable session, ignoring ones
    /// whose recovery already failed in this app run. Called with the state
    /// lock held, only from the refresh points.
    fn has_recoverable(&self, state: &ServiceState, lease: &OwnerLease) -> bool {
        if state.active.is_some() || state.reserved.is_some() {
            return false;
        }
        let failed = &state.failed;
        OwnerSessions::open_existing(&self.app_data, &lease.owner)
            .ok()
            .and_then(|sessions| sessions.candidates().ok())
            .is_some_and(|candidates| {
                candidates
                    .iter()
                    .any(|candidate| !candidate.finished && !failed.contains(&candidate.session_id))
            })
    }

    fn build_recording(&self, include_system_audio: bool) -> Recording {
        let system_audio = include_system_audio.then(|| (self.factories.system_audio)());
        Recording::new(
            (self.factories.microphone)(),
            system_audio,
            (self.factories.clock)(),
        )
    }
}

fn reserved(state: &ServiceState, reservation: &Reservation) -> bool {
    state
        .reserved
        .as_ref()
        .is_some_and(|held| held.session_id == reservation.session_id)
}

fn elapsed_ms(elapsed: Duration) -> u32 {
    // Saturation only matters past 49 days of one recording.
    u32::try_from(elapsed.as_millis()).unwrap_or(u32::MAX)
}

fn locked<T>(_: std::sync::PoisonError<T>) -> RecordingError {
    RecordingError::OperationFailed
}

fn capture_failed(operation: &str, error: io::Error) -> RecordingError {
    eprintln!("Recording {operation} failed: {error}");
    RecordingError::OperationFailed
}

impl RecordingService {
    /// Reserves a `Starting` state for the leased owner before any prompt, so
    /// a second start is refused before devices open and a sign-out during the
    /// permission answer can cancel the start.
    fn reserve(&self) -> Result<Reservation, RecordingError> {
        if self.shutdown.load(Ordering::SeqCst) {
            return Err(RecordingError::StartFailed);
        }
        let lease = (self.owner_gate)().lease.ok_or(RecordingError::NotLinked)?;
        let mut state = self.state.lock().map_err(locked)?;
        if state.active.is_some() || state.reserved.is_some() {
            return Err(RecordingError::AlreadyRecording);
        }
        let reservation = Reservation {
            session_id: Uuid::new_v4().to_string(),
            owner: lease.owner,
            generation: lease.generation,
        };
        state.reserved = Some(reservation.clone());
        Ok(reservation)
    }

    fn lease_holds(&self, reservation: &Reservation) -> bool {
        (self.owner_gate)().lease.is_some_and(|lease| {
            lease.owner == reservation.owner && lease.generation == reservation.generation
        })
    }

    /// Whether this start may go on: the account is the one it began with, and
    /// nobody took the start back.
    fn still_wanted(&self, reservation: &Reservation) -> Result<(), ArmError> {
        if !self.lease_holds(reservation) {
            return Err(ArmError::SignedOut);
        }
        let state = self.state.lock().map_err(|_| ArmError::Shutdown)?;
        if reserved(&state, reservation) {
            Ok(())
        } else {
            Err(ArmError::Cancelled)
        }
    }

    /// Clears a reservation and removes the session it created, keeping any
    /// content that is not a verified empty app-created artifact.
    fn abandon(&self, reservation: &Reservation) {
        if let Ok(mut state) = self.state.lock() {
            if reserved(&state, reservation) {
                state.reserved = None;
            }
            state.recoverable_dirty = true;
        }
        if let Ok(sessions) = OwnerSessions::open_existing(&self.app_data, &reservation.owner)
            && let Err(error) = sessions.remove_empty_session(&reservation.session_id)
        {
            eprintln!("Recording cleanup failed: {error}");
        }
    }

    pub(crate) async fn start(
        self: &Arc<Self>,
        include_system_audio: bool,
    ) -> Result<RecordingStatus, RecordingError> {
        // One reservation and one session directory cover every attempt: the
        // microphone-only retry reuses the same immutable lease and the same
        // held session, and is rejected if the lease no longer holds. It is
        // never authorized by taking a new lease.
        let reservation = self.reserve()?;
        let mut include_system_audio = include_system_audio;
        let mut fell_back = false;
        let mut session: Option<SessionDir> = None;
        loop {
            match self
                .arm(&reservation, &mut session, include_system_audio)
                .await
            {
                Ok(_) if fell_back => return Err(RecordingError::SystemAudioUnavailable),
                Ok(status) => return Ok(status),
                Err(ArmError::SignedOut) => {
                    self.abandon(&reservation);
                    return Err(RecordingError::NotLinked);
                }
                Err(ArmError::Shutdown | ArmError::Cancelled) => {
                    self.abandon(&reservation);
                    return Err(RecordingError::StartFailed);
                }
                Err(ArmError::Permission(error)) => {
                    self.abandon(&reservation);
                    return Err(error);
                }
                Err(ArmError::Capture(error)) => {
                    eprintln!("Recording start failed: {error}");
                    // The system audio tap has no consent preflight and may
                    // fail on first use. Retrying without it attributes the
                    // failure: if the microphone also fails, starting is
                    // broken; otherwise the session continues with the
                    // microphone only, under the same lease.
                    if !include_system_audio {
                        self.abandon(&reservation);
                        return Err(RecordingError::StartFailed);
                    }
                    include_system_audio = false;
                    fell_back = true;
                }
            }
        }
    }

    async fn arm(
        &self,
        reservation: &Reservation,
        session: &mut Option<SessionDir>,
        include_system_audio: bool,
    ) -> Result<RecordingStatus, ArmError> {
        if self.shutdown.load(Ordering::SeqCst) {
            return Err(ArmError::Shutdown);
        }
        self.still_wanted(reservation)?;
        (self.factories.microphone_permission)()
            .await
            .map_err(ArmError::Permission)?;
        self.still_wanted(reservation)?;
        let sessions =
            OwnerSessions::open(&self.app_data, &reservation.owner).map_err(ArmError::capture)?;
        // The session leaf is created exclusively on the first attempt and
        // held open through verified descriptors for every retry; capture
        // never re-opens it by path.
        let held = match session {
            Some(held) => held,
            None => {
                let created = sessions
                    .create(&reservation.session_id)
                    .map_err(ArmError::capture)?;
                session.insert(created)
            }
        };
        // The reservation is cancelled here, before any device opens.
        if self.shutdown.load(Ordering::SeqCst) {
            return Err(ArmError::Shutdown);
        }
        self.still_wanted(reservation)?;
        let recording = self.build_recording(include_system_audio);
        // Admission for device open: held across prepare and start, so no
        // device prepare runs after shutdown begins. The drain takes the same
        // admission, joining any admitted arm within its budget.
        let admission = self.device_gate.lock().await;
        if self.shutdown.load(Ordering::SeqCst) {
            return Err(ArmError::Shutdown);
        }
        self.still_wanted(reservation)?;
        let task_directory = held.try_clone().map_err(ArmError::capture)?;
        let armed = tokio::task::spawn_blocking(move || {
            let mut recording = recording;
            let result = recording.start(&task_directory);
            (recording, result)
        })
        .await;
        let (recording, result) =
            armed.map_err(|error| ArmError::Capture(io::Error::other(error)))?;
        result.map_err(ArmError::Capture)?;
        let mut state = self.state.lock().map_err(|_| ArmError::Shutdown)?;
        if self.shutdown.load(Ordering::SeqCst) {
            drop(admission);
            drop(state);
            drop(recording);
            return Err(ArmError::Shutdown);
        }
        // The final authorization happens under the lock: the reservation is
        // the one immutable lease for this start. Devices are already open by
        // now, so a stale lease stops them and keeps whatever was captured
        // recoverable inside the owner's own sessions directory.
        let refused = if !self.lease_holds(reservation) {
            Some(ArmError::SignedOut)
        } else if !reserved(&state, reservation) {
            Some(ArmError::Cancelled)
        } else {
            None
        };
        if let Some(why) = refused {
            drop(admission);
            drop(state);
            drop(recording);
            return Err(why);
        }
        state.reserved = None;
        state.active = Some(ActiveRecording {
            session_id: reservation.session_id.clone(),
            owner: reservation.owner.clone(),
            generation: reservation.generation,
            recording,
        });
        drop(admission);
        let view = (self.owner_gate)();
        Ok(Self::status_of(&state, &view))
    }
}

impl RecordingService {
    pub(crate) async fn pause(self: &Arc<Self>) -> Result<RecordingStatus, RecordingError> {
        let service = Arc::clone(self);
        let paused = tokio::task::spawn_blocking(move || {
            let mut state = service.state.lock().map_err(locked)?;
            let Some(active) = state.active.as_mut() else {
                return Err(RecordingError::NoRecording);
            };
            active
                .recording
                .pause()
                .map_err(|error| capture_failed("pause", error))?;
            let view = (service.owner_gate)();
            Ok(Self::status_of(&state, &view))
        })
        .await
        .map_err(|_| RecordingError::OperationFailed)??;
        Ok(paused)
    }

    /// Resumes only for the owner that started the session, under an unchanged
    /// owner generation. Pause and stop below are anonymous safety operations.
    pub(crate) async fn resume(self: &Arc<Self>) -> Result<RecordingStatus, RecordingError> {
        let service = Arc::clone(self);
        // Device admission: resume re-opens devices, so it is serialized
        // against shutdown and refused once shutdown has begun.
        let admission = self.device_gate.lock().await;
        if self.shutdown.load(Ordering::SeqCst) {
            return Err(RecordingError::OperationFailed);
        }
        // The admission guard stays with this async call: the blocking task's
        // device open is serialized against shutdown through it.
        let resumed = tokio::task::spawn_blocking(move || {
            let mut state = service.state.lock().map_err(locked)?;
            if service.shutdown.load(Ordering::SeqCst) {
                return Err(RecordingError::OperationFailed);
            }
            let Some(active) = state.active.as_mut() else {
                return Err(RecordingError::NoRecording);
            };
            let current = (service.owner_gate)();
            let held = current.lease.as_ref().is_some_and(|lease| {
                lease.owner == active.owner && lease.generation == active.generation
            });
            if !held {
                return Err(RecordingError::NotLinked);
            }
            active
                .recording
                .resume()
                .map_err(|error| capture_failed("resume", error))?;
            // Post-rearm revalidation: the lease may have changed while the
            // devices opened. Stop what was armed (seal the part, close the
            // sources) and reply masked, without the session id; the audio
            // stays preserved in the original owner's session.
            let current = (service.owner_gate)();
            let held = current.lease.as_ref().is_some_and(|lease| {
                lease.owner == active.owner && lease.generation == active.generation
            });
            if !held {
                if let Err(error) = active.recording.pause() {
                    // The seal failed: retire the active slot without
                    // deleting any audio, so the session stays a recovery
                    // candidate and new capture is not blocked. An earlier
                    // finished snapshot must not describe the retired
                    // recording.
                    eprintln!("Recording resume rollback failed: {error}");
                    state.active = None;
                    state.finished = None;
                }
                state.recoverable_dirty = true;
                let mut status = Self::status_of(&state, &current);
                // The reservation's lease is revoked: never hand its id to
                // the new epoch, even when the same owner relinked.
                status.session_id = None;
                return Ok(status);
            }
            Ok(Self::status_of(&state, &current))
        })
        .await
        .map_err(|_| RecordingError::OperationFailed)??;
        drop(admission);
        Ok(resumed)
    }

    /// Finishes the active recording. Stop works without a linked owner: it
    /// is a safety operation. The session id is only returned to the owner it
    /// belongs to; a signed-out stop reports none. A failed stop leaves the
    /// audio on disk without the marker, where discovery offers it to
    /// `recording_recover`.
    pub(crate) async fn stop(self: &Arc<Self>) -> Result<Option<String>, RecordingError> {
        let service = Arc::clone(self);
        let stopped = tokio::task::spawn_blocking(move || {
            let mut state = service.state.lock().map_err(locked)?;
            let Some(active) = state.active.as_mut() else {
                // A start that has not recorded yet is taken back: it finds its
                // reservation gone and opens no device, or closes the one it has.
                return match state.reserved.take() {
                    Some(_) => Ok(None),
                    None => Err(RecordingError::NoRecording),
                };
            };
            let session_id = active.session_id.clone();
            let owner = active.owner.clone();
            match active.recording.stop() {
                Ok(artifacts) => {
                    state.active = None;
                    state.finished = Some(FinishedRecording {
                        session_id: session_id.clone(),
                        owner: owner.clone(),
                        elapsed_ms: elapsed_ms(artifacts.elapsed()),
                    });
                    state.recoverable_dirty = true;
                    // The reply is scoped after finalization: the account may
                    // have changed during the stop's IO.
                    let visible = (service.owner_gate)()
                        .lease
                        .is_some_and(|lease| lease.owner == owner);
                    Ok(visible.then_some(session_id))
                }
                Err(error) => {
                    state.active = None;
                    state.recoverable_dirty = true;
                    eprintln!("Recording stop failed: {error}");
                    Err(RecordingError::OperationFailed)
                }
            }
        })
        .await
        .map_err(|_| RecordingError::OperationFailed)??;
        Ok(stopped)
    }

    /// Finalizes exactly one recoverable session of the linked owner without
    /// opening a device: the oldest manifest creation time first, ties by
    /// session id. A session with nothing to save is cleaned when all of its
    /// contents verify as empty app-created artifacts; any other failure keeps
    /// the session and skips it for the rest of this app run.
    pub(crate) async fn recover(self: &Arc<Self>) -> Result<String, RecordingError> {
        let lease = (self.owner_gate)().lease.ok_or(RecordingError::NotLinked)?;
        let service = Arc::clone(self);
        let recovered = tokio::task::spawn_blocking(move || service.recover_sync(&lease))
            .await
            .map_err(|_| RecordingError::OperationFailed)??;
        Ok(recovered)
    }

    fn recover_sync(&self, lease: &OwnerLease) -> Result<String, RecordingError> {
        let mut state = self.state.lock().map_err(locked)?;
        if self.shutdown.load(Ordering::SeqCst) {
            return Err(RecordingError::StartFailed);
        }
        if state.active.is_some() || state.reserved.is_some() {
            return Err(RecordingError::AlreadyRecording);
        }
        let sessions = match OwnerSessions::open_existing(&self.app_data, &lease.owner) {
            Ok(sessions) => sessions,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(RecordingError::NothingToRecover);
            }
            Err(error) => return Err(capture_failed_scan(error)),
        };
        let mut candidates: Vec<SessionCandidate> = sessions
            .candidates()
            .map_err(capture_failed_scan)?
            .into_iter()
            .filter(|candidate| {
                !candidate.finished && !state.failed.contains(&candidate.session_id)
            })
            .collect();
        candidates.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.session_id.cmp(&b.session_id))
        });
        let Some(candidate) = candidates.into_iter().next() else {
            return Err(RecordingError::NothingToRecover);
        };
        // Recovery opens the prepared session through the owner's held parent
        // and writes through its verified descriptors. A candidate that fails
        // to open is quarantined without modification and skipped for the
        // rest of this app run, so it never blocks a healthy session.
        let directory = match sessions.open_prepared(&candidate.session_id) {
            Ok(directory) => directory,
            Err(error) => {
                state.failed.insert(candidate.session_id);
                state.recoverable_dirty = true;
                return Err(capture_failed_scan(error));
            }
        };
        let mut recording = self.build_recording(false);
        let finished = recording
            .recover(&directory)
            .and_then(|_| recording.stop().map(|artifacts| artifacts.elapsed()));
        state.recoverable_dirty = true;
        match finished {
            Ok(elapsed) => {
                state.finished = Some(FinishedRecording {
                    session_id: candidate.session_id.clone(),
                    owner: lease.owner.clone(),
                    elapsed_ms: elapsed_ms(elapsed),
                });
                // A reply computed under a stale lease is dropped: the owner
                // changed while the recovery was running.
                if (self.owner_gate)().lease.as_ref() != Some(lease) {
                    return Err(RecordingError::NotLinked);
                }
                Ok(candidate.session_id)
            }
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                // Positively verified as holding no audio: only the manifest
                // and zero-length track files are removed, and the session
                // only when nothing else remains inside it.
                match sessions.remove_empty_session(&candidate.session_id) {
                    Ok(true) => Err(RecordingError::NothingToRecover),
                    _ => {
                        state.failed.insert(candidate.session_id);
                        Err(RecordingError::OperationFailed)
                    }
                }
            }
            Err(error) => {
                state.failed.insert(candidate.session_id);
                eprintln!("Recording recovery failed: {error}");
                Err(RecordingError::OperationFailed)
            }
        }
    }
}

fn capture_failed_scan(error: io::Error) -> RecordingError {
    eprintln!("Recording recovery scan failed: {error}");
    RecordingError::OperationFailed
}

enum ArmError {
    SignedOut,
    /// The person took the start back before it recorded.
    Cancelled,
    Shutdown,
    Permission(RecordingError),
    Capture(io::Error),
}

impl ArmError {
    fn capture(error: io::Error) -> Self {
        Self::Capture(error)
    }
}

/// Wires the recording service into the app: gate sessions on the linked
/// owner's sign-in fence, publish events to the main window, and start the
/// poll worker.
pub(crate) fn initialize(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let app_data = app.path().app_data_dir()?;
    let gate: OwnerGate = {
        let handle = app.clone();
        Arc::new(move || match handle.try_state::<sign_in::ProfileSignIn>() {
            Some(sign_in) => {
                // One atomic snapshot: the lease and the generation always
                // come from the same live-lock read.
                let (fence, generation) = sign_in.owner_snapshot();
                GateView {
                    lease: fence.map(|fence| OwnerLease {
                        owner: owner_key(&fence),
                        generation: fence.generation,
                    }),
                    generation,
                }
            }
            None => GateView {
                lease: None,
                generation: 0,
            },
        })
    };
    let (events, mut event_rx) = mpsc::unbounded_channel::<RecordingStateChanged>();
    let service = Arc::new(RecordingService::new(
        app_data,
        SourceFactories::production(),
        gate,
        events,
    ));
    app.manage(Arc::clone(&service));
    let publisher = app.clone();
    let gate = Arc::clone(&service);
    tauri::async_runtime::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            // Delivery itself is fenced: an event queued under an older
            // generation is dropped here instead of reaching the webview.
            if !gate.event_is_current(&event) {
                continue;
            }
            if event
                .emit_to(&publisher, EventTarget::webview_window("main"))
                .is_err()
            {
                eprintln!("Could not publish the recording state.");
            }
        }
    });
    service.spawn_worker();
    Ok(())
}

/// Lowercase hex SHA-256 of the sign-in fence's issuer and subject, so no raw
/// user id or email ever appears in a recording path.
fn owner_key(fence: &sign_in::OwnerFence) -> String {
    let digest = Sha256::digest(format!("{}\n{}", fence.issuer, fence.user).as_bytes());
    let mut key = String::with_capacity(2 * digest.len());
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
    }
    key
}

/// App exit: signal shutdown through an atomic flag without taking the
/// capture lock, then run the final drain under one bounded deadline. The
/// first caller drives the drain and requests the final exit; later callers
/// return at once without driving anything. A session that could not be
/// finalized stays recoverable on disk.
pub(crate) async fn shutdown_bounded(service: Arc<RecordingService>, budget: Duration) {
    if !service.begin_shutdown() {
        return;
    }
    let _ = tokio::time::timeout(budget, service.shutdown()).await;
}

impl RecordingService {
    /// Signals shutdown once: the first caller drives the drain, any later
    /// caller returns at once.
    fn begin_shutdown(&self) -> bool {
        if self.shutdown_started.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.shutdown.store(true, Ordering::SeqCst);
        true
    }

    pub(crate) async fn shutdown(self: Arc<Self>) {
        self.shutdown.store(true, Ordering::SeqCst);
        // Join any admitted device open before draining: the arm releases the
        // admission when its prepared devices have opened or it was refused.
        let _admission = self.device_gate.lock().await;
        let worker = self.worker.lock().ok().and_then(|mut slot| slot.take());
        if let Some(worker) = worker {
            let _ = worker.await;
        }
        // One final serialized stop: drain the sources and write the marker.
        // A failed finalization leaves the session recoverable.
        let _ = self.stop().await;
        if let Ok(mut events) = self.events.lock() {
            *events = None;
        }
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) fn recording_status(service: State<'_, Arc<RecordingService>>) -> RecordingStatus {
    service.status()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn recording_start(
    service: State<'_, Arc<RecordingService>>,
    include_system_audio: bool,
) -> Result<RecordingStatus, RecordingError> {
    service.start(include_system_audio).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn recording_pause(
    service: State<'_, Arc<RecordingService>>,
) -> Result<RecordingStatus, RecordingError> {
    service.pause().await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn recording_resume(
    service: State<'_, Arc<RecordingService>>,
) -> Result<RecordingStatus, RecordingError> {
    service.resume().await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn recording_stop(
    service: State<'_, Arc<RecordingService>>,
) -> Result<Option<String>, RecordingError> {
    service.stop().await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn recording_recover(
    service: State<'_, Arc<RecordingService>>,
) -> Result<String, RecordingError> {
    service.recover().await
}

#[cfg(test)]
#[path = "recording_tests.rs"]
mod tests;
