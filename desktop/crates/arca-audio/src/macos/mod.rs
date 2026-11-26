//! macOS capture adapters. Constructing either adapter does not open a device.

mod microphone;
mod routing;
mod tap;

pub use microphone::CpalMicrophone;
pub use tap::CoreAudioSystemAudio;

use crate::{PcmPacket, SourceEvent};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};

const QUEUE_PACKETS: usize = 32;
const ROUTE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

struct PacketQueue {
    packets: Receiver<PcmPacket>,
    failed: Arc<AtomicBool>,
    changed: Arc<AtomicBool>,
}

#[derive(Clone)]
struct PacketWriter {
    packets: SyncSender<PcmPacket>,
    failed: Arc<AtomicBool>,
    changed: Arc<AtomicBool>,
}

impl PacketQueue {
    fn new() -> (Self, PacketWriter) {
        let (tx, rx) = mpsc::sync_channel(QUEUE_PACKETS);
        let failed = Arc::new(AtomicBool::new(false));
        let changed = Arc::new(AtomicBool::new(false));
        (
            Self {
                packets: rx,
                failed: failed.clone(),
                changed: changed.clone(),
            },
            PacketWriter {
                packets: tx,
                failed,
                changed,
            },
        )
    }

    fn read(&self) -> io::Result<Option<SourceEvent>> {
        if let Ok(packet) = self.packets.try_recv() {
            return Ok(Some(SourceEvent::Pcm(packet)));
        }
        if self.failed.swap(false, Ordering::Relaxed) {
            return Err(io::Error::other(
                "Audio callback failed or the capture queue overflowed",
            ));
        }
        Ok(self
            .changed
            .swap(false, Ordering::Relaxed)
            .then_some(SourceEvent::DeviceChanged))
    }
}

impl PacketWriter {
    fn write(&self, packet: PcmPacket) {
        if let Err(TrySendError::Full(_)) = self.packets.try_send(packet) {
            self.failed.store(true, Ordering::Relaxed);
        }
    }
}
