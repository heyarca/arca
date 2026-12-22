//! What system audio may do to a recording: join it, and nothing else.

use super::*;
use crate::fake::ManualClock;
use crate::{Channel, OwnerSessions, PcmPacket, SAMPLE_RATE};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;
use tempfile::{TempDir, tempdir};

/// What a test decides about a source, also while another thread runs it.
#[derive(Default)]
struct Script {
    blocked: bool,
    refused: bool,
    opens: usize,
    events: VecDeque<SourceEvent>,
}

#[derive(Clone, Default)]
struct Scripted(Arc<(Mutex<Script>, Condvar)>);

impl Scripted {
    fn edit<T>(&self, change: impl FnOnce(&mut Script) -> T) -> T {
        let result = change(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
        result
    }

    fn send(&self, frames: usize) {
        self.edit(|script| script.events.push_back(pcm(1, vec![0.5; frames])));
    }
}

impl AudioSource for Scripted {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        self.edit(|script| script.opens += 1);
        let (script, changed) = &*self.0;
        let script = changed
            .wait_while(script.lock().unwrap(), |script| script.blocked)
            .unwrap();
        if script.refused {
            return Err(io::Error::other("Synthetic refusal"));
        }
        Ok(())
    }
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        Ok(self.edit(|script| script.events.pop_front()))
    }
    fn stop(&mut self) {}
}
impl MicrophoneSource for Scripted {}
impl SystemAudioSource for Scripted {}

fn pcm(channels: u16, samples: Vec<f32>) -> SourceEvent {
    SourceEvent::Pcm(PcmPacket {
        sample_rate: SAMPLE_RATE,
        channels,
        samples,
    })
}

struct Meeting {
    mic: Scripted,
    system: Scripted,
    clock: ManualClock,
    recording: Recording,
    session: SessionDir,
    _temp: TempDir,
}

impl Meeting {
    fn start(script: impl FnOnce(&mut Script)) -> Self {
        Self::start_with(Timing::quick(), script)
    }

    fn start_with(timing: Timing, script: impl FnOnce(&mut Script)) -> Self {
        let (mic, system) = (Scripted::default(), Scripted::default());
        system.edit(script);
        let clock = ManualClock::default();
        let mut recording = Recording::new(Box::new(mic.clone()), None, Box::new(clock.clone()));
        recording.system_audio = Some(JoiningAudio::new(Box::new(system.clone()), timing));
        let temp = tempdir().unwrap();
        let session = OwnerSessions::open(temp.path(), "tests")
            .unwrap()
            .create("00000000-0000-4000-8000-000000000001")
            .unwrap();
        recording.start(&session).unwrap();
        Self {
            mic,
            system,
            clock,
            recording,
            session,
            _temp: temp,
        }
    }

    /// A minute later, the microphone has delivered this much more.
    fn speak(&mut self, frames: usize) -> Snapshot {
        self.mic.send(frames);
        self.clock.advance(Duration::from_secs(60));
        self.recording.poll().unwrap()
    }

