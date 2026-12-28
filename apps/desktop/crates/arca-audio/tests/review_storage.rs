use arca_audio::fake::{FixtureSource, ManualClock};
use arca_audio::{
    Channel, OwnerSessions, PcmPacket, Recording, RecordingArtifacts, SAMPLE_RATE, SessionDir,
    SourceEvent,
};
use std::fs;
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
    let path = prepared(parent.path(), 1);
    // Two parts with more of the other side than of the microphone, then the microphone alone.
    let mic = FixtureSource::new([
        vec![samples(800)],
        vec![samples(2_000)],
        vec![samples(16_000)],
    ]);
    let system = FixtureSource::new([vec![samples(24_000)], vec![samples(4_000)], vec![]]);
    let mut r = Recording::new(
        Box::new(mic),
        Some(Box::new(system)),
        Box::new(ManualClock::default()),
    );
    r.start(&path).unwrap();
    for part in ["", "part-1"] {
        // System audio opens on its own thread and joins when it delivers.
        let track = path.path().join(part).join("systemAudio.caf");
        let limit = Instant::now() + Duration::from_secs(20);
        while !track.exists() {
            assert!(Instant::now() < limit, "system audio never joined");
            r.poll().unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        r.pause().unwrap();
        r.resume().unwrap();
    }
    r.poll().unwrap();
    drop(r);
    let mut recovered = mic_only(vec![]);
    let artifacts = recovered.recover(&path).unwrap();
    assert_eq!(
        artifacts.duration(Channel::Microphone),
        Duration::from_millis(1_175)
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
    let outside = prepared(parent.path(), 2);
    let mut foreign = mic_only(vec![samples(2)]);
    foreign.start(&outside).unwrap();
    foreign.poll().unwrap();
    drop(foreign);
    let foreign_track = outside.path().join("microphone.caf");
    fs::OpenOptions::new()
        .append(true)
        .open(&foreign_track)
        .unwrap()
        .write_all(&[42])
        .unwrap();
    let original = fs::read(&foreign_track).unwrap();

    // A substituted session directory is refused when the owner's handle
    // opens it, and substituted entries inside a real session are refused by
    // the repair scan.
    let sessions = OwnerSessions::open(parent.path(), "tests").unwrap();
    symlink(
        outside.path(),
        sessions.path().join("00000000-0000-4000-8000-000000000003"),
    )
    .unwrap();
    assert!(
        sessions
            .open_prepared("00000000-0000-4000-8000-000000000003")
            .is_err()
    );
    let path = prepared(parent.path(), 4);
    symlink(outside.path(), path.path().join("part-1")).unwrap();
    assert!(mic_only(vec![]).recover(&path).is_err());
    fs::remove_file(path.path().join("part-1")).unwrap();
    let track = path.path().join("microphone.caf");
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
    let path = prepared(parent.path(), 5);
    let mut recording = mic_only(vec![samples(1)]);
    recording.start(&path).unwrap();
    recording.stop().unwrap();
    let marker = path.path().join("finished");
    fs::remove_file(&marker).unwrap();
    fs::create_dir(&marker).unwrap();
    assert_eq!(
        RecordingArtifacts::open_finished(path.path())
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
    fs::remove_dir(&marker).unwrap();
    fs::write(&marker, b"not a completion marker").unwrap();
    assert_eq!(
        RecordingArtifacts::open_finished(path.path())
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(
        mic_only(vec![]).recover(&path).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}
