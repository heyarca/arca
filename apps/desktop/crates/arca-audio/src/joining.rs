//! System audio that joins a running microphone recording.
//!
//! The source lives on its own thread. Opening it can wait for a consent prompt, and reading it asks
//! the audio server about the route. The recording only takes what was already delivered, so a slow,
//! blocked or missing source cannot delay it, block it or end it.

use crate::pcm::SAMPLE_RATE;
use crate::source::{CaptureGate, PcmPacket, SourceEvent, SystemAudioSource};
use std::io;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Several seconds at one stretch per read. When the recorder falls further behind, only system
/// audio is lost, and silence takes its place.
const QUEUE_STRETCHES: usize = 512;
/// Packets in one stretch, so a source that never runs dry still hands them over.
const STRETCH_PACKETS: usize = 1024;

#[derive(Clone, Copy)]
pub(crate) struct Timing {
    /// Pause between two reads.
    read: Duration,
    /// Audio that returns after this long has lost its place and is lined up again.
    gap: Duration,
    /// An open source that delivers nothing for this long is opened again.
    pub(crate) stall: Duration,
    /// Waits before opening it again, doubling from the first to the second.
    retry: (Duration, Duration),
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            read: Duration::from_millis(20),
            gap: Duration::from_millis(500),
            stall: Duration::from_secs(2),
            retry: (Duration::from_millis(250), Duration::from_secs(15)),
        }
    }
}

#[cfg(test)]
impl Timing {
    /// Short enough for a test to wait out.
    pub(crate) fn quick() -> Self {
        Self {
            read: Duration::from_millis(1),
            gap: Duration::from_millis(50),
            stall: Duration::from_millis(100),
            retry: (Duration::from_millis(5), Duration::from_millis(20)),
        }
    }
}

/// Everything a source had ready at one moment.
pub(crate) struct Stretch {
    /// Audio is missing before it, so it does not continue the stretch before it.
    pub(crate) gap: bool,
    pub(crate) captured: Option<Duration>,
    pub(crate) packets: Vec<PcmPacket>,
}

impl Stretch {
    /// Its length at the rate recordings are kept in.
    pub(crate) fn frames(&self) -> u64 {
        self.packets
            .iter()
            .map(|packet| {
                let frames = packet.samples.len() as u64 / u64::from(packet.channels.max(1));
                frames * u64::from(SAMPLE_RATE) / u64::from(packet.sample_rate.max(1))
            })
            .sum()
    }

    pub(crate) fn is_silent(&self) -> bool {
        self.packets.iter().all(PcmPacket::is_silent)
    }
}

#[derive(Default)]
struct State {
    /// Counts the requests, so stopping and starting again always opens the source again.
    request: u64,
    wanted: bool,
    dropped: bool,
    delivering: bool,
    /// Since when the source is being opened. It has some time before it counts as missing.
    opening: Option<Instant>,
    issue: Option<io::Error>,
}

impl State {
    fn wants(&self, request: u64) -> bool {
        self.wanted && self.request == request
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn edit(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state());
        self.changed.notify_all();
    }

    /// The next request for the source, or nothing when the recording is gone.
    fn next_request(&self) -> Option<u64> {
        let state = self
            .changed
            .wait_while(self.state(), |state| !state.wanted && !state.dropped)
            .unwrap_or_else(PoisonError::into_inner);
        (!state.dropped).then_some(state.request)
    }

    /// Waits out `limit`, or less when the request is over.
    fn rest(&self, request: u64, limit: Duration) {
        let _ = self
            .changed
            .wait_timeout_while(self.state(), limit, |state| state.wants(request));
    }
}

pub(crate) struct JoiningAudio {
    shared: Arc<Shared>,
    stretches: Receiver<Stretch>,
    /// How long opening may take before the source counts as missing.
    patience: Duration,
}

impl JoiningAudio {
    pub(crate) fn new(source: Box<dyn SystemAudioSource>, timing: Timing) -> Self {
        let shared = Arc::new(Shared::default());
        let (sender, stretches) = mpsc::sync_channel(QUEUE_STRETCHES);
        let worker = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("arca-system-audio".into())
            .spawn(move || run(source, &worker, &sender, timing));
        if let Err(error) = spawned {
            shared.edit(|state| state.issue = Some(error));
        }
        Self {
            shared,
            stretches,
            patience: timing.stall,
        }
    }

    /// Asks for system audio and returns at once. What was delivered earlier belongs to audio that
    /// is already saved.
    pub(crate) fn start(&mut self) {
        self.read();
        self.shared.edit(|state| {
            if !state.wanted {
                state.wanted = true;
                state.request += 1;
                state.opening = Some(Instant::now());
            }
        });
    }