    /// Polls a microphone that has nothing new until system audio is there, or gone.
    fn wait_for_system_audio(&mut self, expected: bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        while self.recording.poll().unwrap().system_audio != expected {
            assert!(
                Instant::now() < limit,
                "system audio never became {expected}"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        // The answer can arrive just after this poll took what was delivered before it.
        self.recording.poll().unwrap();
    }

    /// Whether each frame of the system track is sound.
    fn heard(&self) -> Vec<bool> {
        let bytes = std::fs::read(self.session.path().join("systemAudio.caf")).unwrap();
        let samples = bytes[68..].as_chunks::<2>().0;
        samples.iter().map(|sample| *sample != [0, 0]).collect()
    }
}

fn channels(artifacts: &RecordingArtifacts) -> Vec<Channel> {
    artifacts.files.iter().map(|file| file.channel).collect()
}

#[test]
fn system_audio_that_never_opens_cannot_delay_pause_or_end_the_recording() {
    let started = Instant::now();
    let mut meeting = Meeting::start(|script| script.blocked = true);
    for _ in 0..10 {
        let snapshot = meeting.speak(1_600);
        assert_eq!(snapshot.phase, Phase::Recording);
        assert!(!snapshot.system_audio);
    }
    meeting.recording.pause().unwrap();
    meeting.recording.resume().unwrap();
    assert_eq!(meeting.speak(1_600).phase, Phase::Recording);
    let artifacts = meeting.recording.stop().unwrap();
    assert_eq!(channels(&artifacts), [Channel::Microphone; 2]);
    assert_eq!(artifacts.elapsed(), Duration::from_millis(1_100));
    let system = meeting.system.clone();
    drop(meeting);
    assert!(started.elapsed() < Duration::from_secs(10));
    // The one call that is stuck in the source is all that is left.
    assert!(system.edit(|script| script.opens) <= 1);
    system.edit(|script| script.blocked = false);
}

#[test]
fn system_audio_that_never_delivers_or_is_refused_is_tried_again_and_reported_once() {
    for refused in [false, true] {
        let mut meeting = Meeting::start(|script| script.refused = refused);
        let limit = Instant::now() + Duration::from_secs(20);
        while meeting.system.edit(|script| script.opens) < 4 {
            assert!(Instant::now() < limit, "system audio was not opened again");
            assert_eq!(meeting.speak(16).phase, Phase::Recording);
            std::thread::sleep(Duration::from_millis(1));
        }
        let issue = meeting.recording.take_system_audio_issue().unwrap();
        assert_eq!(issue.kind() == io::ErrorKind::TimedOut, !refused);
        assert!(meeting.recording.take_system_audio_issue().is_none());
        assert!(!meeting.recording.snapshot().system_audio);
        // It joins once it works, however late.
        meeting.system.edit(|script| script.refused = false);
        meeting.system.send(16);
        meeting.wait_for_system_audio(true);
        let artifacts = meeting.recording.stop().unwrap();
        assert_eq!(
            channels(&artifacts),
            [Channel::Microphone, Channel::SystemAudio]
        );
    }
}

#[test]
fn system_audio_that_joins_late_or_returns_after_a_stall_stays_on_the_same_timeline() {
    let mut meeting = Meeting::start(|_| {});
    meeting.speak(8_000);
    meeting.system.send(800);
    meeting.wait_for_system_audio(true);
    let mut expected = [vec![false; 7_200], vec![true; 800]].concat();
    assert!(meeting.heard() == expected);

    // Nothing for a while, and the recording goes on with the microphone.
    meeting.wait_for_system_audio(false);
    assert_eq!(meeting.speak(16_000).phase, Phase::Recording);
    meeting.system.send(1_600);
    meeting.wait_for_system_audio(true);
    expected.extend([vec![false; 14_400], vec![true; 1_600]].concat());
    assert!(meeting.heard() == expected);

    let artifacts = meeting.recording.stop().unwrap();
    assert_eq!(artifacts.elapsed(), Duration::from_millis(1_500));
    assert_eq!(
        artifacts.duration(Channel::SystemAudio),
        artifacts.elapsed()
    );
}

#[test]
fn another_output_does_not_look_like_missing_system_audio() {
    let mut meeting = Meeting::start_with(Timing::default(), |_| {});
    meeting.speak(1_600);
    meeting.system.send(160);
    meeting.wait_for_system_audio(true);
    let opens = meeting.system.edit(|script| {
        script.events.push_back(SourceEvent::DeviceChanged);
        script.opens
    });
    let limit = Instant::now() + Duration::from_secs(20);
    while meeting.system.edit(|script| script.opens) == opens {
        assert!(Instant::now() < limit, "system audio was not opened again");
        assert!(meeting.recording.poll().unwrap().system_audio);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn system_audio_that_cannot_be_saved_leaves_the_microphone_recording() {
    let mut meeting = Meeting::start(|_| {});
    meeting.speak(1_600);
    meeting.system.send(800);
    meeting.wait_for_system_audio(true);
    // Half a stereo frame is not audio.
    let broken = pcm(2, vec![0.5]);
    meeting
        .system
        .edit(|script| script.events.push_back(broken));
    meeting.wait_for_system_audio(false);
    assert!(meeting.recording.take_system_audio_issue().is_some());
    meeting.system.send(800);
    assert_eq!(meeting.speak(1_600).phase, Phase::Recording);
    let artifacts = meeting.recording.stop().unwrap();
    assert_eq!(
        artifacts.duration(Channel::Microphone),
        Duration::from_millis(200)
    );
    assert_eq!(
        artifacts.duration(Channel::SystemAudio),
        Duration::from_millis(100)
    );
}
