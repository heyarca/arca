use arca_audio::SourceEvent::{self, Pcm};
use arca_audio::fake::{FixtureSource, ManualClock};
use arca_audio::{
    AudioSource, CaptureGate, Channel, LabeledUtterance, MicrophoneSource, OwnerSessions,
    PcmPacket, Phase, Recording, RecordingArtifacts, SessionDir, Speaker, label_utterance,
};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::tempdir;

/// Prepares a manifest-bearing session directory under `parent`.
fn prepared(parent: &Path, index: u32) -> SessionDir {
    let sessions = OwnerSessions::open(parent, "tests").unwrap();
    sessions
        .create(&format!("00000000-0000-4000-8000-{index:012}"))
        .unwrap()
}

fn mono(samples: &[f32]) -> SourceEvent {
    packet(16_000, 1, samples)
}

fn packet(sample_rate: u32, channels: u16, samples: &[f32]) -> SourceEvent {
    Pcm(PcmPacket {
        sample_rate,
        channels,
        samples: samples.to_vec(),
    })
}

fn contents(path: &Path) -> Vec<i16> {
    let bytes = fs::read(path).unwrap();
    let offset = bytes.windows(4).position(|part| part == b"data").unwrap() + 16;
    bytes[offset..]
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect()
}

/// Polls until system audio, which opens on its own thread, has joined the part this track is in.
fn poll_until_joined(recording: &mut Recording, track: &Path) -> Phase {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        let phase = recording.poll().unwrap().phase;
        if track.exists() {
            return phase;
        }
        assert!(Instant::now() < limit, "system audio never joined");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn replay_pause_resume_and_device_change_keep_tracks_separate() {
    let parent = tempdir().unwrap();
    let directory = prepared(parent.path(), 1);
    let mic = FixtureSource::new([
        vec![mono(&[0.25, 0.5])],
        vec![mono(&[-0.25])],
        vec![packet(48_000, 1, &[0.25]), packet(48_000, 1, &[0.5, 0.75])],
    ]);
    let system = FixtureSource::new([
        vec![packet(16_000, 2, &[0.75, 0.25, 0.0, -1.0])],
        vec![mono(&[0.125])],
        vec![mono(&[-0.125])],
    ]);
    let track = |part: &str| directory.path().join(part).join("systemAudio.caf");
    let clock = ManualClock::default();
    let mut recording = Recording::new(
        Box::new(mic),
        Some(Box::new(system)),
        Box::new(clock.clone()),
    );
    assert_eq!(recording.snapshot().phase, Phase::Idle);
    assert!(recording.pause().is_err());
    recording.start(&directory).unwrap();
    assert_eq!(
        poll_until_joined(&mut recording, &track("")),
        Phase::Recording
    );
    clock.advance(Duration::from_secs(2));
    recording.pause().unwrap();
    assert_eq!(recording.snapshot().phase, Phase::Paused);
    clock.advance(Duration::from_secs(9));
    assert_eq!(
        recording.poll().unwrap().elapsed,
        Duration::from_micros(125)
    );

    recording.resume().unwrap();
    assert_eq!(
        poll_until_joined(&mut recording, &track("part-1")),
        Phase::Recording
    );
    clock.advance(Duration::from_secs(3));
    recording.device_changed().unwrap();
    assert_eq!(
        poll_until_joined(&mut recording, &track("part-2")),
        Phase::Recording
    );
    clock.advance(Duration::from_secs(4));
    let artifacts = recording.stop().unwrap();
    assert_eq!(recording.snapshot().phase, Phase::Finished);
    assert_eq!(recording.snapshot().elapsed, Duration::from_micros(250));
    assert_eq!(recording.snapshot().elapsed, artifacts.elapsed());
    assert_eq!(
        RecordingArtifacts::open_finished(directory.path()).unwrap(),
        artifacts
    );
    assert_eq!(
        artifacts
            .files
            .iter()
            .map(|f| (f.part, f.channel, contents(&f.path)))
            .collect::<Vec<_>>(),
        [
            (0, Channel::Microphone, vec![8192, 16384]),
            (0, Channel::SystemAudio, vec![16384, -16384]),
            (1, Channel::Microphone, vec![-8192]),
            (1, Channel::SystemAudio, vec![4096]),
            (2, Channel::Microphone, vec![16384]),
            (2, Channel::SystemAudio, vec![-4096]),
        ]
    );
    assert_eq!(
        artifacts.duration(Channel::Microphone),
        Duration::from_micros(250)
    );
    assert_eq!(
        artifacts.duration(Channel::SystemAudio),
        Duration::from_micros(250)
    );
}

fn replay(events: Vec<SourceEvent>) -> Recording {
    Recording::new(
        Box::new(FixtureSource::new([events])),
        None,
        Box::new(ManualClock::default()),
    )
}

#[test]
fn recover_retains_complete_frames_and_never_appends_into_the_crashed_part() {
    let parent = tempdir().unwrap();
    let directory = prepared(parent.path(), 6);
    let mut crashed = replay(vec![mono(&[0.25, 0.5])]);
    crashed.start(&directory).unwrap();
    crashed.poll().unwrap();
    drop(crashed); // no stop or finalization
    let original = directory.path().join("microphone.caf");
    OpenOptions::new()
        .append(true)
        .open(&original)
        .unwrap()
        .write_all(&[0x7f])
        .unwrap();
    fs::create_dir(directory.path().join("part-1")).unwrap();
    fs::write(directory.path().join("part-1/microphone.caf"), b"caff").unwrap(); // crash before any PCM
    assert!(RecordingArtifacts::open_finished(directory.path()).is_err());

    let sessions = OwnerSessions::open(parent.path(), "tests").unwrap();
    let directory = sessions
        .open_prepared("00000000-0000-4000-8000-000000000006")
        .unwrap();
    let mut recovered = replay(vec![mono(&[-0.5])]);
    assert_eq!(recovered.recover(&directory).unwrap().files[0].frames, 2);
    assert_eq!(recovered.snapshot().phase, Phase::Recovering);
    assert_eq!(recovered.snapshot().elapsed, Duration::from_micros(125));
    assert_eq!(fs::metadata(&original).unwrap().len() % 2, 0);
    recovered.resume().unwrap();
    let artifacts = recovered.stop().unwrap();
    assert_eq!(artifacts.files.len(), 2);
    assert_eq!(artifacts.files[1].part, 2);
    assert_eq!(contents(&artifacts.files[0].path), [8192, 16384]);
    assert_eq!(contents(&artifacts.files[1].path), [-16384]);
    assert_eq!(
        replay(vec![])
            .recover(
                &sessions
                    .open_prepared("00000000-0000-4000-8000-000000000006")
                    .unwrap()
            )
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
}

struct MissingMicrophone;

impl AudioSource for MissingMicrophone {
    fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
        Ok(())
    }

    fn start(&mut self) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }
    fn stop(&mut self) {}
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        panic!("Missing microphone was read")
    }
}

