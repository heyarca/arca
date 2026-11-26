use std::io;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Idle,
    Starting,
    Recording,
    Paused,
    Stopping,
    Finished,
    Failed,
    Recovering,
}

/// Status safe to project onto an IPC type. It contains no samples or device handles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub phase: Phase,
    pub elapsed: Duration,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Start,
    Open,
    Pause,
    Recover,
    Stop,
    Finish,
    Fail,
}

pub(crate) struct Lifecycle {
    phase: Phase,
    elapsed: Duration,
    active_since: Option<Duration>,
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            elapsed: Duration::ZERO,
            active_since: None,
        }
    }
}

impl Lifecycle {
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }

    pub(crate) fn snapshot(&self, now: Duration) -> Snapshot {
        Snapshot {
            phase: self.phase,
            elapsed: self.elapsed
                + self
                    .active_since
                    .map_or(Duration::ZERO, |at| now.saturating_sub(at)),
        }
    }

    pub(crate) fn seed_elapsed(&mut self, elapsed: Duration) {
        self.elapsed = elapsed;
    }

    pub(crate) fn apply(&mut self, event: Event, now: Duration) -> io::Result<()> {
        use Event::*;
        use Phase::*;
        let next = match (self.phase, event) {
            (Idle | Paused, Start) => Starting,
            (Starting | Recovering, Open) => Recording,
            (Starting | Recording | Recovering, Pause) => Paused,
            (Idle | Starting | Recording | Paused | Recovering | Stopping, Recover) => Recovering,
            (Starting | Recording | Paused | Recovering, Stop) => Stopping,
            (Stopping, Finish) => Finished,
            (Starting | Recording | Paused | Stopping | Recovering, Fail) => Failed,
            (phase, event) => {
                return Err(io::Error::other(format!(
                    "Cannot {event:?} while {phase:?}"
                )));
            }
        };
        self.elapsed = self.snapshot(now).elapsed;
        self.active_since = (next == Recording).then_some(now);
        self.phase = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_and_stopping_are_explicit_transitions() {
        let mut lifecycle = Lifecycle::default();
        assert!(lifecycle.apply(Event::Open, Duration::ZERO).is_err());
        lifecycle.apply(Event::Start, Duration::ZERO).unwrap();
        assert_eq!(lifecycle.phase(), Phase::Starting);
        lifecycle
            .apply(Event::Open, Duration::from_secs(2))
            .unwrap();
        lifecycle
            .apply(Event::Stop, Duration::from_secs(5))
            .unwrap();
        assert_eq!(lifecycle.phase(), Phase::Stopping);
        assert!(
            lifecycle
                .apply(Event::Start, Duration::from_secs(5))
                .is_err()
        );
        lifecycle
            .apply(Event::Finish, Duration::from_secs(6))
            .unwrap();
        assert_eq!(
            lifecycle.snapshot(Duration::from_secs(7)),
            Snapshot {
                phase: Phase::Finished,
                elapsed: Duration::from_secs(3),
            }
        );
    }
}
