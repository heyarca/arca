use std::collections::VecDeque;
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use std::time::{Duration, Instant};

/// Interleaved native PCM. This stays inside the Rust audio boundary.
#[derive(Clone, Debug)]
pub struct PcmPacket {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl PcmPacket {
    /// Digital silence. A quiet room is close to zero, but never exactly zero.
    pub(crate) fn is_silent(&self) -> bool {
        self.samples.iter().all(|sample| *sample == 0.0)
    }
}

#[derive(Clone, Debug)]
pub enum SourceEvent {
    Pcm(PcmPacket),
    DeviceChanged,
}

/// Opened once the source's own device is armed. Native sources drop callbacks
/// before then rather than queueing samples that predate the epoch.
#[derive(Clone, Default)]
pub struct CaptureGate(Arc<AtomicU8>);

const PENDING: u8 = 0;
const OPEN: u8 = 1;
const CLOSED: u8 = 2;

impl CaptureGate {
    pub fn is_open(&self) -> bool {
        self.0.load(Ordering::Acquire) == OPEN
    }

    pub(crate) fn open(&self) {
        let _ = self
            .0
            .compare_exchange(PENDING, OPEN, Ordering::AcqRel, Ordering::Acquire);
    }

    /// Irreversibly stops admission to the current part.
    pub fn close(&self) {
        self.0.store(CLOSED, Ordering::Release);
    }
}

pub trait AudioSource: Send {
    /// Configures the hardware without starting capture.
    fn prepare(&mut self, gate: CaptureGate) -> io::Result<()>;
    /// Arms the prepared device. PCM from before the gate opens is ignored.
    fn start(&mut self) -> io::Result<()>;
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>>;
    /// Host time of the first frame of the PCM packet just returned by
    /// `try_read`. Both devices must use the same monotonic clock.
    fn capture_time(&self) -> Option<Duration> {
        None
    }
    /// Stops producing events. Already queued PCM must remain readable until drained.
    fn stop(&mut self);
}

pub trait MicrophoneSource: AudioSource {}

/// Runs on its own thread, so any of its calls may block without holding up the recording.
pub trait SystemAudioSource: AudioSource {
    /// False while it delivers only silence although another app is playing. macOS answers a
    /// source without permission that way instead of refusing it.
    fn audible(&self) -> bool {
        true
    }
}

pub trait Clock: Send {
    /// Time since an arbitrary, stable origin. Must not move backward.
    fn now(&self) -> Duration;
}

pub struct MonotonicClock(Instant);

impl Default for MonotonicClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// Device-free replay tools. Each start consumes one run of the fixture.
pub mod fake {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    pub struct ManualClock(Arc<Mutex<Duration>>);

    impl ManualClock {
        pub fn advance(&self, amount: Duration) {
            *self.0.lock().expect("fixture clock poisoned") += amount;
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Duration {
            *self.0.lock().expect("fixture clock poisoned")
        }
    }

    pub struct FixtureSource {
        runs: VecDeque<Vec<SourceEvent>>,
        pending: VecDeque<SourceEvent>,
    }

    impl FixtureSource {
        pub fn new(runs: impl IntoIterator<Item = Vec<SourceEvent>>) -> Self {
            Self {
                runs: runs.into_iter().collect(),
                pending: VecDeque::new(),
            }
        }
    }

    impl AudioSource for FixtureSource {
        fn prepare(&mut self, _: CaptureGate) -> io::Result<()> {
            Ok(())
        }

        fn start(&mut self) -> io::Result<()> {
            self.pending = self.runs.pop_front().unwrap_or_default().into();
            Ok(())
        }

        fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
            Ok(self.pending.pop_front())
        }

        fn stop(&mut self) {}
    }

    impl MicrophoneSource for FixtureSource {}
    impl SystemAudioSource for FixtureSource {}
}
