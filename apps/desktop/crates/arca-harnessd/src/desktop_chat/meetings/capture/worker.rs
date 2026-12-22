//! One recording on its own thread.
//!
//! Opening, reading and closing a device can each wait for the audio server, sometimes without a
//! limit. The daemon sends commands here and reads what the thread last reported, so nothing else
//! waits with it.

use arca_audio::{Opening, Phase, Recording, SessionDir, Snapshot};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, watch};

const POLL: Duration = Duration::from_millis(25);
/// A lost microphone is opened again for this long before the recording counts as interrupted.
const REOPEN_FOR: Duration = Duration::from_millis(if cfg!(test) { 1_000 } else { 30_000 });
/// Waits between two attempts, doubling from the first to the second.
const REOPEN_WAIT: (Duration, Duration) = (Duration::from_millis(250), Duration::from_secs(2));
/// At the start, an audio server that is rearranging its devices gets this long.
const START_AGAIN_FOR: Duration = Duration::from_secs(2);
/// How long the devices may take to close before nobody waits for them any more.
const CLOSE_LIMIT: Duration = Duration::from_secs(5);
/// Whoever stops a recording waits this long for a microphone that is just being opened.
const STUCK: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Pause,
    Resume,
    Stop,
}

enum Command {
    Ask(Action, oneshot::Sender<io::Result<()>>),
    /// Ends the recording without saving it.
    Discard,
}

struct Report {
    snapshot: Snapshot,
    /// Why the recording is over although nobody stopped it.
    error: Option<io::Error>,
}

/// The daemon's side of the thread.
#[derive(Clone)]
pub(super) struct Worker {
    commands: Sender<Command>,
    report: watch::Receiver<Report>,
    opening: Opening,
    /// Nobody wants this recording any more. Said here too, because the thread may be stuck.
    given_up: Arc<watch::Sender<bool>>,
}

impl Worker {
    pub(super) fn start(recording: Recording, directory: SessionDir) -> io::Result<Self> {
        let (commands, inbox) = mpsc::channel();
        let mut snapshot = recording.snapshot();
        snapshot.phase = Phase::Starting;
        let (teller, report) = watch::channel(Report {
            snapshot,
            error: None,
        });
        let opening = recording.opening();
        let thread = Thread {
            recording,
            report: teller,
            directory,
            opened_at: 0,
            started: false,
            lost: None,
        };
        std::thread::Builder::new()
            .name("arca-recording".into())
            .spawn(move || thread.run(&inbox))?;
        Ok(Self {
            commands,
            report,
            opening,
            given_up: Arc::new(watch::Sender::new(false)),
        })
    }

    #[cfg(test)]
    pub(super) fn idle(recording: &Recording) -> Self {
        Self {
            commands: mpsc::channel().0,
            report: watch::channel(Report {
                snapshot: recording.snapshot(),
                error: None,
            })
            .1,
            opening: recording.opening(),
            given_up: Arc::new(watch::Sender::new(false)),
        }
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let mut snapshot = self.report.borrow().snapshot;
        if snapshot.phase == Phase::Recording && self.opening.in_progress() {
            snapshot.phase = Phase::Recovering;
        }
        snapshot
    }