    /// Lets go of the source and returns at once, even while opening it is stuck.
    pub(crate) fn stop(&mut self) {
        self.shared.edit(|state| state.wanted = false);
    }

    pub(crate) fn read(&mut self) -> Vec<Stretch> {
        self.stretches.try_iter().take(QUEUE_STRETCHES).collect()
    }

    /// Whether audio is arriving. A pause keeps the last answer, and so does opening it again soon.
    pub(crate) fn delivering(&self) -> bool {
        let state = self.shared.state();
        state.delivering
            && state
                .opening
                .is_none_or(|since| !state.wanted || since.elapsed() < self.patience)
    }

    /// Why system audio is missing, once per reason.
    pub(crate) fn take_issue(&self) -> Option<io::Error> {
        self.shared.state().issue.take()
    }
}

impl Drop for JoiningAudio {
    fn drop(&mut self) {
        self.shared.edit(|state| {
            state.wanted = false;
            state.dropped = true;
        });
    }
}

fn run(
    mut source: Box<dyn SystemAudioSource>,
    shared: &Shared,
    stretches: &SyncSender<Stretch>,
    timing: Timing,
) {
    /// A source that panics takes only its own thread with it.
    struct Gone<'a>(&'a Shared);
    impl Drop for Gone<'_> {
        fn drop(&mut self) {
            self.0.edit(|state| state.delivering = false);
        }
    }
    let _gone = Gone(shared);
    let mut wait = timing.retry.0;
    let mut reported = None;
    while let Some(request) = shared.next_request() {
        let mut delivered = false;
        let result = capture(
            source.as_mut(),
            shared,
            request,
            stretches,
            timing,
            &mut delivered,
        );
        source.stop();
        if delivered {
            wait = timing.retry.0;
        }
        if delivered && source.audible() {
            reported = None;
        }
        let Err(error) = result else { continue };
        let reason = error.to_string();
        let missing = !delivered || error.kind() == io::ErrorKind::TimedOut;
        shared.edit(|state| {
            if missing {
                state.delivering = false;
            } else {
                // Another output, for example. It gets a moment to come back.
                state.opening = Some(Instant::now());
            }
            if reported.as_ref() != Some(&reason) {
                state.issue = Some(error);
            }
        });
        reported = Some(reason);
        shared.rest(request, wait);
        wait = (wait * 2).min(timing.retry.1);
    }
}

/// Opens the source and hands its audio on until it fails or is no longer wanted.
fn capture(
    source: &mut dyn SystemAudioSource,
    shared: &Shared,
    request: u64,
    stretches: &SyncSender<Stretch>,
    timing: Timing,
    delivered: &mut bool,
) -> io::Result<()> {
    let gate = CaptureGate::default();
    source.prepare(gate.clone())?;
    source.start()?;
    gate.open();
    let mut gap = true;
    let mut heard = Instant::now();
    while shared.state().wants(request) {
        let mut stretch = Stretch {
            gap,
            packets: Vec::new(),
            captured: None,
        };
        let ready = drain(source, &mut stretch);
        if !stretch.packets.is_empty() {
            stretch.gap |= heard.elapsed() >= timing.gap;
            heard = Instant::now();
            // The next stretch continues this one only when the recorder has room for it.
            gap = stretches.try_send(stretch).is_err();
            *delivered |= !gap;
            let delivering = *delivered && source.audible();
            let mut state = shared.state();
            if state.wants(request) {
                state.delivering = delivering;
                state.opening = None;
            }
        }
        ready?;
        if heard.elapsed() >= timing.stall {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "System audio stopped delivering frames",
            ));
        }
        shared.rest(request, timing.read);
    }
    gate.close();
    Ok(())
}

/// Takes what is ready now. An error comes after the packets before it.
fn drain(source: &mut dyn SystemAudioSource, stretch: &mut Stretch) -> io::Result<()> {
    while stretch.packets.len() < STRETCH_PACKETS {
        match source.try_read()? {
            Some(SourceEvent::Pcm(packet)) if packet.samples.is_empty() => break,
            Some(SourceEvent::Pcm(packet)) => {
                if stretch.packets.is_empty() {
                    stretch.captured = source.capture_time();
                }
                stretch.packets.push(packet);
            }
            Some(SourceEvent::DeviceChanged) => {
                return Err(io::Error::other("System audio moved to another output"));
            }
            None => break,
        }
    }
    Ok(())
}
