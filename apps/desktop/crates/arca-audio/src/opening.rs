use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

const IDLE: u8 = 0;
const OPENING: u8 = 1;
const ABANDONED: u8 = 2;

/// Lets another thread give up on a recording whose microphone is stuck while it opens. Core Audio
/// can hold a microphone back without a limit, for example because of what another app does.
#[derive(Clone, Default)]
pub struct Opening(Arc<AtomicU8>);

impl Opening {
    pub fn in_progress(&self) -> bool {
        self.0.load(Ordering::Acquire) == OPENING
    }

    /// Returns true when the microphone was being opened, also when it was given up before. The
    /// recording then writes nothing more and fails once the stuck call returns, so its session can
    /// be finished without it.
    pub fn abandon(&self) -> bool {
        self.step(OPENING, ABANDONED) || self.0.load(Ordering::Acquire) == ABANDONED
    }

    pub(crate) fn begin(&self) {
        self.step(IDLE, OPENING);
    }

    /// Returns false when the recording was given up in the meantime.
    pub(crate) fn finish(&self) -> bool {
        self.step(OPENING, IDLE)
    }

    fn step(&self, from: u8, to: u8) -> bool {
        self.0
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}
