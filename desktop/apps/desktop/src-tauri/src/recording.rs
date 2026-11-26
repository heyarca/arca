use std::{
    future::Future,
    io,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use arca_audio::{
    Clock, MicrophoneSource, MonotonicClock, Phase, Recording, SystemAudioSource,
    macos::{CoreAudioSystemAudio, CpalMicrophone},
};
use serde::Serialize;
use tauri::{AppHandle, EventTarget, Manager, State};
use tauri_specta::Event;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::sign_in;

/// The worker polls capture on this cadence. The UI reads elapsed time from
/// the resulting events, so no audio samples and no file access cross IPC.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const RECORDINGS_DIRECTORY: &str = "recordings";
const FINISHED_MARKER: &str = "finished";

type MicrophoneFactory = Arc<dyn Fn() -> Box<dyn MicrophoneSource> + Send + Sync>;
type SystemAudioFactory = Arc<dyn Fn() -> Box<dyn SystemAudioSource> + Send + Sync>;
type ClockFactory = Arc<dyn Fn() -> Box<dyn Clock> + Send + Sync>;
type PermissionCheck = Arc<dyn Fn() -> PermissionFuture + Send + Sync>;
type LinkedGate = Arc<dyn Fn() -> bool + Send + Sync>;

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
    elapsed_ms: u64,
    session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingStateChanged {
    phase: RecordingPhase,
    elapsed_ms: u64,
    session_id: Option<String>,
}

impl From<&RecordingStatus> for RecordingStateChanged {
    fn from(status: &RecordingStatus) -> Self {
        Self {
            phase: status.phase,
            elapsed_ms: status.elapsed_ms,
            session_id: status.session_id.clone(),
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
    active: Option<ActiveRecording>,
    finished: Option<FinishedRecording>,
    /// A session directory without a completion marker. Only recovery finishes it.
    crashed: Option<String>,
    last_emitted: Option<RecordingStateChanged>,
}

struct ActiveRecording {
    session_id: String,
    recording: Recording,
}

struct FinishedRecording {
    session_id: String,
    elapsed_ms: u64,
}

pub(crate) struct RecordingService {
    state: Mutex<ServiceState>,
    events: mpsc::UnboundedSender<RecordingStateChanged>,
    factories: SourceFactories,
    recordings_root: PathBuf,
    linked: LinkedGate,
}

impl RecordingService {
    pub(crate) fn new(
        recordings_root: PathBuf,
        factories: SourceFactories,
        linked: LinkedGate,
        crashed: Option<String>,
        events: mpsc::UnboundedSender<RecordingStateChanged>,
    ) -> Self {
        Self {
            state: Mutex::new(ServiceState {
                active: None,
                finished: None,
                crashed,
                last_emitted: None,
            }),
            events,
            factories,
            recordings_root,
            linked,
        }
    }

    /// Spawns the poll worker. Only the worker publishes events, including the
    /// state changes caused by commands, so events stay ordered.
    pub(crate) fn spawn_worker(self: &Arc<Self>) {
        let service = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let mut ticks = tokio::time::interval(POLL_INTERVAL);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                if service.poll_tick().await.is_none() {
                    break;
                }
            }
        });
    }

    /// One worker step: poll capture and publish a changed state. A failed
    /// poll leaves the prior audio recoverable: a timed-out source keeps the
    /// session in `recovering`, while a failed part store moves the session to
    /// the crashed slot for `recording_recover`.
    async fn poll_tick(&self) -> Option<()> {
        let mut state = self.state.lock().ok()?;
        if let Some(active) = state.active.as_mut()
            && let Err(error) = active.recording.poll()
        {
            if active.recording.snapshot().phase == Phase::Failed
                && let Some(active) = state.active.take()
            {
                state.crashed = Some(active.session_id);
            }
            if error.kind() != io::ErrorKind::TimedOut {
                eprintln!("Recording capture failed: {error}");
            }
        }
        let event = RecordingStateChanged::from(&Self::status_of(&state));
        if state.last_emitted.as_ref() != Some(&event) {
            let _ = self.events.send(event.clone());
            state.last_emitted = Some(event);
        }
        Some(())
    }

    pub(crate) fn status(&self) -> RecordingStatus {
        match self.state.lock() {
            Ok(state) => Self::status_of(&state),
            Err(_) => RecordingStatus {
                phase: RecordingPhase::Failed,
                elapsed_ms: 0,
                session_id: None,
            },
        }
    }

    fn status_of(state: &ServiceState) -> RecordingStatus {
        if let Some(active) = &state.active {
            let snapshot = active.recording.snapshot();
            RecordingStatus {
                phase: snapshot.phase.into(),
                elapsed_ms: elapsed_ms(snapshot.elapsed),
                session_id: Some(active.session_id.clone()),
            }
        } else if let Some(finished) = &state.finished {
            RecordingStatus {
                phase: RecordingPhase::Finished,
                elapsed_ms: finished.elapsed_ms,
                session_id: Some(finished.session_id.clone()),
            }
        } else {
            RecordingStatus {
                phase: RecordingPhase::Idle,
                elapsed_ms: 0,
                session_id: None,
            }
        }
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

fn elapsed_ms(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

fn locked<T>(_: std::sync::PoisonError<T>) -> RecordingError {
    RecordingError::OperationFailed
}

fn capture_failed(operation: &str, error: io::Error) -> RecordingError {
    eprintln!("Recording {operation} failed: {error}");
    RecordingError::OperationFailed
}

/// The sign-in snapshot publishes only its wire form across modules, so the
/// linked check reads the same shape the main window receives.
fn is_linked(snapshot: &sign_in::SignInStateChanged) -> bool {
    let Ok(value) = serde_json::to_value(snapshot) else {
        return false;
    };
    value
        .get("state")
        .and_then(|state| state.get("status"))
        .and_then(|status| status.as_str())
        .is_some_and(|status| status == "linked")
}

/// A failed start never produced audio: its empty session directory can go.
fn remove_failed_session(directory: &Path) {
    let _ = std::fs::remove_dir_all(directory);
}

impl RecordingService {
    pub(crate) async fn start(
        self: &Arc<Self>,
        include_system_audio: bool,
    ) -> Result<RecordingStatus, RecordingError> {
        if !(self.linked)() {
            return Err(RecordingError::NotLinked);
        }
        (self.factories.microphone_permission)().await?;
        match self.begin_session(include_system_audio).await {
            Ok(status) => Ok(status),
            Err(BeginError::Busy) => Err(RecordingError::AlreadyRecording),
            Err(BeginError::Capture(error)) => {
                eprintln!("Recording start failed: {error}");
                // The system audio tap has no consent preflight and may fail on
                // first use. Retrying without it attributes the failure: if the
                // microphone also fails, starting is broken; otherwise the
                // session continues with the microphone only.
                if !include_system_audio {
                    return Err(RecordingError::StartFailed);
                }
                match self.begin_session(false).await {
                    Ok(_) => Err(RecordingError::SystemAudioUnavailable),
                    Err(BeginError::Busy) => Err(RecordingError::AlreadyRecording),
                    Err(BeginError::Capture(error)) => {
                        eprintln!("Recording start failed: {error}");
                        Err(RecordingError::StartFailed)
                    }
                }
            }
        }
    }

    async fn begin_session(
        &self,
        include_system_audio: bool,
    ) -> Result<RecordingStatus, BeginError> {
        if self.state.lock().map_err(poisoned)?.active.is_some() {
            return Err(BeginError::Busy);
        }
        let session_id = Uuid::new_v4().to_string();
        let directory = self.recordings_root.join(&session_id);
        let recording = self.build_recording(include_system_audio);
        let armed = tokio::task::spawn_blocking(move || {
            let mut recording = recording;
            let result = recording.start(&directory);
            (recording, result)
        })
        .await;
        let (recording, result) = match armed {
            Ok(paired) => paired,
            Err(error) => {
                remove_failed_session(&self.recordings_root.join(&session_id));
                return Err(BeginError::Capture(io::Error::other(error)));
            }
        };
        let mut state = self.state.lock().map_err(poisoned)?;
        if state.active.is_some() {
            drop(state);
            remove_failed_session(&self.recordings_root.join(&session_id));
            return Err(BeginError::Busy);
        }
        match result {
            Ok(()) => {
                state.active = Some(ActiveRecording {
                    session_id,
                    recording,
                });
                Ok(Self::status_of(&state))
            }
            Err(error) => {
                drop(state);
                remove_failed_session(&self.recordings_root.join(&session_id));
                Err(BeginError::Capture(error))
            }
        }
    }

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
            Ok(Self::status_of(&state))
        })
        .await
        .map_err(|_| RecordingError::OperationFailed)??;
        Ok(paused)
    }

    pub(crate) async fn resume(self: &Arc<Self>) -> Result<RecordingStatus, RecordingError> {
        let service = Arc::clone(self);
        let resumed = tokio::task::spawn_blocking(move || {
            let mut state = service.state.lock().map_err(locked)?;
            let Some(active) = state.active.as_mut() else {
                return Err(RecordingError::NoRecording);
            };
            active
                .recording
                .resume()
                .map_err(|error| capture_failed("resume", error))?;
            Ok(Self::status_of(&state))
        })
        .await
        .map_err(|_| RecordingError::OperationFailed)??;
        Ok(resumed)
    }

    /// Returns the session id of the finished recording. A failed stop leaves
    /// the audio on disk without the marker and moves the session to the
    /// crashed slot, where `recording_recover` can finalize it.
    pub(crate) async fn stop(self: &Arc<Self>) -> Result<String, RecordingError> {
        let service = Arc::clone(self);
        let stopped = tokio::task::spawn_blocking(move || {
            let mut state = service.state.lock().map_err(locked)?;
            let Some(active) = state.active.as_mut() else {
                return Err(RecordingError::NoRecording);
            };
            let session_id = active.session_id.clone();
            match active.recording.stop() {
                Ok(artifacts) => {
                    state.active = None;
                    state.finished = Some(FinishedRecording {
                        session_id: session_id.clone(),
                        elapsed_ms: elapsed_ms(artifacts.elapsed()),
                    });
                    Ok(session_id)
                }
                Err(error) => {
                    state.active = None;
                    state.crashed = Some(session_id);
                    eprintln!("Recording stop failed: {error}");
                    Err(RecordingError::OperationFailed)
                }
            }
        })
        .await
        .map_err(|_| RecordingError::OperationFailed)??;
        Ok(stopped)
    }

    /// Finishes the crashed session found at startup (or left by a failed
    /// stop) without opening a device. A crashed directory that holds no audio
    /// is removed instead of kept for retry.
    pub(crate) async fn recover(self: &Arc<Self>) -> Result<String, RecordingError> {
        if !(self.linked)() {
            return Err(RecordingError::NotLinked);
        }
        let service = Arc::clone(self);
        let recovered = tokio::task::spawn_blocking(move || {
            let mut state = service.state.lock().map_err(locked)?;
            if state.active.is_some() {
                return Err(RecordingError::AlreadyRecording);
            }
            let Some(session_id) = state.crashed.clone() else {
                return Err(RecordingError::NothingToRecover);
            };
            let directory = service.recordings_root.join(&session_id);
            let mut recording = service.build_recording(false);
            let finished = recording
                .recover(&directory)
                .and_then(|_| recording.stop().map(|artifacts| artifacts.elapsed()));
            match finished {
                Ok(elapsed) => {
                    state.crashed = None;
                    state.finished = Some(FinishedRecording {
                        elapsed_ms: elapsed_ms(elapsed),
                        session_id: session_id.clone(),
                    });
                    Ok(session_id)
                }
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    let _ = std::fs::remove_dir_all(&directory);
                    state.crashed = None;
                    Err(RecordingError::NothingToRecover)
                }
                Err(error) => {
                    eprintln!("Recording recovery failed: {error}");
                    Err(RecordingError::OperationFailed)
                }
            }
        })
        .await
        .map_err(|_| RecordingError::OperationFailed)??;
        Ok(recovered)
    }
}

