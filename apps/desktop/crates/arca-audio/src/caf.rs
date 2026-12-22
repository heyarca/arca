use crate::pcm::SAMPLE_RATE;
use cap_std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

const FILE_HEADER: &[u8] = b"caff\0\x01\0\0";
const DESCRIPTION_SIZE: u64 = 32;
const LPCM_LITTLE_ENDIAN: u32 = 2;
const BYTES_PER_FRAME: u64 = 2;
const HEADER_LEN: usize = 68;
const LPCM_DESCRIPTION: [u32; 5] = [LPCM_LITTLE_ENDIAN, BYTES_PER_FRAME as u32, 1, 1, 16];

fn header() -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(FILE_HEADER);
    header.extend_from_slice(b"desc");
    header.extend_from_slice(&DESCRIPTION_SIZE.to_be_bytes());
    header.extend_from_slice(&f64::from(SAMPLE_RATE).to_be_bytes());
    header.extend_from_slice(b"lpcm");
    for field in LPCM_DESCRIPTION {
        header.extend_from_slice(&field.to_be_bytes());
    }
    header.extend_from_slice(b"data");
    header.extend_from_slice(&u64::MAX.to_be_bytes());
    header.extend_from_slice(&0u32.to_be_bytes()); // edit count
    header
}

pub(crate) fn initialize(mut file: File) -> io::Result<File> {
    file.write_all(&header())?;
    Ok(file)
}

pub(crate) fn write(file: &mut File, samples: &[i16]) -> io::Result<()> {
    let mut bytes = [0; 8192];
    for chunk in samples.chunks(bytes.len() / 2) {
        for (sample, out) in chunk.iter().zip(bytes.as_chunks_mut::<2>().0) {
            *out = sample.to_le_bytes();
        }
        file.write_all(&bytes[..chunk.len() * 2])?;
    }
    Ok(())
}

/// Cuts the PCM to `frames`, or extends it with silence. The file stays sparse, so even an hour of
/// silence is written at once and takes no space.
pub(crate) fn resize(file: &mut File, frames: u64) -> io::Result<()> {
    file.set_len(HEADER_LEN as u64 + frames * BYTES_PER_FRAME)?;
    file.seek(SeekFrom::End(0))?;
    Ok(())
}

/// Only an empty file or the complete, unchanged header written by this app.
pub(crate) fn is_empty(mut file: &File) -> io::Result<bool> {
    match file.metadata()?.len() {
        0 => Ok(true),
        len if len == HEADER_LEN as u64 => {
            Ok(read::<HEADER_LEN>(&mut file)? == header().as_slice())
        }
        _ => Ok(false),
    }
}

/// Returns the number of complete PCM frames. Recovery can drop an incomplete tail.
pub(crate) fn frames(file: &File, repair: bool) -> io::Result<u64> {
    Ok(pcm(file, repair)?.1)
}

/// File offset and frame count of the capture PCM.
pub(crate) fn pcm(mut file: &File, repair: bool) -> io::Result<(u64, u64)> {
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok((0, 0));
    }
    // Our writer emits the entire header before accepting any PCM.
    if repair && len < HEADER_LEN as u64 {
        file.set_len(0)?;
        file.sync_all()?;
        return Ok((0, 0));
    }
    file.seek(SeekFrom::Start(0))?;
    if read::<8>(&mut file)? != FILE_HEADER {
        return Err(invalid_caf());
    }

    let mut format_seen = false;
    while file.stream_position()? < len {
        let tag = read::<4>(&mut file)?;
        let size = u64::from_be_bytes(read(&mut file)?);
        let body = file.stream_position()?;
        match &tag {
            b"desc" if size == DESCRIPTION_SIZE => {
                let rate = f64::from_be_bytes(read(&mut file)?);
                let id = read::<4>(&mut file)?;
                if rate != f64::from(SAMPLE_RATE) || id != *b"lpcm" {
                    return Err(invalid_caf());
                }
                for field in LPCM_DESCRIPTION {
                    if u32::from_be_bytes(read(&mut file)?) != field {
                        return Err(invalid_caf());
                    }
                }
                format_seen = true;
            }
            b"data" if format_seen => {
                let available = len.checked_sub(body + 4).ok_or_else(invalid_caf)?;
                let open = size == u64::MAX;
                let bytes = if open {
                    available
                } else {
                    size.checked_sub(4)
                        .filter(|bytes| *bytes <= available)
                        .ok_or_else(invalid_caf)?
                };
                let trailing = bytes % BYTES_PER_FRAME;
                if trailing != 0 {
                    if !repair || !open {
                        return Err(invalid_caf());
                    }
                    file.set_len(len - trailing)?;
                    file.sync_all()?;
                }
                return Ok((body + 4, bytes / BYTES_PER_FRAME));
            }
            _ => {}
        }
        let end = body
            .checked_add(size)
            .filter(|end| *end <= len)
            .ok_or_else(invalid_caf)?;
        file.seek(SeekFrom::Start(end))?;
    }
    Err(invalid_caf())
}

fn read<const N: usize>(mut file: impl Read) -> io::Result<[u8; N]> {
    let mut buf = [0; N];
    file.read_exact(&mut buf)?;
    Ok(buf)
}

fn invalid_caf() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Expected 16 kHz mono PCM CAF")
}