    /// Waits until the microphone was heard. The error is `Interrupted` when the recording was
    /// given up in the meantime.
    pub(super) async fn started(&self) -> io::Result<()> {
        let mut report = self.report.clone();
        let mut given_up = self.given_up.subscribe();
        tokio::select! {
            biased;
            _ = given_up.wait_for(|given_up| *given_up) => Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Given up before the microphone was heard",
            )),
            told = report.wait_for(|report| {
                report.error.is_some() || report.snapshot.phase != Phase::Starting
            }) => match told {
                Ok(report) => report.error.as_ref().map_or(Ok(()), |error| Err(copy(error))),
                Err(_) => Err(unexpected_end()),
            },
        }
    }

    /// Waits until system audio joined.
    pub(super) async fn joined(&self) {
        let mut report = self.report.clone();
        let _ = report.wait_for(|report| report.snapshot.system_audio).await;
    }

    /// Waits for another phase or source. Returns false once the thread let go of its devices.
    pub(super) async fn changed(&mut self) -> bool {
        self.report.changed().await.is_ok()
    }

    /// Why the thread ended, or nothing when the recording was stopped.
    pub(super) fn interruption(&self) -> Option<io::Error> {
        let report = self.report.borrow();
        match &report.error {
            Some(error) => Some(copy(error)),
            None if report.snapshot.phase == Phase::Finished => None,
            None => Some(unexpected_end()),
        }
    }

    pub(super) async fn ask(&self, action: Action) -> io::Result<()> {
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(Command::Ask(action, reply))
            .map_err(|_| unexpected_end())?;
        answer.await.map_err(|_| unexpected_end())?
    }

    /// Stops the recording and saves it. A microphone that is stuck while it opens is left behind,
    /// and what is on disk is finished without it.
    pub(super) async fn finish(&self, directory: &SessionDir) -> io::Result<()> {
        let stopping = self.ask(Action::Stop);
        tokio::pin!(stopping);
        let limit = Instant::now() + CLOSE_LIMIT;
        loop {
            tokio::select! {
                stopped = &mut stopping => return stopped,
                () = tokio::time::sleep(STUCK) => {}
            }
            if self.opening.abandon() {
                return super::finish_on_disk(directory);
            }
            if Instant::now() >= limit {
                // It will find that nobody waits for the stop. This one makes it end all the same.
                let _ = self.commands.send(Command::Discard);
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "The microphone did not close in time",
                ));
            }
        }
    }

    /// Ends the recording without saving it, and returns when nothing more can be written.
    pub(super) async fn discard(&self) {
        self.given_up.send_replace(true);
        let _ = self.commands.send(Command::Discard);
        let limit = Instant::now() + CLOSE_LIMIT;
        while self.report.has_changed().is_ok() && !self.opening.abandon() && Instant::now() < limit
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

fn copy(error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), error.to_string())
}

fn unexpected_end() -> io::Error {
    io::Error::other("The recorder ended unexpectedly")
}

struct Thread {
    /// Dropped before the report, whose end tells the daemon that the devices are free.
    recording: Recording,
    report: watch::Sender<Report>,
    directory: SessionDir,
    opened_at: i64,
    /// The microphone was heard. Before that, a failure is a start that failed.
    started: bool,
    lost: Option<Lost>,
}

struct Lost {
    since: Instant,
    again: Instant,
    wait: Duration,
}

