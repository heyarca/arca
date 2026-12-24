use arca_audio::fake::{FixtureSource, ManualClock};
use arca_audio::{
    AudioSource, CaptureGate, Channel, MicrophoneSource, OwnerSessions, PcmPacket, Phase,
    Recording, RecordingArtifacts, SAMPLE_RATE, SessionDir, Snapshot, SourceEvent,
    SystemAudioSource,
};
use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;

/// Prepares a manifest-bearing session directory under `parent`.
fn prepared(parent: &Path, index: u32) -> SessionDir {
    let sessions = OwnerSessions::open(parent, "tests").unwrap();
    sessions
        .create(&format!("00000000-0000-4000-8000-{index:012}"))
        .unwrap()
}

fn pcm(value: f32, frames: usize) -> SourceEvent {
    SourceEvent::Pcm(PcmPacket {
        sample_rate: SAMPLE_RATE,
        channels: 1,
        samples: vec![value; frames],
    })
}

/// Polls until system audio, which opens on its own thread, has joined the part this track is in.
fn poll_until_joined(recording: &mut Recording, track: &Path) -> Snapshot {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        let snapshot = recording.poll().unwrap();
        if track.exists() {
            return snapshot;
        }
        assert!(Instant::now() < limit, "system audio never joined");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn no_callback_and_empty_callbacks_never_start_the_clock_or_publish_a_recording() {
    let parent = tempdir().unwrap();
    for (index, events) in [vec![], vec![pcm(0.0, 0)]].into_iter().enumerate() {
        let path = prepared(parent.path(), index as u32 + 1);
        let clock = ManualClock::default();
        let mut r = Recording::new(
            Box::new(FixtureSource::new([events])),
            None,
            Box::new(clock.clone()),
        );
        r.start(&path).unwrap();
        clock.advance(Duration::from_secs(1));
        assert_eq!(r.poll().unwrap().phase, Phase::Starting);
        assert_eq!(r.snapshot().elapsed, Duration::ZERO);
        clock.advance(Duration::from_secs(60));
        assert_eq!(r.poll().unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(r.snapshot().phase, Phase::Recovering);
        assert_eq!(r.stop().unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert!(RecordingArtifacts::open_finished(path.path()).is_err());
    }
}

#[test]
fn silence_is_capture_and_a_stalled_microphone_interrupts_even_while_system_audio_goes_on() {
    let parent = tempdir().unwrap();
    let clock = ManualClock::default();
    struct UntilStopped(bool);
    impl AudioSource for UntilStopped {
        fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
            Ok(())
        }
        fn start(&mut self) -> io::Result<()> {
            self.0 = true;
            Ok(())
        }
        fn stop(&mut self) {
            self.0 = false;
        }
        fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
            Ok(self.0.then(|| pcm(0.5, 1)))
        }
    }
    impl SystemAudioSource for UntilStopped {}
    let mic = FixtureSource::new([vec![pcm(0.0, 16)]]);
    let mut r = Recording::new(
        Box::new(mic),
        Some(Box::new(UntilStopped(false))),
        Box::new(clock.clone()),
    );
    let session = prepared(parent.path(), 0);
    r.start(&session).unwrap();
    let joined = poll_until_joined(&mut r, &session.path().join("systemAudio.caf"));
    assert_eq!(joined.phase, Phase::Recording);
    clock.advance(Duration::from_secs(10));
    assert_eq!(r.poll().unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(r.snapshot().phase, Phase::Recovering);
    assert!(r.snapshot().system_audio, "it was arriving until now");
    let elapsed = r.snapshot().elapsed;
    let artifacts = r.stop().unwrap();
    assert!(!r.snapshot().system_audio, "nothing arrives after the end");
    assert_eq!(
        artifacts.duration(Channel::Microphone),
        Duration::from_millis(1)
    );
    assert!(artifacts.duration(Channel::SystemAudio) >= joined.elapsed);
    assert_eq!(elapsed, artifacts.elapsed());
}

#[derive(Default)]
struct ScriptedMic {
    starts: usize,
    /// Shared, so a test decides when the next event arrives.
    events: Arc<Mutex<VecDeque<io::Result<SourceEvent>>>>,
    fail_second_start: bool,
}

impl AudioSource for ScriptedMic {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        self.starts += 1;
        if self.fail_second_start && self.starts == 2 {
            Err(io::Error::from(io::ErrorKind::NotFound))
        } else {
            Ok(())
        }
    }
    fn stop(&mut self) {}
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        self.events.lock().unwrap().pop_front().transpose()
    }
}
impl MicrophoneSource for ScriptedMic {}

