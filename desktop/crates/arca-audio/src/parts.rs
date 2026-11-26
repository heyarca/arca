use crate::{
    caf,
    pcm::{Normalizer, SAMPLE_RATE},
    session_fs::{self, SessionDir},
    source::PcmPacket,
};
use cap_std::fs::{Dir, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FINISHED: &str = "finished";
const PENDING: &str = ".finished.pending";
const COMPLETION: &[u8] = b"arca-audio-v1\n";
const PART_PREFIX: &str = "part-";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    Microphone,
    SystemAudio,
}

impl Channel {
    fn filename(self) -> &'static str {
        match self {
            Self::Microphone => "microphone.caf",
            Self::SystemAudio => "systemAudio.caf",
        }
    }

    pub fn speaker(self) -> Speaker {
        match self {
            Self::Microphone => Speaker::Me,
            Self::SystemAudio => Speaker::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Speaker {
    Me,
    Other,
}

#[derive(Debug, PartialEq, Eq)]
pub struct LabeledUtterance<T> {
    pub speaker: Speaker,
    pub utterance: T,
}

/// Labels one identified utterance. If both tracks contain that utterance, the
/// direct system track wins over the microphone copy. Matching transcribed
/// utterances across tracks is the caller's job, not a PCM capture operation.
pub fn label_utterance<T>(
    microphone: Option<T>,
    system_audio: Option<T>,
) -> Option<LabeledUtterance<T>> {
    system_audio
        .map(|utterance| LabeledUtterance {
            speaker: Speaker::Other,
            utterance,
        })
        .or_else(|| {
            microphone.map(|utterance| LabeledUtterance {
                speaker: Speaker::Me,
                utterance,
            })
        })
}

#[derive(Debug, Eq, PartialEq)]
pub struct PartFile {
    pub part: usize,
    pub channel: Channel,
    pub path: PathBuf,
    pub frames: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub struct RecordingArtifacts {
    /// In part order. Each channel is independent; neither track is mixed into the other.
    pub files: Vec<PartFile>,
}

impl RecordingArtifacts {
    pub fn open_finished(directory: &Path) -> io::Result<Self> {
        let store = PartStore(SessionDir::open(directory, false)?);
        if !store.is_finished()? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Recording is not finalized",
            ));
        }
        let artifacts = store.scan(false, |_, _| Ok(()))?;
        artifacts.require_audio()?;
        Ok(artifacts)
    }

    pub fn duration(&self, channel: Channel) -> Duration {
        duration(
            self.files
                .iter()
                .filter(|f| f.channel == channel)
                .map(|f| f.frames)
                .sum(),
        )
    }

    /// Parts are sequential, while the two tracks within each part are concurrent.
    pub fn elapsed(&self) -> Duration {
        duration(self.elapsed_frames())
    }

    pub(crate) fn elapsed_frames(&self) -> u64 {
        self.files
            .chunk_by(|a, b| a.part == b.part)
            .filter_map(|files| files.iter().map(|f| f.frames).max())
            .sum()
    }

    fn require_audio(&self) -> io::Result<()> {
        if self.files.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "No audio was captured",
            ));
        }
        Ok(())
    }
}

pub(crate) fn duration(frames: u64) -> Duration {
    let rate = u64::from(SAMPLE_RATE);
    Duration::from_secs(frames / rate) + Duration::from_nanos(frames % rate * 1_000_000_000 / rate)
}

pub(crate) struct PartStore(SessionDir);

impl PartStore {
    pub(crate) fn create(directory: &Path) -> io::Result<Self> {
        SessionDir::open(directory, true).map(Self)
    }

