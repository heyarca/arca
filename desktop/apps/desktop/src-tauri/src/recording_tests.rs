use std::{io, path::Path, sync::Arc, time::Duration};

use arca_audio::{
    AudioSource, CaptureGate, PcmPacket, SAMPLE_RATE, SourceEvent, SystemAudioSource,
    fake::{FixtureSource, ManualClock},
};
use tempfile::tempdir;
use tokio::sync::mpsc;

use super::*;

const PACKET_FRAMES: usize = 1_600;

/// A packet run of 0.1 second packets. Each worker poll admits up to 32
/// packets, so a 96 packet run keeps elapsed time growing across three polls.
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

fn factories(
    microphone: impl Fn() -> Box<dyn MicrophoneSource> + Send + Sync + 'static,
    system_audio: impl Fn() -> Box<dyn SystemAudioSource> + Send + Sync + 'static,
    clock: &ManualClock,
    permitted: bool,
) -> SourceFactories {
    let cloned_clock = clock.clone();
    SourceFactories {
        microphone: Arc::new(microphone),
        system_audio: Arc::new(system_audio),
        clock: Arc::new(move || Box::new(cloned_clock.clone())),
        microphone_permission: Arc::new(move || {
            let allowed = permitted;
            Box::pin(async move {
                if allowed {
                    Ok(())
                } else {
                    Err(RecordingError::MicrophoneDenied)
                }
            }) as PermissionFuture
        }),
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
        permitted,
    );
    (clock, factories)
}

fn service(
    root: &Path,
    factories: SourceFactories,
    linked: bool,
    crashed: Option<String>,
) -> (
    Arc<RecordingService>,
    mpsc::UnboundedReceiver<RecordingStateChanged>,
) {
    let (events, receiver) = mpsc::unbounded_channel();
    let gate: LinkedGate = Arc::new(move || linked);
    (
        Arc::new(RecordingService::new(
            root.to_path_buf(),
            factories,
            gate,
            crashed,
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
async fn start_publishes_events_with_increasing_elapsed() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(96)]);
    let (service, mut events) = service(root.path(), factories, true, None);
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
    let (service, mut events) = service(root.path(), factories, true, None);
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
    let (service, mut events) = service(root.path(), factories, true, None);
    let started = service.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;

    let session = service.stop().await.unwrap();
    assert_eq!(session, started.session_id.unwrap());
    let directory = root.path().join(&session);
    assert!(directory.join("finished").is_file());
    let status = service.status();
    assert_eq!(status.phase, RecordingPhase::Finished);
    assert_eq!(status.elapsed_ms, 3_200);
    assert_eq!(status.session_id.as_deref(), Some(session.as_str()));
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
    let (service, _events) = service(root.path(), factories, true, None);
    let started = service.start(false).await.unwrap();
    assert!(service.start(true).await.unwrap_err() == RecordingError::AlreadyRecording);
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    let status = service.status();
    assert_eq!(status.session_id, started.session_id);
    assert_eq!(status.elapsed_ms, 3_200);
    let session_directories = std::fs::read_dir(root.path()).unwrap().count();
    assert_eq!(session_directories, 1);
}

#[tokio::test]
async fn start_requires_the_linked_sign_in() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let (service, _events) = service(root.path(), factories, false, None);
    assert!(service.start(false).await.unwrap_err() == RecordingError::NotLinked);
    assert_eq!(service.status().phase, RecordingPhase::Idle);
    assert!(service.recover().await.unwrap_err() == RecordingError::NotLinked);
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn denied_microphone_permission_is_reported_before_capture() {
    let root = tempdir().unwrap();
    let (_clock, factories) = speech_clock_and_factories(false, vec![packets(32)]);
    let (service, _events) = service(root.path(), factories, true, None);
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
        true,
    );
    let (service, _events) = service(root.path(), factories, true, None);
    let attempted = service.start(true).await.unwrap_err();
    assert!(attempted == RecordingError::SystemAudioUnavailable);

    // The microphone session survived the failed tap and keeps recording.
    clock.advance(Duration::from_millis(100));
    service.poll_tick().await;
    let status = service.status();
    assert_eq!(status.phase, RecordingPhase::Recording);
    assert_eq!(status.elapsed_ms, 3_200);
    let session = status.session_id.expect("The microphone session is active");
    let directory = root.path().join(&session);
    assert!(directory.join("microphone.caf").is_file());
    assert!(!directory.join("systemAudio.caf").exists());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn recover_finalizes_a_crashed_session() {
    let root = tempdir().unwrap();
    let (clock, factories) = speech_clock_and_factories(true, vec![packets(32)]);
    let (captured, _events) = service(root.path(), factories, true, None);
    captured.start(false).await.unwrap();
    clock.advance(Duration::from_millis(100));
    captured.poll_tick().await;
    // Simulate a process kill: the active recording is dropped without stop.
    let session = captured.status().session_id.expect("The session is active");
    drop(captured);
    let directory = root.path().join(&session);
    assert!(!directory.join("finished").exists());

    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let (recovery, mut events) = service(root.path(), factories, true, Some(session.clone()));
    assert_eq!(recovery.recover().await.unwrap(), session);
    assert!(directory.join("finished").is_file());
    let status = recovery.status();
    assert_eq!(status.phase, RecordingPhase::Finished);
    assert_eq!(status.session_id.as_deref(), Some(session.as_str()));
    assert_eq!(status.elapsed_ms, 3_200);
    assert!(recovery.recover().await.unwrap_err() == RecordingError::NothingToRecover);
    assert_eq!(drain_events(&mut events), Vec::new());
}

#[tokio::test]
async fn recover_removes_a_crashed_session_without_audio() {
    let root = tempdir().unwrap();
    // A session directory left by a killed start: created, never armed.
    let crashed = root.path().join("crashed-session");
    std::fs::create_dir_all(crashed.join("part-1")).unwrap();
    let (_clock, factories) = speech_clock_and_factories(true, Vec::new());
    let (recovery, _events) = service(root.path(), factories, true, Some("crashed-session".into()));
    assert!(recovery.recover().await.unwrap_err() == RecordingError::NothingToRecover);
    assert!(!crashed.exists());
}
