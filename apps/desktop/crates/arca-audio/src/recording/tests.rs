//! What system audio and a silent microphone may do to a recording: never end it.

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
    captured: Option<Duration>,
}

#[derive(Clone, Default)]
struct Scripted(Arc<(Mutex<Script>, Condvar)>);

impl Scripted {
    fn edit<T>(&self, change: impl FnOnce(&mut Script) -> T) -> T {
        let result = change(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
        result
    }

    fn send_at(&self, ms: u64, samples: Vec<f32>) {
        self.edit(|script| {
            assert!(script.events.is_empty());
            script.captured = Some(Duration::from_millis(ms));
            script.events.push_back(pcm(1, samples));
        });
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
    fn capture_time(&self) -> Option<Duration> {
        self.edit(|script| script.captured)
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

    /// The microphone delivers one and the same sample for this many seconds.
    fn deliver(&mut self, sample: f32, seconds: usize) -> Snapshot {
        for _ in 0..seconds * 10 {
            let packet = pcm(1, vec![sample; 1_600]);
            self.mic.edit(|script| script.events.push_back(packet));
        }
        self.recording.poll().unwrap()
    }

    /// Polls a microphone that has nothing new until this much system audio is saved. The snapshot
    /// is no help here: a busy machine can sleep through the moment before the source stalls.
    fn wait_until_heard(&mut self, frames: usize) {
        self.wait_until("system audio joins", |meeting| {
            meeting.heard().iter().filter(|sound| **sound).count() == frames
        });
    }

    fn wait_until_missing(&mut self) {
        self.wait_until("system audio is missing", |meeting| {
            !meeting.recording.snapshot().system_audio
        });
    }

    fn wait_until(&mut self, what: &str, reached: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            self.recording.poll().unwrap();
            if reached(self) {
                return;
            }
            assert!(Instant::now() < limit, "timed out until {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether each frame of the system track is sound. Empty before there is a track.
    fn heard(&self) -> Vec<bool> {
        let bytes = std::fs::read(self.session.path().join("systemAudio.caf")).unwrap_or_default();
        let samples = bytes.get(68..).unwrap_or_default().as_chunks::<2>().0;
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
fn a_recording_given_up_while_its_microphone_is_stuck_writes_nothing_more() {
    let mut meeting = Meeting::start(|_| {});
    meeting.speak(1_600);
    meeting.recording.pause().unwrap();
    let opening = meeting.recording.opening();
    assert!(!opening.in_progress() && !opening.abandon());

    let (mic, session) = (meeting.mic.clone(), meeting.session.try_clone().unwrap());
    mic.edit(|script| script.blocked = true);
    let stuck = std::thread::spawn(move || {
        let resumed = meeting.recording.resume();
        (resumed, meeting)
    });
    while mic.edit(|script| script.opens) < 2 {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(opening.in_progress() && opening.abandon());
    // Whoever gives up second does not have to wait for it either.
    assert!(!opening.in_progress() && opening.abandon());

    // Its session can be finished without waiting for the stuck call.
    let nothing = Box::new(Scripted::default());
    let mut finisher = Recording::new(nothing, None, Box::new(ManualClock::default()));
    finisher.recover(&session).unwrap();
    let saved = finisher.stop().unwrap();
    assert_eq!(saved.elapsed(), Duration::from_millis(100));

    mic.send(1_600);
    mic.edit(|script| script.blocked = false);
    let (resumed, mut meeting) = stuck.join().unwrap();
    assert!(resumed.is_err());
    assert_eq!(meeting.recording.poll().unwrap().phase, Phase::Failed);
    let kept = RecordingArtifacts::open_finished(session.path()).unwrap();
    assert_eq!(kept, saved);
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
        meeting.wait_until_heard(16);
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
    meeting.wait_until_heard(800);
    let mut expected = [vec![false; 7_200], vec![true; 800]].concat();
    assert!(meeting.heard() == expected);

    // Nothing for a while, and the recording goes on with the microphone.
    meeting.wait_until_missing();
    assert_eq!(meeting.speak(16_000).phase, Phase::Recording);
    meeting.system.send(1_600);
    meeting.wait_until_heard(2_400);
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
fn capture_times_keep_playback_before_its_echo_even_after_output_changes() {
    let mut meeting = Meeting::start(|_| {});
    // The microphone has already delivered 100 ms when the worker hands
    // over a 20 ms tap buffer captured from 60 to 80 ms. The sound reached
    // the microphone 7 ms later, at 67 ms.
    let mut mic = vec![0.; 1600];
    mic[67 * 16] = 0.25;
    meeting.mic.send_at(1000, mic);
    meeting.recording.poll().unwrap();
    meeting.system.send_at(1060, vec![0.5; 320]);
    meeting.wait_until_heard(320);
    let first = meeting.heard().iter().position(|&x| x).unwrap();
    assert_eq!(first, 60 * 16);

    let opens = meeting.system.edit(|script| {
        script.events.push_back(SourceEvent::DeviceChanged);
        script.opens
    });
    meeting.wait_until("output reopens", |m| m.system.edit(|s| s.opens) > opens);
    meeting.mic.send_at(1100, vec![0.25; 1600]);
    meeting.recording.poll().unwrap();
    meeting.system.send_at(1150, vec![0.5; 320]);
    meeting.wait_until_heard(640);
    assert_eq!(meeting.heard().len(), 170 * 16);
    meeting.recording.stop().unwrap();
}

#[test]
fn capture_times_let_the_decoder_remove_playback_without_changing_the_recording() {
    use crate::transcribe::RecordingPcm;
    let mut meeting = Meeting::start(|_| {});
    let mut seed = 17u32;
    let playback: Vec<_> = (0..48_000)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            f32::from((seed >> 16) as i16 / 2) / 32768.
        })
        .collect();
    // First tap frame at 60 ms, first echo at 67 ms. By the time the
    // recorder reads both queues the microphone is 20 ms further along.
    let mut mic = vec![0.; 48_000 + 80 * 16];
    for (x, v) in mic[67 * 16..].iter_mut().zip(&playback) {
        *x = *v / 4.;
    }
    meeting.mic.send_at(1000, mic);
    meeting.recording.poll().unwrap();
    let sounds = playback.iter().filter(|&&x| x != 0.).count();
    meeting.system.send_at(1060, playback);
    meeting.wait_until_heard(sounds);
    let pcm = RecordingPcm::open(&[meeting.session.path().join("microphone.caf")]).unwrap();
    let raw = pcm.read(0, 48_000).unwrap();
    let decoded = pcm.read_for_decoder(0, 48_000).unwrap();
    assert!(decoded.reduced_playback);
    assert!(
        decoded.samples[1600..]
            .iter()
            .all(|s| s.unsigned_abs() <= 4)
    );
    meeting.recording.stop().unwrap();
    assert_eq!(pcm.read(0, 48_000).unwrap(), raw);
}

#[test]
fn another_output_does_not_look_like_missing_system_audio() {
    let mut patient = Timing::quick();
    patient.stall = Duration::from_secs(60);
    let mut meeting = Meeting::start_with(patient, |_| {});
    meeting.speak(1_600);
    meeting.system.send(160);
    meeting.wait_until_heard(160);
    assert!(meeting.recording.snapshot().system_audio);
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
    meeting.wait_until_heard(800);
    // Half a stereo frame is not audio.
    let broken = pcm(2, vec![0.5]);
    meeting
        .system
        .edit(|script| script.events.push_back(broken));
    meeting.wait_until("the write fails", |meeting| {
        let active = meeting.recording.active.as_ref();
        active.is_some_and(|active| active.microphone_only)
    });
    assert!(!meeting.recording.snapshot().system_audio);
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

#[test]
fn ten_seconds_of_exact_zeros_are_reported_and_the_recording_goes_on() {
    let mut meeting = Meeting::start(|_| {});
    assert!(!meeting.deliver(0.0, 9).microphone_silent);
    let silent = meeting.deliver(0.0, 1);
    assert!(silent.microphone_silent);
    assert_eq!(silent.phase, Phase::Recording);
    assert!(meeting.deliver(0.0, 60).microphone_silent);
    // Not opened again, and nothing is thrown away.
    assert_eq!(meeting.mic.edit(|script| script.opens), 1);
    let artifacts = meeting.recording.stop().unwrap();
    assert_eq!(artifacts.elapsed(), Duration::from_secs(70));
}

#[test]
fn zeros_count_from_the_last_sound_and_the_first_other_sample_ends_them() {
    let mut meeting = Meeting::start(|_| {});
    assert!(!meeting.deliver(0.5, 30).microphone_silent);
    assert!(!meeting.deliver(0.0, 9).microphone_silent);
    assert!(meeting.deliver(0.0, 1).microphone_silent);
    let mut samples = vec![0.0; 1_600];
    samples[800] = -1e-6;
    let barely = pcm(1, samples);
    meeting.mic.edit(|script| script.events.push_back(barely));
    assert!(!meeting.recording.poll().unwrap().microphone_silent);
    assert!(!meeting.deliver(0.0, 9).microphone_silent);
    assert!(meeting.deliver(0.0, 1).microphone_silent);
}

#[test]
fn a_quiet_room_is_not_a_silent_microphone_even_when_it_is_saved_as_zeros() {
    let mut meeting = Meeting::start(|_| {});
    assert!(!meeting.deliver(1e-6, 60).microphone_silent);
    let artifacts = meeting.recording.stop().unwrap();
    let saved = std::fs::read(&artifacts.files[0].path).unwrap();
    assert!(saved[68..].iter().all(|byte| *byte == 0));
}

#[test]
fn a_pause_says_nothing_and_starts_the_ten_seconds_again() {
    let mut meeting = Meeting::start(|_| {});
    assert!(!meeting.deliver(0.0, 9).microphone_silent);
    meeting.recording.pause().unwrap();
    meeting.recording.resume().unwrap();
    assert!(!meeting.deliver(0.0, 9).microphone_silent);
    assert!(meeting.deliver(0.0, 1).microphone_silent);
    meeting.recording.pause().unwrap();
    assert!(!meeting.recording.poll().unwrap().microphone_silent);
    meeting.recording.resume().unwrap();
    assert!(!meeting.deliver(0.0, 9).microphone_silent);
}

#[test]
fn another_microphone_gets_ten_seconds_of_its_own() {
    let mut meeting = Meeting::start(|_| {});
    assert!(meeting.deliver(0.0, 10).microphone_silent);
    meeting
        .mic
        .edit(|script| script.events.push_back(SourceEvent::DeviceChanged));
    assert!(!meeting.recording.poll().unwrap().microphone_silent);
    assert_eq!(meeting.mic.edit(|script| script.opens), 2);
    assert!(!meeting.deliver(0.0, 9).microphone_silent);
    assert!(meeting.deliver(0.0, 1).microphone_silent);
}
