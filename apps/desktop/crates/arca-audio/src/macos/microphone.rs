use super::{CHANGED, LOST, PacketQueue, PacketWriter, ROUTE_CHECK_INTERVAL};
use crate::{AudioSource, CaptureGate, MicrophoneSource, PcmPacket, SourceEvent};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, I24, SampleFormat, SizedSample};
use std::io;
use std::time::Instant;

#[derive(Default)]
pub struct CpalMicrophone {
    stream: Option<(cpal::Stream, cpal::DeviceId, Instant)>,
    queue: Option<PacketQueue>,
}

impl AudioSource for CpalMicrophone {
    fn prepare(&mut self, gate: CaptureGate) -> io::Result<()> {
        if self.stream.is_some() {
            return Err(io::Error::other("Microphone is already running"));
        }
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No default microphone"))?;
        let id = device.id().map_err(io::Error::other)?;
        let supported = device.default_input_config().map_err(io::Error::other)?;
        let config = supported.config();
        let (queue, writer) = PacketQueue::new(gate);
        let stream = match supported.sample_format() {
            SampleFormat::F32 => stream::<f32>(device, config, writer),
            SampleFormat::I8 => stream::<i8>(device, config, writer),
            SampleFormat::I16 => stream::<i16>(device, config, writer),
            SampleFormat::I24 => stream::<I24>(device, config, writer),
            SampleFormat::I32 => stream::<i32>(device, config, writer),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "Unsupported microphone sample format",
                ));
            }
        }
        .map_err(io::Error::other)?;
        self.queue = Some(queue);
        self.stream = Some((stream, id, Instant::now()));
        Ok(())
    }

    fn start(&mut self) -> io::Result<()> {
        let (stream, _, checked) = self
            .stream
            .as_mut()
            .ok_or_else(|| io::Error::other("Microphone is not prepared"))?;
        stream.play().map_err(io::Error::other)?;
        *checked = Instant::now();
        Ok(())
    }

    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        if let Some((_, id, last_checked)) = &mut self.stream
            && last_checked.elapsed() >= ROUTE_CHECK_INTERVAL
        {
            *last_checked = Instant::now();
            let current = cpal::default_host()
                .default_input_device()
                .and_then(|device| device.id().ok());
            if current.as_ref() != Some(id) {
                return Ok(Some(SourceEvent::DeviceChanged));
            }
        }
        self.queue.as_ref().map_or(Ok(None), PacketQueue::read)
    }

    fn stop(&mut self) {
        self.stream.take();
    }
}

impl MicrophoneSource for CpalMicrophone {}

fn stream<T: SizedSample>(
    device: cpal::Device,
    config: cpal::StreamConfig,
    writer: PacketWriter,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: cpal::FromSample<T>,
{
    let sample_rate = config.sample_rate;
    let channels = config.channels;
    let errors = writer.clone();
    device.build_input_stream(
        config,
        move |samples: &[T], _| {
            if writer.accepting() {
                writer.write(PcmPacket {
                    sample_rate,
                    channels,
                    samples: samples
                        .iter()
                        .map(|sample| sample.to_sample::<f32>())
                        .collect(),
                });
            }
        },
        move |error| {
            if let Some(reason) = interruption(error.kind()) {
                errors.interrupt(reason);
            }
        },
        None,
    )
}

/// What an error on a running stream means for it, or nothing when the stream goes on.
fn interruption(kind: ErrorKind) -> Option<u8> {
    match kind {
        // One late audio cycle on a busy Mac, or ordinary thread priority. The next buffer comes.
        ErrorKind::Xrun | ErrorKind::RealtimeDenied => None,
        ErrorKind::DeviceChanged | ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => {
            Some(CHANGED)
        }
        _ => Some(LOST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overloaded_mac_does_not_end_the_recording() {
        assert_eq!(interruption(ErrorKind::Xrun), None);
        assert_eq!(interruption(ErrorKind::RealtimeDenied), None);
        assert_eq!(interruption(ErrorKind::DeviceNotAvailable), Some(CHANGED));
        assert_eq!(interruption(ErrorKind::BackendError), Some(LOST));
    }
}
