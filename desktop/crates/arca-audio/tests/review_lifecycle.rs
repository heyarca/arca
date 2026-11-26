use arca_audio::fake::{FixtureSource, ManualClock};
use arca_audio::{
    AudioSource, CaptureGate, Channel, MicrophoneSource, PcmPacket, Phase, Recording,
    RecordingArtifacts, SAMPLE_RATE, SourceEvent, SystemAudioSource,
};
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::tempdir;

fn pcm(value: f32, frames: usize) -> SourceEvent {
    SourceEvent::Pcm(PcmPacket {
        sample_rate: SAMPLE_RATE,
        channels: 1,
        samples: vec![value; frames],
    })
}

#[test]
fn no_callback_and_empty_callbacks_never_start_the_clock_or_publish_a_recording() {
    let parent = tempdir().unwrap();
    for (index, events) in [vec![], vec![pcm(0.0, 0)]].into_iter().enumerate() {
        let path = parent.path().join(index.to_string());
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
        assert!(RecordingArtifacts::open_finished(&path).is_err());
    }
}

#[test]
fn silence_is_capture_but_a_stalled_required_track_interrupts() {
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
            Ok(self.0.then(|| pcm(0.0, 1)))
        }
    }
    impl MicrophoneSource for UntilStopped {}
    let system = FixtureSource::new([vec![pcm(0.0, 16)]]);
    let mut r = Recording::new(
        Box::new(UntilStopped(false)),
        Some(Box::new(system)),
        Box::new(clock.clone()),
    );
    r.start(&parent.path().join("silence")).unwrap();
    assert_eq!(r.poll().unwrap().phase, Phase::Recording);
    clock.advance(Duration::from_secs(10));
    assert_eq!(r.poll().unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(r.snapshot().phase, Phase::Recovering);
    assert_eq!(r.snapshot().elapsed, Duration::ZERO);
    assert_eq!(
        r.stop().unwrap().duration(Channel::SystemAudio),
        Duration::from_millis(1)
    );
}

struct ScriptedMic {
    starts: usize,
    events: VecDeque<io::Result<SourceEvent>>,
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
        self.events.pop_front().transpose()
    }
}
impl MicrophoneSource for ScriptedMic {}

#[test]
fn manual_resume_failure_allows_stop_or_retry() {
    let parent = tempdir().unwrap();
    for retry in [false, true] {
        let mic = ScriptedMic {
            starts: 0,
            events: [Ok(pcm(0.0, 8))].into(),
            fail_second_start: true,
        };
        let mut r = Recording::new(Box::new(mic), None, Box::new(ManualClock::default()));
        r.start(&parent.path().join(retry.to_string())).unwrap();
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
        let mic = ScriptedMic {
            starts: 0,
            events: [
                Ok(pcm(0.5, 100)),
                Err(io::Error::other("Synthetic discontinuity")),
                Ok(pcm(-0.5, 4)),
            ]
            .into(),
            fail_second_start: false,
        };
        let system = FixtureSource::new([vec![pcm(0.5, 1_200)]]);
        let mut r = Recording::new(
            Box::new(mic),
            Some(Box::new(system)),
            Box::new(ManualClock::default()),
        );
        r.start(&parent.path().join(stop.to_string())).unwrap();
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
        if self.system {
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
        if self.system {
            self.clock.advance(Duration::from_secs(60));
        }
        self.delivered = false;
        Ok(())
    }
    fn stop(&mut self) {}
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        Ok(
            (self.gate.is_open() && !std::mem::replace(&mut self.delivered, true))
                .then(|| pcm(0.5, 8)),
        )
    }
}
impl MicrophoneSource for OrderedSource {}
impl SystemAudioSource for OrderedSource {}

#[test]
fn delayed_second_source_arms_before_the_shared_gate_at_start_and_rebind() {
    let parent = tempdir().unwrap();
    let clock = ManualClock::default();
    let trace = Arc::new(Mutex::new(Vec::new()));
    let source = |system| OrderedSource {
        system,
        trace: trace.clone(),
        gate: CaptureGate::default(),
        clock: clock.clone(),
        delivered: true,
    };
    let mut r = Recording::new(
        Box::new(source(false)),
        Some(Box::new(source(true))),
        Box::new(clock),
    );
    r.start(&parent.path().join("aligned")).unwrap();
    assert_eq!(r.snapshot().elapsed, Duration::ZERO);
    assert_eq!(r.poll().unwrap().phase, Phase::Recording);
    r.device_changed().unwrap();
    assert_eq!(r.snapshot().elapsed, Duration::ZERO);
    assert_eq!(r.poll().unwrap().phase, Phase::Recording);
    let sequence = ["prepare mic", "prepare system", "arm system", "arm mic"];
    assert_eq!(*trace.lock().unwrap(), sequence.repeat(2));
    assert_eq!(
        r.stop()
            .unwrap()
            .files
            .iter()
            .map(|f| f.frames)
            .collect::<Vec<_>>(),
        [8; 4]
    );
}