enum BeginError {
    Busy,
    Capture(io::Error),
}

fn poisoned<T>(_: std::sync::PoisonError<T>) -> BeginError {
    BeginError::Capture(io::Error::other("Recording service is unavailable"))
}

/// Wires the recording service into the app: scan for a crashed session, gate
/// new sessions on the linked sign-in state, publish events to the main
/// window, and start the poll worker.
pub(crate) fn initialize(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let recordings_root = app.path().app_data_dir()?.join(RECORDINGS_DIRECTORY);
    let crashed = scan_crashed(&recordings_root);
    let handle = app.clone();
    let linked: LinkedGate = Arc::new(move || {
        handle
            .try_state::<sign_in::ProfileSignIn>()
            .is_some_and(|sign_in| is_linked(&sign_in::sign_in_state(sign_in)))
    });
    let (events, mut event_rx) = mpsc::unbounded_channel::<RecordingStateChanged>();
    let service = Arc::new(RecordingService::new(
        recordings_root,
        SourceFactories::production(),
        linked,
        crashed,
        events,
    ));
    app.manage(Arc::clone(&service));
    let publisher = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(event) = event_rx.recv().await {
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

/// The newest session directory without a completion marker. Marker and audio
/// safety are enforced again by `arca-audio` when recovery opens it.
fn scan_crashed(recordings_root: &Path) -> Option<String> {
    let mut newest: Option<(std::time::SystemTime, String)> = None;
    for entry in std::fs::read_dir(recordings_root).ok()?.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() || entry.path().join(FINISHED_MARKER).exists() {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if newest.as_ref().is_none_or(|(time, _)| modified > *time) {
            newest = Some((modified, name));
        }
    }
    newest.map(|(_, name)| name)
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
) -> Result<String, RecordingError> {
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