#[test]
fn manual_resume_failure_allows_stop_or_retry() {
    let parent = tempdir().unwrap();
    for retry in [false, true] {
        let mic = ScriptedMic {
            fail_second_start: true,
            ..Default::default()
        };
        mic.events.lock().unwrap().push_back(Ok(pcm(0.0, 8)));
        let mut r = Recording::new(Box::new(mic), None, Box::new(ManualClock::default()));
        r.start(&prepared(parent.path(), 20 + retry as u32))
            .unwrap();
        r.poll().unwrap();
        r.pause().unwrap();
        assert_eq!(r.resume().unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(r.snapshot().phase, Phase::Recovering);
        if retry {
            r.resume().unwrap();
        }
        assert_eq!(r.stop().unwrap().files[0].frames, 8);
    }
}

#[test]
fn interrupting_the_mic_keeps_both_contiguous_prefixes_even_during_stop() {
    let parent = tempdir().unwrap();
    for stop in [false, true] {
        let mic = ScriptedMic::default();
        let events = mic.events.clone();
        events.lock().unwrap().push_back(Ok(pcm(0.5, 100)));
        let system = FixtureSource::new([vec![pcm(0.5, 1_200)]]);
        let mut r = Recording::new(
            Box::new(mic),
            Some(Box::new(system)),
            Box::new(ManualClock::default()),
        );
        let session = prepared(parent.path(), 30 + stop as u32);
        r.start(&session).unwrap();
        poll_until_joined(&mut r, &session.path().join("systemAudio.caf"));
        events.lock().unwrap().extend([
            Err(io::Error::other("Synthetic discontinuity")),
            Ok(pcm(-0.5, 4)),
        ]);
        if stop {
            r.stop().unwrap_err();
        } else {
            r.poll().unwrap_err();
        }
        assert_eq!(r.snapshot().phase, Phase::Recovering);
        let saved = r.stop().unwrap();
        assert_eq!(
            saved
                .files
                .iter()
                .map(|file| (file.channel, file.frames))
                .collect::<Vec<_>>(),
            [(Channel::Microphone, 100), (Channel::SystemAudio, 1_200)]
        );
    }
}

struct OrderedSource {
    system: bool,
    route_changed: Arc<AtomicBool>,
    trace: Arc<Mutex<Vec<&'static str>>>,
    gate: CaptureGate,
    clock: ManualClock,
    delivered: bool,
}

impl AudioSource for OrderedSource {
    fn prepare(&mut self, gate: CaptureGate) -> io::Result<()> {
        self.gate = gate;
        assert!(!self.gate.is_open());
        self.trace.lock().unwrap().push(if self.system {
            "prepare system"
        } else {
            "prepare mic"
        });
        // Time spent opening the microphone is not time without its frames.
        if !self.system {
            self.clock.advance(Duration::from_secs(60));
        }
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        assert!(!self.gate.is_open());
        self.trace
            .lock()
            .unwrap()
            .push(if self.system { "arm system" } else { "arm mic" });
        if !self.system {
            self.clock.advance(Duration::from_secs(60));
        }
        self.delivered = false;
        Ok(())
    }
    fn stop(&mut self) {}
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        if !self.system && self.route_changed.swap(false, Ordering::AcqRel) {
            return Ok(Some(SourceEvent::DeviceChanged));
        }
        Ok(
            (self.gate.is_open() && !std::mem::replace(&mut self.delivered, true))
                .then(|| pcm(0.5, 8)),
        )
    }
}
impl MicrophoneSource for OrderedSource {}
impl SystemAudioSource for OrderedSource {}

