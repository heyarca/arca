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
    /// Written PCM across all parts, without time spent waiting for devices or frames.
    pub elapsed: Duration,
    /// Whether system audio is arriving. False means the microphone is all there is, which the person
    /// is told, so a pause keeps the last answer. False once the recording is over.
    pub system_audio: bool,
    /// The microphone has delivered nothing but exact zeros for ten seconds, as a muted headset or
    /// a closed MacBook does. The recording goes on. False while no microphone is open.
    pub microphone_silent: bool,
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

pub(crate) struct Lifecycle(Phase);

impl Default for Lifecycle {
    fn default() -> Self {
        Self(Phase::Idle)
    }
}

impl Lifecycle {
    pub(crate) fn phase(&self) -> Phase {
        self.0
    }

    pub(crate) fn apply(&mut self, event: Event) -> io::Result<()> {
        use Event::*;
        use Phase::*;
        let next = match (self.0, event) {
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
        self.0 = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_and_stopping_are_explicit_transitions() {
        let mut lifecycle = Lifecycle::default();
        assert!(lifecycle.apply(Event::Open).is_err());
        lifecycle.apply(Event::Start).unwrap();
        assert_eq!(lifecycle.phase(), Phase::Starting);
        lifecycle.apply(Event::Open).unwrap();
        lifecycle.apply(Event::Stop).unwrap();
        assert_eq!(lifecycle.phase(), Phase::Stopping);
        assert!(lifecycle.apply(Event::Start).is_err());
        lifecycle.apply(Event::Finish).unwrap();
        assert_eq!(lifecycle.phase(), Phase::Finished);
    }
}
