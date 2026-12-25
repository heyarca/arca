use std::io::{self, ErrorKind, Read, Seek};
use std::path::{Path, PathBuf};

use cap_std::fs::{Dir, File};

use super::{echo, error::TranscribeError, loudspeaker};
use crate::{Channel, PartFile, SessionDir, caf, session_fs};

const BYTES_PER_SAMPLE: u64 = 2;

/// One capture channel of a recording, as an ordered list of part
/// files. Provides sample-exact reads across part boundaries for chunking.
#[derive(Clone, Debug)]
pub struct RecordingPcm {
    parts: Vec<PartFrames>,
    total_samples: u64,
}

#[derive(Clone, Debug)]
struct PartFrames {
    start: u64,
    path: PathBuf,
    frames: u64,
}

/// Local decoder input on the original recording clock.
pub struct DecoderAudio {
    pub samples: Vec<i16>,
    pub reduced_playback: bool,
    /// Removed playback RMS per 10 ms of this buffer. Empty without a match.
    pub playback_rms: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Raw,
    Speaker,
    Decoder,
    Upload,
}

impl RecordingPcm {
    pub fn open(paths: &[PathBuf]) -> Result<Self, TranscribeError> {
        let mut parts = Vec::with_capacity(paths.len());
        let mut total = 0u64;
        for path in paths {
            let (_, file) = open_track(path)?;
            let frames = caf::frames(&file, false)?;
            parts.push(PartFrames {
                start: total,
                path: path.clone(),
                frames,
            });
            total = total
                .checked_add(frames)
                .ok_or(TranscribeError::InvalidQueue)?;
        }
        Ok(Self {
            parts,
            total_samples: total,
        })
    }

    /// Snapshot one channel at its offsets on the playback timeline.
    /// Stop at the actual last sample, since the other track may flush first.
    pub fn on_timeline(files: Vec<(u64, PartFile)>) -> Result<Self, TranscribeError> {
        let mut parts = Vec::with_capacity(files.len());
        let mut total_samples = 0;
        for (start, file) in files {
            if start < total_samples {
                return Err(TranscribeError::InvalidQueue);
            }
            total_samples = start
                .checked_add(file.frames)
                .ok_or(TranscribeError::InvalidQueue)?;
            parts.push(PartFrames {
                start,
                path: file.path,
                frames: file.frames,
            });
        }
        Ok(Self {
            parts,
            total_samples,
        })
    }

    pub fn total_samples(&self) -> u64 {
        self.total_samples
    }

    /// Skip only missing-channel padding. A recorded silent frame is still
    /// an actual sample for the purposes of tracking a live backlog.
    pub fn next_recorded(&self, at: u64) -> Option<u64> {
        self.parts
            .iter()
            .find(|p| p.frames > 0 && p.start + p.frames > at)
            .map(|p| at.max(p.start))
    }

    /// Reads `[start, start + samples)` frames across parts.
    pub fn read(&self, start: u64, samples: u64) -> Result<Vec<i16>, TranscribeError> {
        Ok(self.read_parts(start, samples, Purpose::Raw)?.samples)
    }

    /// Local speaker analysis uses echo reduction without silence trimming
    /// or level adjustments. Playback continues to use raw PCM.
    pub fn read_for_recognition(
        &self,
        start: u64,
        samples: u64,
    ) -> Result<Vec<i16>, TranscribeError> {
        Ok(self.read_parts(start, samples, Purpose::Speaker)?.samples)
    }

    /// Local transcription only. Any gain or noise conditioning is scoped
    /// to the paired part and never applied to an unpaired microphone tail.
    pub fn read_for_decoder(
        &self,
        start: u64,
        samples: u64,
    ) -> Result<DecoderAudio, TranscribeError> {
        self.read_parts(start, samples, Purpose::Decoder)
    }

    /// Transcription by a provider. The recording as it is, except where the
    /// microphone clearly heard the other side of the call from the speaker.
    pub fn read_for_upload(
        &self,
        start: u64,
        samples: u64,
    ) -> Result<DecoderAudio, TranscribeError> {
        self.read_parts(start, samples, Purpose::Upload)
    }

