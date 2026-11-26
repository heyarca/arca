use crate::{
    caf,
    pcm::{Normalizer, SAMPLE_RATE},
    source::PcmPacket,
};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const FINISHED: &str = "finished";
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
        if !directory.join(FINISHED).try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Recording is not finalized",
            ));
        }
        PartStore(directory.into()).artifacts(false)
    }

    pub fn duration(&self, channel: Channel) -> Duration {
        let frames: u64 = self
            .files
            .iter()
            .filter(|file| file.channel == channel)
            .map(|file| file.frames)
            .sum();
        Duration::from_secs_f64(frames as f64 / f64::from(SAMPLE_RATE))
    }
}

pub(crate) struct PartStore(PathBuf);

impl PartStore {
    pub(crate) fn create(directory: &Path) -> io::Result<Self> {
        fs::create_dir(directory)?;
        Ok(Self(directory.into()))
    }

    pub(crate) fn recover(directory: &Path) -> io::Result<(Self, RecordingArtifacts)> {
        if directory.join(FINISHED).try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Recording is already finalized",
            ));
        }
        let store = Self(directory.into());
        let artifacts = store.artifacts(true)?;
        Ok((store, artifacts))
    }

    fn directories(&self) -> io::Result<Vec<(usize, PathBuf)>> {
        let mut parts = vec![(0, self.0.clone())];
        for entry in fs::read_dir(&self.0)? {
            let entry = entry?;
            if let Some(index) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.strip_prefix(PART_PREFIX))
                .and_then(|s| s.parse::<usize>().ok())
                && index > 0
                && entry.file_name() == format!("{PART_PREFIX}{index}").as_str()
                && entry.file_type()?.is_dir()
            {
                parts.push((index, entry.path()));
            }
        }
        parts.sort_unstable_by_key(|(index, _)| *index);
        Ok(parts)
    }

    pub(crate) fn new_part(&self, with_system_audio: bool) -> io::Result<Part> {
        let parts = self.directories()?;
        let root_unused = parts.len() == 1
            && !self.0.join(Channel::Microphone.filename()).try_exists()?
            && !self.0.join(Channel::SystemAudio.filename()).try_exists()?;
        let directory = if root_unused {
            self.0.clone()
        } else {
            let index = parts
                .last()
                .unwrap()
                .0
                .checked_add(1)
                .ok_or_else(|| io::Error::other("Too many recording parts"))?;
            let next = self.0.join(format!("{PART_PREFIX}{index}"));
            fs::create_dir(&next)?;
            next
        };
        Ok(Part {
            microphone: Track::create(&directory, Channel::Microphone)?,
            system_audio: with_system_audio
                .then(|| Track::create(&directory, Channel::SystemAudio))
                .transpose()?,
        })
    }

    fn artifacts(&self, repair: bool) -> io::Result<RecordingArtifacts> {
        let mut files = Vec::new();
        for (part, directory) in self.directories()? {
            for channel in [Channel::Microphone, Channel::SystemAudio] {
                let path = directory.join(channel.filename());
                if !path.try_exists()? {
                    continue;
                }
                let frames = caf::frames(&path, repair)?;
                if frames > 0 {
                    files.push(PartFile {
                        part,
                        channel,
                        path,
                        frames,
                    });
                }
            }
        }
        Ok(RecordingArtifacts { files })
    }

    pub(crate) fn finish(&self) -> io::Result<RecordingArtifacts> {
        let artifacts = self.artifacts(false)?;
        // Parts are already closed and synced. Publishing the marker needs no audio copy.
        File::create_new(self.0.join(FINISHED))?;
        Ok(artifacts)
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
        caf::write(&mut track.file, &track.normalizer.convert(packet)?)
    }

    pub(crate) fn close(self) -> io::Result<()> {
        self.microphone.file.sync_all()?;
        if let Some(system_audio) = self.system_audio {
            system_audio.file.sync_all()?;
        }
        Ok(())
    }
}

struct Track {
    file: File,
    normalizer: Normalizer,
}

impl Track {
    fn create(directory: &Path, channel: Channel) -> io::Result<Self> {
        Ok(Self {
            file: caf::create(&directory.join(channel.filename()))?,
            normalizer: Normalizer::default(),
        })
    }
}
