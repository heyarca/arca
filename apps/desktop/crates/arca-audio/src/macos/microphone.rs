use super::{CHANGED, LOST, PacketQueue, PacketWriter, ROUTE_CHECK_INTERVAL, routing};
use crate::{AudioSource, CaptureGate, MicrophoneSource, PcmPacket, SourceEvent};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, I24, SampleFormat, SizedSample};
use std::io;
use std::time::{Duration, Instant};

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
        routing::default_input()?;
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No default microphone"))?;
        let id = device.id().map_err(open_error)?;
        let supported = device.default_input_config().map_err(open_error)?;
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
        .map_err(open_error)?;
        self.queue = Some(queue);
        self.stream = Some((stream, id, Instant::now()));
        Ok(())
    }

    fn start(&mut self) -> io::Result<()> {
        let (stream, _, checked) = self
            .stream
            .as_mut()
            .ok_or_else(|| io::Error::other("Microphone is not prepared"))?;
        stream.play().map_err(open_error)?;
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

    fn capture_time(&self) -> Option<Duration> {
        self.queue.as_ref()?.captured.get()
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
        move |samples: &[T], info| {
            if writer.accepting() {
                writer.write_at(
                    PcmPacket {
                        sample_rate,
                        channels,
                        samples: samples
                            .iter()
                            .map(|sample| sample.to_sample::<f32>())
                            .collect(),
                    },
                    first_frame_time(info.timestamp()),
                );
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

fn first_frame_time(timestamp: cpal::InputStreamTimestamp) -> Option<Duration> {
    // CPAL 0.18.2 calls AUHAL's raw first-frame host time "callback". At
    // 48 kHz it preceded entry by 12.27 ms (512 frames + 74 safety frames).
    // Like the tap's inInputTime, use it directly. "capture" subtracts the
    // buffer, device latency and safety offset, shifting this mic by 51.21 ms.
    let time = timestamp.callback.duration_since(cpal::StreamInstant::ZERO);
    (!time.is_zero()).then_some(time)
}

fn open_error(error: cpal::Error) -> io::Error {
    let taken = routing::default_input().is_ok_and(routing::taken);
    io::Error::new(
        failure(error.kind(), taken),
        format!("{:?}: {error}", error.kind()),
    )
}

/// The kind a caller can explain: denied, busy, missing or simply failed.
fn failure(kind: ErrorKind, taken: bool) -> io::ErrorKind {
    match kind {
        // Core Audio answers a start on a device another app holds with a permission error.
        _ if taken => io::ErrorKind::ResourceBusy,
        ErrorKind::DeviceBusy => io::ErrorKind::ResourceBusy,
        ErrorKind::PermissionDenied => io::ErrorKind::PermissionDenied,
        _ => io::ErrorKind::Other,
    }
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
    fn auhal_first_frame_keeps_the_raw_host_time() {
        // This fixture relies on how the pinned macOS backend fills both fields.
        assert!(
            include_str!("../../Cargo.toml").contains("cpal = \"=0.18.2\""),
            "Remeasure AUHAL callback and capture times before changing CPAL"
        );
        let first_frame = Duration::from_secs(10);
        let callback = cpal::StreamInstant::ZERO.checked_add(first_frame).unwrap();
        let (buffer, latency, safety) = (512, 1872, 74);
        let delay = Duration::from_secs_f64(f64::from(buffer + latency + safety) / 48_000.0);
        let timestamp = cpal::InputStreamTimestamp {
            callback,
            capture: callback.checked_sub(delay).unwrap(),
        };
        assert_eq!(first_frame_time(timestamp), Some(first_frame));
        assert_eq!(
            first_frame_time(cpal::InputStreamTimestamp {
                callback: cpal::StreamInstant::ZERO,
                capture: cpal::StreamInstant::ZERO,
            }),
            None
        );
    }

    #[test]
    fn a_microphone_held_by_another_app_is_busy_and_not_denied() {
        assert_eq!(
            failure(ErrorKind::PermissionDenied, true),
            io::ErrorKind::ResourceBusy
        );
        assert_eq!(
            failure(ErrorKind::PermissionDenied, false),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            failure(ErrorKind::DeviceBusy, false),
            io::ErrorKind::ResourceBusy
        );
        assert_eq!(
            failure(ErrorKind::DeviceNotAvailable, false),
            io::ErrorKind::Other
        );
    }

    #[test]
    fn an_overloaded_mac_does_not_end_the_recording() {
        assert_eq!(interruption(ErrorKind::Xrun), None);
        assert_eq!(interruption(ErrorKind::RealtimeDenied), None);
        assert_eq!(interruption(ErrorKind::DeviceNotAvailable), Some(CHANGED));
        assert_eq!(interruption(ErrorKind::BackendError), Some(LOST));
    }
}
