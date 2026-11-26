use arca_audio::fake::{FixtureSource, ManualClock};
use arca_audio::{Channel, PcmPacket, Recording, RecordingArtifacts, SAMPLE_RATE, SourceEvent};
use std::fs;
use std::io::{self, Write};
use std::time::Duration;
use tempfile::tempdir;

fn mic_only(events: Vec<SourceEvent>) -> Recording {
    Recording::new(
        Box::new(FixtureSource::new([events])),
        None,
        Box::new(ManualClock::default()),
    )
}

fn samples(n: usize) -> SourceEvent {
    SourceEvent::Pcm(PcmPacket {
        sample_rate: SAMPLE_RATE,
        channels: 1,
        samples: vec![0.25; n],
    })
}

#[test]
fn recover_sums_sequential_part_lengths_not_concurrent_track_totals() {
    let parent = tempdir().unwrap();
    let path = parent.path().join("recording");
    let mic = FixtureSource::new([vec![samples(16_000)], vec![], vec![samples(2_000)]]);
    let system = FixtureSource::new([vec![], vec![samples(24_000)], vec![samples(4_000)]]);
    let mut r = Recording::new(
        Box::new(mic),
        Some(Box::new(system)),
        Box::new(ManualClock::default()),
    );
    r.start(&path).unwrap();
    r.pause().unwrap();
    r.resume().unwrap();
    r.pause().unwrap();
    r.resume().unwrap();
    r.poll().unwrap();
    drop(r);
    let mut recovered = mic_only(vec![]);
    let artifacts = recovered.recover(&path).unwrap();
    assert_eq!(
        artifacts.duration(Channel::Microphone),
        Duration::from_millis(1_125)
    );
    assert_eq!(
        artifacts.duration(Channel::SystemAudio),
        Duration::from_millis(1_750)
    );
    assert_eq!(recovered.snapshot().elapsed, Duration::from_millis(2_750));
}

#[cfg(unix)]
#[test]
fn repair_refuses_a_symlinked_root_part_or_track_and_multiply_linked_track() {
    use std::os::unix::fs::symlink;

    let parent = tempdir().unwrap();
    let outside = parent.path().join("outside");
    let mut foreign = mic_only(vec![samples(2)]);
    foreign.start(&outside).unwrap();
    foreign.poll().unwrap();
    drop(foreign);
    let foreign_track = outside.join("microphone.caf");
    fs::OpenOptions::new()
        .append(true)
        .open(&foreign_track)
        .unwrap()
        .write_all(&[42])
        .unwrap();
    let original = fs::read(&foreign_track).unwrap();

    let path = parent.path().join("recording");
    symlink(&outside, &path).unwrap();
    assert!(mic_only(vec![]).recover(&path).is_err());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    symlink(&outside, path.join("part-1")).unwrap();
    assert!(mic_only(vec![]).recover(&path).is_err());
    fs::remove_file(path.join("part-1")).unwrap();
    let track = path.join("microphone.caf");
    symlink(&foreign_track, &track).unwrap();
    assert!(mic_only(vec![]).recover(&path).is_err());
    fs::remove_file(&track).unwrap();
    fs::hard_link(&foreign_track, &track).unwrap();
    assert!(mic_only(vec![]).recover(&path).is_err());
    assert_eq!(fs::read(&foreign_track).unwrap(), original);
}

#[test]
fn reopening_refuses_a_directory_or_corrupt_completion_marker() {
    let parent = tempdir().unwrap();
    let path = parent.path().join("recording");
    let mut recording = mic_only(vec![samples(1)]);
    recording.start(&path).unwrap();
    recording.stop().unwrap();
    let marker = path.join("finished");
    fs::remove_file(&marker).unwrap();
    fs::create_dir(&marker).unwrap();
    assert_eq!(
        RecordingArtifacts::open_finished(&path).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    fs::remove_dir(&marker).unwrap();
    fs::write(&marker, b"not a completion marker").unwrap();
    assert_eq!(
        RecordingArtifacts::open_finished(&path).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(
        mic_only(vec![]).recover(&path).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}