    pub(crate) fn recover(directory: &Path) -> io::Result<(Self, RecordingArtifacts)> {
        let store = Self(SessionDir::open(directory, false)?);
        if store.is_finished()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Recording is already finalized",
            ));
        }
        let artifacts = store.scan(true, |_, _| Ok(()))?;
        Ok((store, artifacts))
    }

    fn is_finished(&self) -> io::Result<bool> {
        let Some(file) = session_fs::open_file(&self.0.root, FINISHED, false)? else {
            return Ok(false);
        };
        let mut bytes = Vec::with_capacity(COMPLETION.len() + 1);
        file.take((COMPLETION.len() + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes != COMPLETION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid recording completion marker",
            ));
        }
        Ok(true)
    }

    fn parts(&self) -> io::Result<Vec<(usize, PathBuf)>> {
        let mut parts = vec![(0, PathBuf::new())];
        for entry in self.0.root.entries()? {
            let name = entry?.file_name();
            if let Some(index) = name
                .to_str()
                .and_then(|s| s.strip_prefix(PART_PREFIX))
                .and_then(|s| s.parse::<usize>().ok())
                && index > 0
                && name == format!("{PART_PREFIX}{index}").as_str()
            {
                parts.push((index, name.into()));
            }
        }
        parts.sort_unstable_by_key(|(index, _)| *index);
        Ok(parts)
    }

    pub(crate) fn new_part(&self, with_system_audio: bool) -> io::Result<Part> {
        let root = &self.0.root;
        let parts = self.parts()?;
        let root_unused = parts.len() == 1
            && session_fs::open_file(root, Channel::Microphone.filename(), false)?.is_none()
            && session_fs::open_file(root, Channel::SystemAudio.filename(), false)?.is_none();
        let dir;
        let directory = if root_unused {
            root
        } else {
            let index = parts
                .last()
                .unwrap()
                .0
                .checked_add(1)
                .ok_or_else(|| io::Error::other("Too many recording parts"))?;
            let next = PathBuf::from(format!("{PART_PREFIX}{index}"));
            session_fs::create_dir(root, &next)?;
            dir = session_fs::open_dir(root, &next)?;
            &dir
        };
        Ok(Part {
            microphone: Track::create(directory, Channel::Microphone)?,
            system_audio: with_system_audio
                .then(|| Track::create(directory, Channel::SystemAudio))
                .transpose()?,
        })
    }

    fn scan(
        &self,
        repair: bool,
        mut sync: impl FnMut(SyncPoint, SyncHandle<'_>) -> io::Result<()>,
    ) -> io::Result<RecordingArtifacts> {
        let root = &self.0.root;
        let mut files = Vec::new();
        for (part, name) in self.parts()? {
            let handle;
            let directory = if part == 0 {
                root
            } else {
                handle = session_fs::open_dir(root, &name)?;
                &handle
            };
            for channel in [Channel::Microphone, Channel::SystemAudio] {
                let Some(file) = session_fs::open_file(directory, channel.filename(), repair)?
                else {
                    continue;
                };
                let frames = caf::frames(&file, repair)?;
                if frames > 0 {
                    sync(SyncPoint::Audio, SyncHandle::File(&file))?;
                    files.push(PartFile {
                        part,
                        channel,
                        frames,
                        path: self.0.path.join(&name).join(channel.filename()),
                    });
                }
            }
            if part != 0 {
                sync(SyncPoint::Part, SyncHandle::Dir(directory))?;
            }
        }
        Ok(RecordingArtifacts { files })
    }

    pub(crate) fn finish(&self) -> io::Result<RecordingArtifacts> {
        self.finish_with(|_, handle| handle.sync())
    }

    fn finish_with(
        &self,
        mut sync: impl FnMut(SyncPoint, SyncHandle<'_>) -> io::Result<()>,
    ) -> io::Result<RecordingArtifacts> {
        let root = &self.0.root;
        let artifacts = self.scan(false, &mut sync)?;
        artifacts.require_audio()?;
        sync(SyncPoint::Session, SyncHandle::Dir(root))?;
        sync(SyncPoint::Parent, SyncHandle::Dir(&self.0.parent))?;
        if session_fs::open_file(root, PENDING, false)?.is_some() {
            root.remove_file(PENDING)?;
        }
        let mut marker = session_fs::create_file(root, PENDING)?;
        marker.write_all(COMPLETION)?;
        sync(SyncPoint::Marker, SyncHandle::File(&marker))?;
        drop(marker);
        root.rename(PENDING, root, FINISHED)?;
        if let Err(error) = sync(SyncPoint::Published, SyncHandle::Dir(root)) {
            // Do not acknowledge completion if the rename cannot be made durable.
            let _ = root.remove_file(FINISHED);
            let _ = session_fs::sync_dir(root);
            return Err(error);
        }
        Ok(artifacts)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncPoint {
    Audio,
    Part,
    Session,
    Parent,
    Marker,
    Published,
}

enum SyncHandle<'a> {
    File(&'a File),
    Dir(&'a Dir),
}

impl SyncHandle<'_> {
    fn sync(self) -> io::Result<()> {
        match self {
            Self::File(file) => file.sync_all(),
            Self::Dir(dir) => session_fs::sync_dir(dir),
        }
    }
}

pub(crate) struct Part {
    microphone: Track,
    system_audio: Option<Track>,
}

impl Part {
    pub(crate) fn write(&mut self, channel: Channel, packet: PcmPacket) -> io::Result<()> {
        let track = match channel {
            Channel::Microphone => &mut self.microphone,
            Channel::SystemAudio => self
                .system_audio
                .as_mut()
                .expect("No system source for this part"),
        };
        let samples = track.normalizer.convert(packet)?;
        caf::write(&mut track.file, &samples)?;
        track.frames += samples.len() as u64;
        Ok(())
    }

    pub(crate) fn frames(&self) -> u64 {
        self.microphone
            .frames
            .max(self.system_audio.as_ref().map_or(0, |track| track.frames))
    }

    pub(crate) fn close(self) -> io::Result<()> {
        let mic = self.microphone.file.sync_all();
        let system = self
            .system_audio
            .map_or(Ok(()), |track| track.file.sync_all());
        mic.and(system)
    }
}

struct Track {
    file: File,
    normalizer: Normalizer,
    frames: u64,
}

impl Track {
    fn create(directory: &Dir, channel: Channel) -> io::Result<Self> {
        Ok(Self {
            file: caf::initialize(session_fs::create_file(directory, channel.filename())?)?,
            normalizer: Normalizer::default(),
            frames: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn completion_requires_every_sync_before_and_after_marker_rename() {
        use SyncPoint::*;
        let order = [Audio, Audio, Part, Session, Parent, Marker, Published];
        let parent = tempdir().unwrap();
        for fail_at in 0..=order.len() {
            let path = parent.path().join(fail_at.to_string());
            let store = PartStore::create(&path).unwrap();
            for _ in 0..2 {
                let mut part = store.new_part(false).unwrap();
                part.write(
                    Channel::Microphone,
                    PcmPacket {
                        sample_rate: SAMPLE_RATE,
                        channels: 1,
                        samples: vec![0.25],
                    },
                )
                .unwrap();
                // Exercise completion after a crash without going through Part::close.
                drop(part);
            }
            let mut points = Vec::new();
            let result = store.finish_with(|point, handle| {
                assert_eq!(store.is_finished().unwrap(), point == Published);
                points.push(point);
                if points.len() - 1 == fail_at {
                    return Err(io::Error::other("Injected sync failure"));
                }
                handle.sync()
            });
            if fail_at == order.len() {
                assert_eq!(points, order);
                assert_eq!(
                    RecordingArtifacts::open_finished(&path).unwrap(),
                    result.unwrap()
                );
            } else {
                assert_eq!(points, order[..=fail_at]);
                assert!(result.is_err());
                assert!(!store.is_finished().unwrap());
                let (recovered, _) = PartStore::recover(&path).unwrap();
                assert_eq!(recovered.finish().unwrap().files.len(), 2);
            }
        }
    }
}