impl MicrophoneSource for MissingMicrophone {}

#[test]
fn recover_can_finalize_without_an_available_device() {
    let parent = tempdir().unwrap();
    let directory = prepared(parent.path(), 2);
    let mut crashed = replay(vec![mono(&[0.25])]);
    crashed.start(&directory).unwrap();
    crashed.poll().unwrap();
    drop(crashed);

    let mut recording = Recording::new(
        Box::new(MissingMicrophone),
        None,
        Box::new(ManualClock::default()),
    );
    recording.recover(&directory).unwrap();
    assert!(recording.resume().is_err());
    assert_eq!(recording.snapshot().phase, Phase::Recovering);
    assert_eq!(recording.stop().unwrap().files[0].frames, 1);
}

#[test]
fn write_failure_leaves_an_unfinished_recoverable_recording() {
    let parent = tempdir().unwrap();
    let directory = prepared(parent.path(), 3);
    let mut recording = replay(vec![mono(&[0.25]), packet(16_000, 2, &[0.5])]);
    recording.start(&directory).unwrap();
    assert_eq!(
        recording.poll().unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(recording.snapshot().phase, Phase::Failed);
    assert_eq!(
        replay(vec![]).recover(&directory).unwrap().files[0].frames,
        1
    );
}

#[test]
fn label_uses_one_result_for_an_already_matched_utterance() {
    assert_eq!(Channel::Microphone.speaker(), Speaker::Me);
    assert_eq!(Channel::SystemAudio.speaker(), Speaker::Other);
    assert_eq!(
        label_utterance(Some("near-end reply"), None),
        Some(LabeledUtterance {
            speaker: Speaker::Me,
            utterance: "near-end reply"
        })
    );
    assert_eq!(
        label_utterance(Some("speaker echo"), Some("direct copy")),
        Some(LabeledUtterance {
            speaker: Speaker::Other,
            utterance: "direct copy"
        })
    );
    assert_eq!(
        label_utterance(None, Some("remote reply")),
        Some(LabeledUtterance {
            speaker: Speaker::Other,
            utterance: "remote reply"
        })
    );
    assert_eq!(label_utterance::<&str>(None, None), None);
}
