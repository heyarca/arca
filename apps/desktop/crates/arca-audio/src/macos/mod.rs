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
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::time::Duration;

/// Five seconds. The reader asks the audio server about the route between packets, and a loaded server
/// has taken four seconds to answer.
const QUEUE_SECONDS: usize = 5;
/// Room for that in buffers of only 32 frames at 48 kHz. An empty place costs no more than the header
/// of a packet.
const QUEUE_PACKETS: usize = 7_500;
const ROUTE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
const LIVE: u8 = 0;
const LOST: u8 = 1;
const CHANGED: u8 = 2;

struct PacketQueue {
    packets: Receiver<(PcmPacket, Option<Duration>)>,
    captured: Cell<Option<Duration>>,
    waiting: Arc<AtomicUsize>,
    taking: Arc<AtomicBool>,
    status: Arc<AtomicU8>,
    reported: Cell<bool>,
}

#[derive(Clone)]
struct PacketWriter {
    packets: SyncSender<(PcmPacket, Option<Duration>)>,
    /// Samples in the queue, of all channels.
    waiting: Arc<AtomicUsize>,
    /// The reader has a packet out of the queue that `waiting` may still count.
    taking: Arc<AtomicBool>,
    status: Arc<AtomicU8>,
    gate: CaptureGate,
}

impl PacketQueue {
    fn new(gate: CaptureGate) -> (Self, PacketWriter) {
        let (tx, rx) = mpsc::sync_channel(QUEUE_PACKETS);
        let status = Arc::new(AtomicU8::new(LIVE));
        let waiting = Arc::new(AtomicUsize::new(0));
        let taking = Arc::new(AtomicBool::new(false));
        (
            Self {
                packets: rx,
                captured: Cell::new(None),
                waiting: waiting.clone(),
                taking: taking.clone(),
                status: status.clone(),
                reported: Cell::new(false),
            },
            PacketWriter {
                packets: tx,
                waiting,
                taking,
                status,
                gate,
            },
        )
    }

    fn take(&self) -> Option<SourceEvent> {
        self.taking.store(true, Ordering::SeqCst);
        let packet = self.packets.try_recv().ok();
        if let Some((packet, captured)) = &packet {
            self.captured.set(*captured);
            self.waiting
                .fetch_sub(packet.samples.len(), Ordering::SeqCst);
        }
        self.taking.store(false, Ordering::SeqCst);
        packet.map(|(packet, _)| SourceEvent::Pcm(packet))
    }

    fn read(&self) -> io::Result<Option<SourceEvent>> {
        if let Some(packet) = self.take() {
            return Ok(Some(packet));
        }
        let status = self.status.load(Ordering::Acquire);
        if status == LIVE || self.reported.replace(true) {
            return Ok(None);
        }
        // Seeing the latch also makes any earlier enqueue visible. Recheck in
        // case the final pre-discontinuity packet raced the first try_recv.
        if let Some(packet) = self.take() {
            self.reported.set(false);
            return Ok(Some(packet));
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

    #[cfg(test)]
    fn write(&self, packet: PcmPacket) {
        self.write_at(packet, None);
    }

    fn write_at(&self, packet: PcmPacket, captured: Option<Duration>) {
        if !self.accepting() {
            return;
        }
        let samples = packet.samples.len();
        let limit = QUEUE_SECONDS * packet.sample_rate as usize * usize::from(packet.channels);
        // Counted before it can be read, so that the reader never takes off what is not there yet.
        self.waiting.fetch_add(samples, Ordering::SeqCst);
        // While the reader takes a packet out, the count may still hold it, and there is room. Asked
        // first: only this thread adds, so a count that is too high after a "no" was too high then.
        let taking = self.taking.load(Ordering::SeqCst);
        // One packet always fits, however long a device makes it.
        if !taking && self.waiting.load(Ordering::SeqCst) > limit.max(samples) {
            self.waiting.fetch_sub(samples, Ordering::SeqCst);
            self.interrupt(LOST);
        } else if let Err(TrySendError::Full(_)) = self.packets.try_send((packet, captured)) {
            self.waiting.fetch_sub(samples, Ordering::SeqCst);
            self.interrupt(LOST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_time_follows_the_dequeued_packet() {
        let gate = CaptureGate::default();
        let (queue, writer) = PacketQueue::new(gate.clone());
        gate.open();
        for ms in [100, 120] {
            writer.write_at(
                PcmPacket {
                    sample_rate: 16_000,
                    channels: 1,
                    samples: vec![0.0; 320],
                },
                Some(Duration::from_millis(ms)),
            );
        }
        for ms in [100, 120] {
            assert!(matches!(queue.read().unwrap(), Some(SourceEvent::Pcm(_))));
            assert_eq!(queue.captured.get(), Some(Duration::from_millis(ms)));
        }
    }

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
    fn the_queue_holds_five_seconds_whatever_the_size_of_the_buffers() {
        for (frames, channels, fit) in [(32, 1, 7_500), (512, 1, 468), (4_096, 2, 58)] {
            let gate = CaptureGate::default();
            gate.open();
            let (queue, writer) = PacketQueue::new(gate);
            let packet = || PcmPacket {
                sample_rate: 48_000,
                channels,
                samples: vec![0.5; frames * usize::from(channels)],
            };
            for _ in 0..fit {
                writer.write(packet());
            }
            assert!(writer.accepting(), "{frames}");
            // A packet that was read makes room for another one, and only for one.
            assert!(matches!(queue.read().unwrap(), Some(SourceEvent::Pcm(_))));
            writer.write(packet());
            assert!(writer.accepting(), "{frames}");
            writer.write(packet());
            assert!(!writer.accepting(), "{frames}");
        }
    }

    #[test]
    fn a_packet_the_reader_is_taking_out_does_not_count_as_waiting() {
        let gate = CaptureGate::default();
        gate.open();
        let (queue, writer) = PacketQueue::new(gate);
        let second = || PcmPacket {
            sample_rate: 16_000,
            channels: 1,
            samples: vec![0.5; 16_000],
        };
        for _ in 0..QUEUE_SECONDS {
            writer.write(second());
        }
        // The reader stopped between taking the packet and counting it off.
        queue.taking.store(true, Ordering::SeqCst);
        let (taken, _) = queue.packets.try_recv().unwrap();
        writer.write(second());
        assert!(writer.accepting(), "five seconds wait, not six");
        queue
            .waiting
            .fetch_sub(taken.samples.len(), Ordering::SeqCst);
        queue.taking.store(false, Ordering::SeqCst);
        writer.write(second());
        assert!(!writer.accepting(), "now it is six");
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
        // What had arrived of the system audio is in its track, not only the silence around it.
        let track = std::fs::read(&tracks.files[1].path).unwrap();
        let sound = track[68..].as_chunks::<2>().0;
        let sound = sound.iter().filter(|sample| **sample != [0, 0]).count();
        assert!(sound >= 8, "{sound} frames of sound");
    }
}
