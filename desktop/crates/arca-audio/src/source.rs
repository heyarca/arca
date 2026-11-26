use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

/// Interleaved native PCM. This stays inside the Rust audio boundary.
#[derive(Clone, Debug)]
pub struct PcmPacket {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

#[derive(Clone, Debug)]
pub enum SourceEvent {
    Pcm(PcmPacket),
    DeviceChanged,
}

pub trait AudioSource: Send {
    fn start(&mut self) -> io::Result<()>;
    fn try_read(&mut self) -> io::Result<Option<SourceEvent>>;
    /// Stops producing events. Already queued PCM must remain readable until drained.
    fn stop(&mut self);
}

pub trait MicrophoneSource: AudioSource {}
pub trait SystemAudioSource: AudioSource {}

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