#[test]
fn source_route_event_rebinds_on_poll_after_initial_pcm() {
    let parent = tempdir().unwrap();
    let clock = ManualClock::default();
    let trace = Arc::new(Mutex::new(Vec::new()));
    let route_changed = Arc::new(AtomicBool::new(false));
    let source = |system| OrderedSource {
        system,
        route_changed: route_changed.clone(),
        trace: trace.clone(),
        gate: CaptureGate::default(),
        clock: clock.clone(),
        delivered: true,
    };
    let mut r = Recording::new(
        Box::new(source(false)),
        Some(Box::new(source(true))),
        Box::new(clock.clone()),
    );
    let session = prepared(parent.path(), 1);
    r.start(&session).unwrap();
    assert_eq!(r.snapshot().elapsed, Duration::ZERO);
    let initial = poll_until_joined(&mut r, &session.path().join("systemAudio.caf"));
    assert_eq!(initial.phase, Phase::Recording);

    // The microphone never waits for system audio, which opens after it.
    let sequence = ["prepare mic", "arm mic", "prepare system", "arm system"];
    clock.advance(Duration::from_secs(1));
    route_changed.store(true, Ordering::Release);
    assert_eq!(*trace.lock().unwrap(), sequence);
    let rebinding = r.poll().unwrap();
    assert_eq!(rebinding.phase, Phase::Recovering);

    let rebound = poll_until_joined(&mut r, &session.path().join("part-1/systemAudio.caf"));
    assert_eq!(*trace.lock().unwrap(), sequence.repeat(2));
    assert_eq!(rebound.phase, Phase::Recording);
    assert_eq!(initial.elapsed, Duration::from_micros(500));
    assert_eq!(rebinding.elapsed, initial.elapsed);
    assert_eq!(rebound.elapsed, Duration::from_millis(1));
    let artifacts = r.stop().unwrap();
    assert_eq!(
        artifacts
            .files
            .iter()
            .map(|f| (f.part, f.channel, f.frames))
            .collect::<Vec<_>>(),
        [
            (0, Channel::Microphone, 8),
            (0, Channel::SystemAudio, 8),
            (1, Channel::Microphone, 8),
            (1, Channel::SystemAudio, 8),
        ]
    );
}

#[test]
fn stop_and_timeout_then_stop_report_the_same_captured_duration() {
    let parent = tempdir().unwrap();
    let captured = Duration::from_millis(10);
    for timeout_first in [true, false] {
        let path = prepared(parent.path(), 40 + timeout_first as u32);
        let clock = ManualClock::default();
        let mut r = Recording::new(
            Box::new(FixtureSource::new([vec![pcm(0.25, 160)]])),
            None,
            Box::new(clock.clone()),
        );
        r.start(&path).unwrap();
        let mut elapsed = vec![r.poll().unwrap().elapsed];
        for _ in 1..40 {
            clock.advance(Duration::from_millis(50));
            elapsed.push(r.poll().unwrap().elapsed);
        }
        clock.advance(Duration::from_millis(50));
        if timeout_first {
            assert_eq!(r.poll().unwrap_err().kind(), io::ErrorKind::TimedOut);
            elapsed.push(r.snapshot().elapsed);
        }
        let artifacts = r.stop().unwrap();
        elapsed.push(r.snapshot().elapsed);
        assert!(
            elapsed.windows(2).all(|pair| pair[0] <= pair[1]),
            "Non-monotonic elapsed: {elapsed:?}"
        );
        assert!(
            elapsed.iter().all(|duration| *duration == captured),
            "Elapsed differs from captured frames: {elapsed:?}"
        );
        assert_eq!(r.snapshot().phase, Phase::Finished);
        assert_eq!(artifacts.elapsed(), captured);
        assert_eq!(
            RecordingArtifacts::open_finished(path.path())
                .unwrap()
                .elapsed(),
            captured
        );
    }
}
