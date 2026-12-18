use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{MIN_SPLIT_SAMPLES, SAMPLES_PER_CHUNK, error::TranscribeError, store};

const FORMAT: u32 = 1;

/// Upload plan for one recording, persisted next to the session so a
/// restart resumes without re-uploading finished chunks. Fixed
/// silence-agnostic boundaries: chunk `n` covers
/// `[n * SAMPLES_PER_CHUNK, ...)`.
#[derive(Clone, Debug)]
pub struct PendingQueue {
    total_samples: u64,
    next_sequence: u64,
    chunks: Vec<ChunkEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChunkEntry {
    sequence: u64,
    start_sample: u64,
    samples: u64,
    done: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueueFile {
    format: u32,
    total_samples: u64,
    next_sequence: u64,
    chunks: Vec<ChunkEntry>,
}

impl PendingQueue {
    /// The deterministic plan for `total_samples`: fixed
    /// [`SAMPLES_PER_CHUNK`] cuts with a shorter final chunk.
    pub fn plan(total_samples: u64) -> Self {
        let mut chunks = Vec::new();
        let mut start = 0;
        while start < total_samples {
            let samples = SAMPLES_PER_CHUNK.min(total_samples - start);
            chunks.push(ChunkEntry {
                sequence: chunks.len() as u64,
                start_sample: start,
                samples,
                done: false,
            });
            start += samples;
        }
        Self {
            total_samples,
            next_sequence: chunks.len() as u64,
            chunks,
        }
    }

    /// Reads the queue from disk; `None` when no transcription was planned
    /// yet. An unreadable file is an error, not a fresh plan: replanning
    /// could re-upload chunks the server already billed.
    pub fn load(path: &Path) -> Result<Option<Self>, TranscribeError> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let file: QueueFile =
            serde_json::from_slice(&bytes).map_err(|_| TranscribeError::InvalidQueue)?;
        if file.format != FORMAT {
            return Err(TranscribeError::InvalidQueue);
        }
        Ok(Some(Self {
            total_samples: file.total_samples,
            next_sequence: file.next_sequence,
            chunks: file.chunks,
        }))
    }

    /// The queue for this recording: the saved one when it matches, else a
    /// fresh plan persisted before the first upload.
    pub fn resume(total_samples: u64, path: &Path) -> Result<Self, TranscribeError> {
        match Self::load(path)? {
            Some(queue) if queue.total_samples == total_samples => Ok(queue),
            Some(_) => Err(TranscribeError::InvalidQueue),
            None => {
                let queue = Self::plan(total_samples);
                queue.save(path)?;
                Ok(queue)
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), TranscribeError> {
        let file = QueueFile {
            format: FORMAT,
            total_samples: self.total_samples,
            next_sequence: self.next_sequence,
            chunks: self.chunks.clone(),
        };
        store::atomic_write(path, &serde_json::to_vec(&file)?)?;
        Ok(())
    }

    pub fn total_samples(&self) -> u64 {
        self.total_samples
    }

    pub fn total_chunks(&self) -> usize {
        self.chunks.len()
    }

    pub fn pending_chunks(&self) -> usize {
        self.chunks.iter().filter(|chunk| !chunk.done).count()
    }

    pub(crate) fn next_pending(&self) -> Option<(u64, u64, u64)> {
        self.chunks
            .iter()
            .filter(|chunk| !chunk.done)
            .map(|chunk| (chunk.sequence, chunk.start_sample, chunk.samples))
            .next()
    }

    /// Marks the chunk complete and persists before the caller uploads
    /// anything else, so a finished chunk is never re-sent.
    pub(crate) fn mark_done(&mut self, sequence: u64, path: &Path) -> Result<(), TranscribeError> {
        let entry = self
            .chunks
            .iter_mut()
            .find(|chunk| chunk.sequence == sequence)
            .ok_or(TranscribeError::InvalidQueue)?;
        entry.done = true;
        self.save(path)
    }

    /// A 413 splits the chunk into halves at least one second long and
    /// persists the plan; `Ok(false)` means the chunk is below the split
    /// floor and the upload must fail with `TooLarge`.
    pub(crate) fn split(&mut self, sequence: u64, path: &Path) -> Result<bool, TranscribeError> {
        let index = self
            .chunks
            .iter()
            .position(|chunk| chunk.sequence == sequence && !chunk.done)
            .ok_or(TranscribeError::InvalidQueue)?;
        let entry = &self.chunks[index];
        if entry.samples < MIN_SPLIT_SAMPLES {
            return Ok(false);
        }
        let first = entry.samples / 2;
        let replacement = [
            ChunkEntry {
                sequence: self.next_sequence,
                start_sample: entry.start_sample,
                samples: first,
                done: false,
            },
            ChunkEntry {
                sequence: self.next_sequence + 1,
                start_sample: entry.start_sample + first,
                samples: entry.samples - first,
                done: false,
            },
        ];
        let next_sequence = self.next_sequence + replacement.len() as u64;
        self.chunks.splice(index..index + 1, replacement);
        self.next_sequence = next_sequence;
        self.save(path)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_cuts_fixed_chunks_with_a_shorter_tail() {
        let rate = u64::from(crate::pcm::SAMPLE_RATE);
        let queue = PendingQueue::plan(rate * 121);
        assert_eq!(queue.total_chunks(), 2);
        assert_eq!(queue.pending_chunks(), 2);
        assert_eq!(queue.next_pending(), Some((0, 0, rate * 120)));
        assert_eq!(PendingQueue::plan(0).total_chunks(), 0);
    }
}