    fn read_parts(
        &self,
        start: u64,
        samples: u64,
        purpose: Purpose,
    ) -> Result<DecoderAudio, TranscribeError> {
        let mut playback_rms = Vec::new();
        let end = start
            .checked_add(samples)
            .ok_or_else(|| out_of_range(start, samples))?;
        if end > self.total_samples {
            return Err(out_of_range(start, samples).into());
        }
        let mut out = Vec::with_capacity(samples as usize);
        for part in &self.parts {
            if part.start >= end {
                break;
            }
            let offset = start.saturating_sub(part.start);
            if offset >= part.frames {
                continue;
            }
            let take = (end - part.start).min(part.frames) - offset;
            // A channel can be shorter or absent in a closed part.
            let from = part.start.saturating_sub(start) as usize;
            out.resize(from, 0);
            let (dir, file) = open_track(&part.path)?;
            let (base, frames) = caf::pcm(&file, false)?;
            if take > frames.saturating_sub(offset) {
                return Err(out_of_range(offset, take).into());
            }
            read_samples(file, base, offset, take, &mut out)?;
            if purpose != Purpose::Raw && part.path.ends_with(Channel::Microphone.filename()) {
                // The other channel may still be writing, shorter or missing.
                // An unavailable reference must never prevent local transcription.
                if let Ok((reference, lead)) = playback(&dir, offset, take) {
                    let mic = &mut out[from..];
                    // Parts too short to be sure of an echo go by the waveform alone.
                    let levels = match loudspeaker::remove(mic, &reference, lead) {
                        Some(levels) => levels,
                        None if purpose == Purpose::Upload => Vec::new(),
                        None => echo::suppress(mic, &reference, lead, purpose == Purpose::Decoder),
                    };
                    if !levels.is_empty() {
                        // A part may start within the final 10 ms of its predecessor.
                        let first = from / echo::STEP;
                        playback_rms.resize(first + levels.len(), 0_f32);
                        for (out, level) in playback_rms[first..].iter_mut().zip(levels) {
                            *out = out.max(level);
                        }
                    }
                }
            }
        }
        out.resize(samples as usize, 0);
        Ok(DecoderAudio {
            samples: out,
            reduced_playback: !playback_rms.is_empty(),
            playback_rms,
        })
    }
}

// Use the corresponding part, never a concatenation that can drift across
// pauses, device switches or stretches recorded from a single channel.
fn playback(dir: &Dir, start: u64, samples: u64) -> io::Result<(Vec<i16>, usize)> {
    let file = session_fs::open_file(dir, Channel::SystemAudio.filename(), false)?
        .ok_or(ErrorKind::NotFound)?;
    let (base, frames) = caf::pcm(&file, false)?;
    let lead = start.min(echo::DELAY as u64);
    let from = start - lead;
    let count = (samples + lead).min(frames.saturating_sub(from));
    let mut out = Vec::with_capacity(count as usize);
    read_samples(file, base, from, count, &mut out)?;
    Ok((out, lead as usize))
}

fn out_of_range(start: u64, samples: u64) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("Sample range {start}+{samples} is outside the recording"),
    )
}

// Recheck every open, including a later read of a live snapshot. Open both
// channels relative to the same directory, even if it is renamed mid-read.
fn open_track(path: &Path) -> io::Result<(Dir, File)> {
    let parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(ErrorKind::InvalidInput)?;
    let open_session = |path: &Path| {
        if path.as_os_str().is_empty() || path == Path::new(".") {
            session_fs::open_trusted(Path::new("."))
        } else {
            Ok(SessionDir::open(path, false)?.root)
        }
    };
    // A resumed part lives below the session. Anchor both levels so
    // replacing either one with a symlink cannot redirect a later read.
    let dir = if let Some(part) = parent.file_name().and_then(|p| p.to_str())
        && crate::parts::is_part_dir(part)
    {
        let root = open_session(parent.parent().ok_or(ErrorKind::InvalidInput)?)?;
        session_fs::open_dir(&root, Path::new(part))?
    } else {
        open_session(parent)?
    };
    let file = session_fs::open_file(&dir, name, false)?.ok_or(ErrorKind::NotFound)?;
    Ok((dir, file))
}

fn read_samples(
    mut file: File,
    base: u64,
    start: u64,
    samples: u64,
    out: &mut Vec<i16>,
) -> std::io::Result<()> {
    file.seek(std::io::SeekFrom::Start(base + start * BYTES_PER_SAMPLE))?;
    let mut bytes = vec![0u8; (samples * BYTES_PER_SAMPLE) as usize];
    file.read_exact(&mut bytes)?;
    let (pairs, _tail) = bytes.as_chunks::<2>();
    out.extend(pairs.iter().map(|pair| i16::from_le_bytes(*pair)));
    Ok(())
}