impl Thread {
    fn run(mut self, inbox: &Receiver<Command>) {
        self.opened_at = super::now();
        let mut result = self.recording.start(&self.directory);
        if let Err(error) = result {
            result = self.lose(error);
        }
        while result.is_ok() {
            match inbox.recv_timeout(POLL) {
                Ok(Command::Discard) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(Command::Ask(action, reply)) => {
                    if self.obey(action, reply) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            result = self.step();
            self.tell();
        }
        let error = result.err();
        self.report.send_modify(|report| report.error = error);
    }

    /// Writes what was heard, or opens a lost microphone again. An error ends the recording.
    fn step(&mut self) -> io::Result<()> {
        let result = match self.recording.snapshot().phase {
            Phase::Paused => return Ok(()),
            Phase::Failed => return Err(io::Error::other("The audio could not be saved")),
            _ if self.recording.is_open() => self.recording.poll().map(drop),
            _ if self
                .lost
                .as_ref()
                .is_some_and(|lost| Instant::now() < lost.again) =>
            {
                return Ok(());
            }
            _ => {
                if !self.started {
                    self.opened_at = super::now();
                }
                self.recording.resume()
            }
        };
        if let Err(error) = result {
            return self.lose(error);
        }
        if self.recording.snapshot().phase == Phase::Recording {
            if !self.started {
                self.started = true;
                if self.directory.mark_capture_started(self.opened_at).is_err() {
                    eprintln!("Could not persist recording start time");
                }
            }
            if let Some(lost) = self.lost.take() {
                let gap = lost.since.elapsed().as_millis();
                eprintln!("Arca recording: the microphone is back after {gap} ms");
            }
        }
        Ok(())
    }

    /// The microphone is gone, and what it delivered is saved. It is opened again for a while.
    fn lose(&mut self, error: io::Error) -> io::Result<()> {
        if self.recording.snapshot().phase == Phase::Failed {
            // The audio could not be saved. Its kind must not be taken for one of the microphone.
            return Err(io::Error::other(error));
        }
        let limit = match error.kind() {
            _ if self.started => REOPEN_FOR,
            io::ErrorKind::Other => START_AGAIN_FOR,
            // Missing, busy or denied. The person has to do something first.
            _ => Duration::ZERO,
        };
        let now = Instant::now();
        let first = self.lost.is_none();
        let lost = self.lost.get_or_insert(Lost {
            since: now,
            again: now,
            wait: REOPEN_WAIT.0,
        });
        if now.duration_since(lost.since) >= limit {
            return Err(error);
        }
        if first {
            eprintln!("Arca recording: no microphone ({error}), opening it again");
        }
        lost.again = now + lost.wait;
        lost.wait = (lost.wait * 2).min(REOPEN_WAIT.1);
        Ok(())
    }

    /// Returns true when the recording is over.
    fn obey(&mut self, action: Action, reply: oneshot::Sender<io::Result<()>>) -> bool {
        // Whoever asked gave up waiting and was told that it failed.
        if reply.is_closed() {
            return false;
        }
        let result = match action {
            Action::Pause | Action::Resume if !self.started => {
                Err(io::Error::other("The recording has not started yet"))
            }
            Action::Pause => self.pause(),
            Action::Resume => self.resume(),
            Action::Stop => self.stop(),
        };
        self.tell();
        let unheard = reply.send(result);
        if action == Action::Resume && matches!(unheard, Err(Ok(()))) {
            let _ = self.pause();
        }
        action == Action::Stop
    }

    fn pause(&mut self) -> io::Result<()> {
        self.lost = None;
        let mut paused = self.recording.pause();
        // Only the last packets are missing, and the rest is saved.
        if paused.is_err() && self.recording.snapshot().phase == Phase::Recovering {
            paused = self.recording.pause();
        }
        paused
    }

    fn resume(&mut self) -> io::Result<()> {
        match self.recording.snapshot().phase {
            // Without a microphone it stays paused, and the person can try again.
            Phase::Paused => {
                if let Err(error) = self.recording.resume() {
                    self.recording.pause()?;
                    return Err(error);
                }
                Ok(())
            }
            Phase::Recovering if !self.recording.is_open() => self.recording.resume(),
            _ => Ok(()),
        }
    }

    fn stop(&mut self) -> io::Result<()> {
        let mut stopped = self.recording.stop();
        // Only the last packets are missing. Stopping once more saves the rest.
        if stopped.is_err() && self.recording.snapshot().phase == Phase::Recovering {
            stopped = self.recording.stop();
        }
        stopped.map(drop)
    }

    fn tell(&mut self) {
        if let Some(issue) = self.recording.take_system_audio_issue() {
            eprintln!("Arca recording: no system audio ({issue})");
        }
        let mut next = self.recording.snapshot();
        if !self.started {
            next.phase = Phase::Starting;
        }
        // The elapsed time is there for whoever looks. Only a new phase or source is news.
        self.report.send_if_modified(|report| {
            let news = report.snapshot.phase != next.phase
                || report.snapshot.system_audio != next.system_audio;
            report.snapshot = next;
            news
        });
    }
}
