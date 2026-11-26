use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use cap_std::ambient_authority;
use cap_std::fs::File;

use crate::caf;

use super::error::TranscribeError;

/// The recording writer's CAF layout: 68-byte header (caff magic, desc
/// chunk, data chunk with edit count), then raw little-endian PCM16 frames.
const CAF_DATA_OFFSET: u64 = 68;
const BYTES_PER_SAMPLE: u64 = 2;

/// One capture channel of a finished recording, as an ordered list of part
/// files. Provides sample-exact reads across part boundaries for chunking.
#[derive(Clone, Debug)]
pub struct RecordingPcm {
    parts: Vec<PartFrames>,
    total_samples: u64,
}

#[derive(Clone, Debug)]
struct PartFrames {
    path: PathBuf,
    frames: u64,
}

impl RecordingPcm {
    pub fn open(paths: &[PathBuf]) -> Result<Self, TranscribeError> {
        let mut parts = Vec::with_capacity(paths.len());
        for path in paths {
            let file = File::open_ambient(path, ambient_authority())?;
            let frames = caf::frames(&file, false)?;
            parts.push(PartFrames {
                path: path.clone(),
                frames,
            });
        }
        let total = parts
            .iter()
            .try_fold(0u64, |sum, part| sum.checked_add(part.frames))
            .ok_or(TranscribeError::InvalidQueue)?;
        Ok(Self {
            parts,
            total_samples: total,
        })
    }

    pub fn total_samples(&self) -> u64 {
        self.total_samples
    }

    /// Reads `[start, start + samples)` frames across parts.
    pub fn read(&self, start: u64, samples: u64) -> Result<Vec<i16>, TranscribeError> {
        let end = start
            .checked_add(samples)
            .ok_or_else(|| out_of_range(start, samples))?;
        if end > self.total_samples {
            return Err(out_of_range(start, samples).into());
        }
        let mut out = Vec::with_capacity(samples as usize);
        let mut offset = start;
        let mut remaining = samples;
        for part in &self.parts {
            if offset >= part.frames {
                offset -= part.frames;
                continue;
            }
            let take = remaining.min(part.frames - offset);
            read_part(&part.path, offset, take, &mut out)?;
            offset = 0;
            remaining -= take;
            if remaining == 0 {
                break;
            }
        }
        Ok(out)
    }
}

fn out_of_range(start: u64, samples: u64) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("Sample range {start}+{samples} is outside the recording"),
    )
}

fn read_part(path: &Path, start: u64, samples: u64, out: &mut Vec<i16>) -> std::io::Result<()> {
    let mut file = File::open_ambient(path, ambient_authority())?;
    file.seek(std::io::SeekFrom::Start(
        CAF_DATA_OFFSET + start * BYTES_PER_SAMPLE,
    ))?;
    let mut bytes = vec![0u8; (samples * BYTES_PER_SAMPLE) as usize];
    file.read_exact(&mut bytes)?;
    let (pairs, _tail) = bytes.as_chunks::<2>();
    out.extend(pairs.iter().map(|pair| i16::from_le_bytes(*pair)));
    Ok(())
}
