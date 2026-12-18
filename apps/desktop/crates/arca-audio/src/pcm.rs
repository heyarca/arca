use crate::source::PcmPacket;
use std::io;

pub const SAMPLE_RATE: u32 = 16_000;

/// Streaming box resampler. The partial output frame carries across callbacks.
#[derive(Default)]
pub(crate) struct Normalizer {
    format: Option<(u32, u16)>,
    filled: u32,
    sum: f64,
}

impl Normalizer {
    pub(crate) fn convert(&mut self, packet: PcmPacket) -> io::Result<Vec<i16>> {
        let PcmPacket {
            sample_rate,
            channels,
            samples,
        } = packet;
        if sample_rate == 0 || channels == 0 || !samples.len().is_multiple_of(channels.into()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid PCM packet",
            ));
        }
        if *self.format.get_or_insert((sample_rate, channels)) != (sample_rate, channels) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "PCM format changed without a device event",
            ));
        }
        let mut output = Vec::new();
        for frame in samples.chunks_exact(channels.into()) {
            let mono = frame
                .iter()
                .copied()
                .filter(|s| s.is_finite())
                .map(f64::from)
                .sum::<f64>()
                / f64::from(channels);
            let mut remaining = SAMPLE_RATE;
            while remaining != 0 {
                let width = remaining.min(sample_rate - self.filled);
                self.filled += width;
                self.sum += mono * f64::from(width);
                remaining -= width;
                if self.filled == sample_rate {
                    let sample = self.sum / f64::from(sample_rate);
                    output.push((sample * 32_768.0).round() as i16);
                    self.filled = 0;
                    self.sum = 0.0;
                }
            }
        }
        Ok(output)
    }
}
