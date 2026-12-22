//! macOS capture adapters. Constructing either adapter does not open a device.

mod microphone;
mod routing;
mod tap;

pub use microphone::CpalMicrophone;
pub use tap::CoreAudioSystemAudio;

use crate::{CaptureGate, PcmPacket, SourceEvent};
use std::cell::Cell;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};

/// About five seconds at 48 kHz in the usual 512-frame buffers. The reader asks the audio server
/// about the route between packets, and a loaded server has taken four seconds to answer.
const QUEUE_PACKETS: usize = 512;
const ROUTE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
const LIVE: u8 = 0;
const LOST: u8 = 1;
const CHANGED: u8 = 2;

struct PacketQueue {
    packets: Receiver<PcmPacket>,
    status: Arc<AtomicU8>,
    reported: Cell<bool>,
}

#[derive(Clone)]
struct PacketWriter {
    packets: SyncSender<PcmPacket>,
    status: Arc<AtomicU8>,
    gate: CaptureGate,
}

impl PacketQueue {
    fn new(gate: CaptureGate) -> (Self, PacketWriter) {
        let (tx, rx) = mpsc::sync_channel(QUEUE_PACKETS);
        let status = Arc::new(AtomicU8::new(LIVE));
        (
            Self {
                packets: rx,
                status: status.clone(),
                reported: Cell::new(false),
            },
            PacketWriter {
                packets: tx,
                status,
                gate,
            },
        )
    }

    fn read(&self) -> io::Result<Option<SourceEvent>> {
        if let Ok(packet) = self.packets.try_recv() {
            return Ok(Some(SourceEvent::Pcm(packet)));
        }
        let status = self.status.load(Ordering::Acquire);
        if status == LIVE || self.reported.replace(true) {
            return Ok(None);
        }
        // Seeing the latch also makes any earlier enqueue visible. Recheck in
        // case the final pre-discontinuity packet raced the first try_recv.
        if let Ok(packet) = self.packets.try_recv() {
            self.reported.set(false);
            return Ok(Some(SourceEvent::Pcm(packet)));
        }
        if status == LOST {
            Err(io::Error::other(
                "Audio callback failed or the capture queue overflowed",
            ))
        } else {
            Ok(Some(SourceEvent::DeviceChanged))
        }
    }
}

impl PacketWriter {
    fn accepting(&self) -> bool {
        self.gate.is_open() && self.status.load(Ordering::Acquire) == LIVE
    }

    fn interrupt(&self, reason: u8) {
        self.gate.close();
        let _ = self
            .status
            .compare_exchange(LIVE, reason, Ordering::AcqRel, Ordering::Acquire);
    }

    fn write(&self, packet: PcmPacket) {
        if self.accepting()
            && let Err(TrySendError::Full(_)) = self.packets.try_send(packet)
        {
            self.interrupt(LOST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_keeps_only_the_prefix_before_overflow() {
        let gate = CaptureGate::default();
        let (queue, writer) = PacketQueue::new(gate.clone());
        let packet = || PcmPacket {
            sample_rate: 16_000,
            channels: 1,
            samples: vec![0.0],
        };
        for _ in 0..=QUEUE_PACKETS {
            writer.write(packet());
        }
        assert!(queue.read().unwrap().is_none());
        let (peer, peer_writer) = PacketQueue::new(gate.clone());
        gate.open();
        peer_writer.write(packet());
        for _ in 0..=QUEUE_PACKETS {
            writer.write(packet());
        }
        assert!(matches!(queue.read().unwrap(), Some(SourceEvent::Pcm(_))));
        writer.write(packet()); // freeing space must not let post-gap PCM through
        for _ in 1..QUEUE_PACKETS {
            assert!(matches!(queue.read().unwrap(), Some(SourceEvent::Pcm(_))));
        }
        assert!(queue.read().is_err());
        peer_writer.write(packet()); // the cutoff covers both tracks
        assert!(matches!(peer.read().unwrap(), Some(SourceEvent::Pcm(_))));
        assert!(peer.read().unwrap().is_none());
        writer.write(packet());
        assert!(queue.read().unwrap().is_none());
    }

    #[test]
    fn stopping_after_real_queue_overflow_retains_both_tracks() {
        use crate::{
            AudioSource, Channel, MicrophoneSource, Phase, Recording, SystemAudioSource,
            fake::ManualClock,
        };
        use std::sync::Mutex;

        #[derive(Default)]
        struct QueuedSource {
            queue: Option<PacketQueue>,
            writer: Arc<Mutex<Option<PacketWriter>>>,
        }
        impl AudioSource for QueuedSource {
            fn prepare(&mut self, gate: CaptureGate) -> io::Result<()> {
                let (queue, writer) = PacketQueue::new(gate);
                self.queue = Some(queue);
                *self.writer.lock().unwrap() = Some(writer);
                Ok(())
            }
            fn start(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
                self.queue.as_ref().unwrap().read()
            }
            fn stop(&mut self) {}
        }
        impl MicrophoneSource for QueuedSource {}
        impl SystemAudioSource for QueuedSource {}

        let parent = tempfile::tempdir().unwrap();
        let mic = QueuedSource::default();
        let system = QueuedSource::default();
        let (mic_writer, system_writer) = (mic.writer.clone(), system.writer.clone());
        let mut recording = Recording::new(
            Box::new(mic),
            Some(Box::new(system)),
            Box::new(ManualClock::default()),
        );
        let session = crate::OwnerSessions::open(parent.path(), "tests")
            .unwrap()
            .create("00000000-0000-4000-8000-000000000001")
            .unwrap();
        recording.start(&session).unwrap();
        let packet = |n| PcmPacket {
            sample_rate: crate::SAMPLE_RATE,
            channels: 1,
            samples: vec![0.5; n],
        };
        let mic_writer = mic_writer.lock().unwrap().clone().unwrap();
        mic_writer.write(packet(1_200));
        // System audio opens and delivers on its own thread.
        while !recording.poll().unwrap().system_audio {
            if let Some(writer) = system_writer.lock().unwrap().as_ref() {
                writer.write(packet(8));
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        for _ in 0..=QUEUE_PACKETS {
            mic_writer.write(packet(1));
        }
        assert!(recording.stop().is_err());
        assert_eq!(recording.snapshot().phase, Phase::Recovering);
        let tracks = recording.stop().unwrap();
        assert_eq!(
            tracks.files.iter().map(|f| f.channel).collect::<Vec<_>>(),
            [Channel::Microphone, Channel::SystemAudio]
        );
        assert_eq!(tracks.files[0].frames, 1_200 + QUEUE_PACKETS as u64);
    }
}
