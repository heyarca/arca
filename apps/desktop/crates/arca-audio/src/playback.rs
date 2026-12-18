//! A seekable PCM WAV view over finalized, device-local audio.

use crate::{
    SAMPLE_RATE, caf,
    parts::{Channel, PartStore},
    session_fs::{self, SessionDir},
};
use cap_std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

const HEADER_BYTES: u64 = 44;
const MAX_PARTS: usize = 1024;
pub const CHUNK_BYTES: usize = 64 * 1024;
const PEAK_BINS: u64 = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pcm {
    offset: u64,
    frames: u64,
    modified: cap_std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl Pcm {
    fn new(file: &File, offset: u64, frames: u64) -> io::Result<Self> {
        let metadata = file.metadata()?;
        #[cfg(unix)]
        use cap_std::fs::MetadataExt as _;
        Ok(Self {
            offset,
            frames,
            modified: metadata.modified()?,
            #[cfg(unix)]
            identity: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
        })
    }

    fn read(&self, file: &mut File, frame: u64, output: &mut [u8]) -> io::Result<usize> {
        let count = (self.frames.saturating_sub(frame) * 2).min(output.len() as u64) as usize;
        if count != 0 {
            file.seek(SeekFrom::Start(self.offset + frame * 2))?;
            file.read_exact(&mut output[..count])?;
        }
        Ok(count)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    number: usize,
    timeline: Range<u64>,
    tracks: [Option<Pcm>; 2],
}

/// The verified track layout and file versions, suitable as a peak-cache key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    parts: Vec<Part>,
    imported: bool,
}

impl Layout {
    pub fn frames(&self) -> u64 {
        self.parts.last().map_or(0, |part| part.timeline.end)
    }

    /// Half-open frame intervals for mic, system, and imported mixed audio.
    pub fn channel_ranges(&self) -> [Vec<Range<u64>>; 3] {
        let mut channels: [Vec<Range<u64>>; 3] = Default::default();
        for part in &self.parts {
            for (i, track) in part.tracks.iter().enumerate() {
                let Some(track) = track else { continue };
                let ranges = &mut channels[if self.imported { 2 } else { i }];
                let start = part.timeline.start;
                let end = start + track.frames;
                match ranges.last_mut() {
                    Some(last) if last.end == start => last.end = end,
                    _ => ranges.push(start..end),
                }
            }
        }
        channels
    }
}

const CHANNELS: [Channel; 2] = [Channel::Microphone, Channel::SystemAudio];
type Tracks = [Option<File>; 2];

/// Retains only the current part's read-only handles, regardless of the number
/// of pauses or track restarts. Audio is mixed on demand, never written out.
pub struct Playback {
    layout: Layout,
    capture: Option<SessionDir>,
    active_part: usize,
    active_tracks: Tracks,
}

impl Playback {
    pub fn open_capture(session: SessionDir) -> io::Result<Option<Self>> {
        let store = PartStore(session);
        if !store.is_finished()? {
            return Ok(None);
        }
        let sources = store.parts()?;
        if sources.len() > MAX_PARTS {
            return Err(invalid("Too many recording parts"));
        }
        let mut parts = Vec::new();
        let mut start = 0u64;
        for (number, _) in sources {
            let [mic, system] = open_tracks(&store.0, number)?;
            let tracks = [capture_pcm(mic.as_ref())?, capture_pcm(system.as_ref())?];
            let count = tracks
                .iter()
                .flatten()
                .map(|track| track.frames)
                .max()
                .unwrap_or(0);
            if count != 0 {
                let end = start + count;
                parts.push(Part {
                    number,
                    timeline: start..end,
                    tracks,
                });
                start = end;
            }
        }
        if start == 0 {
            return Ok(None);
        }
        check_wav_size(start)?;
        Ok(Some(Self {
            layout: Layout {
                parts,
                imported: false,
            },
            capture: Some(store.0),
            active_part: usize::MAX,
            active_tracks: [None, None],
        }))
    }

    /// Opens a trusted, already validated read-only file handle. Normalizes the
    /// header for playback but preserves the exact PCM bytes.
    pub fn open_import(file: std::fs::File) -> io::Result<Option<Self>> {
        let mut file = File::from_std(file);
        let len = file.metadata()?.len();
        let data = wav_pcm_range(&mut file, len)?;
        let frames = (data.end - data.start) / 2;
        if frames == 0 {
            return Ok(None);
        }
        check_wav_size(frames)?;
        let pcm = Pcm::new(&file, data.start, frames)?;
        Ok(Some(Self {
            layout: Layout {
                parts: vec![Part {
                    number: 0,
                    timeline: 0..frames,
                    tracks: [Some(pcm), None],
                }],
                imported: true,
            },
            capture: None,
            active_part: 0,
            active_tracks: [Some(file), None],
        }))
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn wav_len(&self) -> u64 {
        HEADER_BYTES + self.layout.frames() * 2
    }

    /// Produces at most one bounded chunk, including unaligned byte ranges.
    pub fn read_wav(&mut self, position: u64, requested: u64) -> io::Result<Vec<u8>> {
        let count = self
            .wav_len()
            .saturating_sub(position)
            .min(requested)
            .min(CHUNK_BYTES as u64) as usize;
        let mut output = Vec::with_capacity(count);
        let mut position = position;
        if count != 0 && position < HEADER_BYTES {
            let header = wav_header(self.layout.frames());
            let from = position as usize;
            let to = (from + count).min(header.len());
            output.extend_from_slice(&header[from..to]);
            position += (to - from) as u64;
        }
        let left = count - output.len();
        if left == 0 {
            return Ok(output);
        }
        let at = position - HEADER_BYTES;
        let skip = (at % 2) as usize;
        let mut pcm = vec![0; (left + skip).next_multiple_of(2)];
        self.read_frames(at / 2, &mut pcm)?;
        output.extend_from_slice(&pcm[skip..skip + left]);
        Ok(output)
    }

    /// Maximum absolute sample per uniform bin of the exact mixed playback.
    /// `cancelled` is checked between bounded reads.
    pub fn peaks(&mut self, cancelled: impl Fn() -> bool) -> io::Result<Vec<f32>> {
        let frames = self.layout.frames();
        let bins = frames.min(PEAK_BINS);
        let mut peaks = Vec::with_capacity(bins as usize);
        let mut buffer = vec![0; CHUNK_BYTES];
        let mut at = 0;
        for bin in 1..=bins {
            let end = (bin * frames).div_ceil(bins);
            let mut peak = 0u16;
            while at < end {
                if cancelled() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let count = ((end - at) * 2).min(CHUNK_BYTES as u64) as usize;
                self.read_frames(at, &mut buffer[..count])?;
                for bytes in buffer[..count].as_chunks::<2>().0 {
                    peak = peak.max(i16::from_le_bytes(*bytes).unsigned_abs());
                }
                at += count as u64 / 2;
            }
            peaks.push(f32::from(peak) / 32768.0);
        }
        Ok(peaks)
    }

    fn read_frames(&mut self, mut at: u64, mut output: &mut [u8]) -> io::Result<()> {
        let mut other = Vec::new();
        while !output.is_empty() {
            let index = self
                .layout
                .parts
                .partition_point(|part| part.timeline.end <= at);
            let part = &self.layout.parts[index];
            if self.active_part != index {
                let capture = self.capture.as_ref().expect("capture part");
                let tracks = open_tracks(capture, part.number)?;
                for (file, expected) in tracks.iter().zip(&part.tracks) {
                    if &capture_pcm(file.as_ref())? != expected {
                        return Err(invalid("Recording track changed during playback"));
                    }
                }
                self.active_tracks = tracks;
                self.active_part = index;
            }
            let count = ((part.timeline.end - at) * 2).min(output.len() as u64) as usize;
            let (chunk, rest) = output.split_at_mut(count);
            let relative = at - part.timeline.start;
            let first = read_track(&part.tracks[0], &mut self.active_tracks[0], relative, chunk)?;
            if first == 0 {
                read_track(&part.tracks[1], &mut self.active_tracks[1], relative, chunk)?;
            } else if part.tracks[1].is_some() {
                other.resize(count, 0);
                let second = read_track(
                    &part.tracks[1],
                    &mut self.active_tracks[1],
                    relative,
                    &mut other,
                )?;
                let overlap = first.min(second);
                for (a, b) in chunk[..overlap]
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .zip(other[..overlap].as_chunks::<2>().0)
                {
                    let sum = i32::from(i16::from_le_bytes(*a)) + i32::from(i16::from_le_bytes(*b));
                    *a = ((sum / 2) as i16).to_le_bytes();
                }
                if second > first {
                    chunk[first..second].copy_from_slice(&other[first..second]);
                }
            }
            at += count as u64 / 2;
            output = rest;
        }
        Ok(())
    }
}

fn read_track(
    pcm: &Option<Pcm>,
    file: &mut Option<File>,
    at: u64,
    output: &mut [u8],
) -> io::Result<usize> {
    match (pcm, file) {
        (Some(pcm), Some(file)) => pcm.read(file, at, output),
        _ => Ok(0),
    }
}

fn open_tracks(session: &SessionDir, part: usize) -> io::Result<Tracks> {
    let child;
    let directory = if part == 0 {
        &session.root
    } else {
        child = session_fs::open_dir(&session.root, std::path::Path::new(&format!("part-{part}")))?;
        &child
    };
    let [mic, system] = CHANNELS;
    Ok([
        session_fs::open_file(directory, mic.filename(), false)?,
        session_fs::open_file(directory, system.filename(), false)?,
    ])
}

fn capture_pcm(file: Option<&File>) -> io::Result<Option<Pcm>> {
    let Some(file) = file else { return Ok(None) };
    let (offset, frames) = caf::pcm(file, false)?;
    if frames == 0 {
        Ok(None)
    } else {
        Ok(Some(Pcm::new(file, offset, frames)?))
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn check_wav_size(frames: u64) -> io::Result<()> {
    if frames > (u64::from(u32::MAX) - (HEADER_BYTES - 8)) / 2 {
        return Err(invalid("Recording is too large for RIFF WAV"));
    }
    Ok(())
}

fn wav_header(frames: u64) -> [u8; HEADER_BYTES as usize] {
    let mut out =
        *b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\0\0\0\0\0\0\0\0\x02\0\x10\0data\0\0\0\0";
    let bytes = (frames * 2) as u32;
    out[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    out[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    out[28..32].copy_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out[40..44].copy_from_slice(&bytes.to_le_bytes());
    out
}

/// The exact format admitted by desktop import (RIFF, mono 16 kHz PCM16).
/// Skip extra RIFF chunks without reading their payload and accept the first
/// complete data chunk after the format, as the import route always has.
pub fn wav_pcm_range(mut file: impl Read + Seek, len: u64) -> io::Result<Range<u64>> {
    let bad = || invalid("Expected 16 kHz mono PCM16 WAV");
    let mut riff = [0u8; 12];
    file.read_exact(&mut riff)?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Err(bad());
    }
    let mut pos = 12;
    let mut fmt = false;
    while pos + 8 <= len {
        file.seek(SeekFrom::Start(pos))?;
        let mut header = [0u8; 8];
        file.read_exact(&mut header)?;
        let size = u32::from_le_bytes(header[4..].try_into().unwrap()) as u64;
        let start = pos + 8;
        let end = start + size;
        if end > len {
            return Err(bad());
        }
        match &header[..4] {
            b"fmt " => {
                let mut format = [0; 16];
                fmt = if size >= 16 {
                    file.read_exact(&mut format)?;
                    format[..4] == [1, 0, 1, 0]
                        && format[4..8] == SAMPLE_RATE.to_le_bytes()
                        && format[14..16] == [16, 0]
                } else {
                    false
                };
            }
            b"data" if fmt && size.is_multiple_of(2) => return Ok(start..end),
            _ => {}
        }
        pos = end + (size % 2);
    }
    Err(bad())
}
