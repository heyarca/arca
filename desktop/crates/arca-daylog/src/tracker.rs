use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use time::UtcOffset;

use crate::entry::{
    DayLogTimelineEntry, day_for_apple_seconds, system_time_to_apple_seconds,
};
use crate::error::DayLogError;
use crate::store::DayLogStore;
use crate::sync::lock;
use crate::timeline::should_append;

/// The Swift engine polls on a 30 s timer plus activation notifications; the
/// desktop port polls a single clock this often instead.
pub const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// How often the polling thread checks the stop flag while waiting.
const STOP_TICK: Duration = Duration::from_millis(100);

/// The frontmost app as the Swift engine reads it from
/// `NSWorkspace.shared.frontmostApplication`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmostApp {
    pub bundle_id: String,
    pub app_name: String,
}

/// The macOS API seam: production reads the real workspace, tests script a
/// fixture, so no test touches AppKit.
pub trait FrontmostSource: Send + Sync {
    fn frontmost(&self) -> Option<FrontmostApp>;
}

/// Wall clock plus local time zone. Day folders follow the local calendar day,
/// the way the Swift engine picks `dayDirectory(for:)`.
pub trait TimeContext: Send + Sync {
    fn now_apple_seconds(&self) -> f64;
    fn local_offset(&self) -> Result<UtcOffset, DayLogError>;
}

pub struct SystemTimeContext;

impl TimeContext for SystemTimeContext {
    fn now_apple_seconds(&self) -> f64 {
        system_time_to_apple_seconds(SystemTime::now())
    }

    fn local_offset(&self) -> Result<UtcOffset, DayLogError> {
        time::OffsetDateTime::now_local()
            .map(|now| now.offset())
            .map_err(|_| DayLogError::LocalTime)
    }
}

/// What one poll did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollOutcome {
    /// The frontmost app changed and a timeline line was appended.
    Recorded,
    /// No frontmost app, or the same app as the previous poll.
    Skipped,
}

#[derive(Default)]
struct TrackerState {
    last_bundle: Option<String>,
    last_error: Option<String>,
}

/// Polls the frontmost app, debounces by bundle identifier, and appends one
/// timeline line per switch. One `start()` runs its own thread until
/// [`TrackingHandle::stop`].
pub struct ActivityTracker {
    source: Arc<dyn FrontmostSource>,
    time: Arc<dyn TimeContext>,
    store: Arc<DayLogStore>,
    interval: Duration,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<TrackerState>>,
}

impl ActivityTracker {
    pub fn new(
        source: Arc<dyn FrontmostSource>,
        time: Arc<dyn TimeContext>,
        store: Arc<DayLogStore>,
    ) -> Self {
        Self {
            source,
            time,
            store,
            interval: POLL_INTERVAL,
            stop: Arc::new(AtomicBool::new(false)),
            state: Arc::new(Mutex::new(TrackerState::default())),
        }
    }

    /// Overrides the poll cadence; tests use a short interval.
    pub fn with_interval(mut self, interval: Duration) -> Self {
        self.interval = interval;
        self
    }

    /// The most recent poll failure for status reports; cleared on success.
    pub fn last_error(&self) -> Option<String> {
        lock(&self.state).last_error.clone()
    }

    fn set_last_error(&self, message: Option<String>) {
        lock(&self.state).last_error = message;
    }

    /// Seeds the debounce state from today's file, matching the Swift engine's
    /// `reloadToday`: a switch back to the app that was already frontmost
    /// before (re)start must not append a duplicate.
    fn seed_last_bundle(&self) -> Result<(), DayLogError> {
        let now_apple = self.time.now_apple_seconds();
        let offset = self.time.local_offset()?;
        let day =
            day_for_apple_seconds(now_apple, offset).ok_or(DayLogError::LocalTime)?;
        let entries = self.store.read_date(day)?;
        lock(&self.state).last_bundle = entries.last().map(|entry| entry.bundle_id.clone());
        Ok(())
    }

    /// One poll: read the frontmost app and append only when it changed.
    pub fn poll_once(&self) -> Result<PollOutcome, DayLogError> {
        let Some(app) = self.source.frontmost() else {
            return Ok(PollOutcome::Skipped);
        };
        let timestamp = self.time.now_apple_seconds();
        let offset = self.time.local_offset()?;
        let entry = DayLogTimelineEntry::new(
            timestamp,
            app.bundle_id.clone(),
            app.app_name.clone(),
        );
        {
            let mut state = lock(&self.state);
            if !should_append(state.last_bundle.as_ref(), &entry) {
                state.last_error = None;
                return Ok(PollOutcome::Skipped);
            }
            self.store.append(&entry, offset)?;
            state.last_bundle = Some(app.bundle_id);
            state.last_error = None;
        }
        Ok(PollOutcome::Recorded)
    }

    /// Reads today's tail and starts the polling thread.
    pub fn start(self) -> Result<TrackingHandle, DayLogError> {
        self.seed_last_bundle()?;
        let stop = Arc::clone(&self.stop);
        let state = Arc::clone(&self.state);
        Builder::new()
            .name("arca-daylog-activity".to_owned())
            .spawn(move || {
                let tick = self.interval.min(STOP_TICK);
                loop {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    match self.poll_once() {
                        Ok(_) => self.set_last_error(None),
                        Err(error) => self.set_last_error(Some(error.to_string())),
                    }
                    let deadline = Instant::now() + self.interval;
                    while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
                        std::thread::sleep(tick);
                    }
                }
            })
            .map(|thread| TrackingHandle {
                stop,
                thread: Some(thread),
                state,
            })
            .map_err(DayLogError::from)
    }
}

/// Owns a running polling thread. Dropping the handle asks the thread to stop;
/// `stop()` also waits for it to finish.
pub struct TrackingHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    state: Arc<Mutex<TrackerState>>,
}

impl TrackingHandle {
    pub fn stop(mut self) -> Result<(), DayLogError> {
        self.stop.store(true, Ordering::Release);
        match self.thread.take() {
            Some(thread) => thread
                .join()
                .map_err(|_| DayLogError::TrackingThreadFailed),
            None => Ok(()),
        }
    }

    /// The most recent poll failure from the running thread; cleared on the
    /// next successful poll.
    pub fn last_error(&self) -> Option<String> {
        lock(&self.state).last_error.clone()
    }
}

impl Drop for TrackingHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use time::UtcOffset;

    use super::*;

    fn app(bundle_id: &str) -> Option<FrontmostApp> {
        Some(FrontmostApp {
            bundle_id: bundle_id.to_owned(),
            app_name: bundle_id.to_owned(),
        })
    }

    /// Replays a scripted frontmost sequence, then repeats the final value so
    /// extra polls stay deterministic.
    struct FixtureSource {
        sequence: Mutex<VecDeque<Option<FrontmostApp>>>,
        current: Mutex<Option<FrontmostApp>>,
    }

    impl FixtureSource {
        fn new(sequence: Vec<Option<FrontmostApp>>) -> Self {
            let mut queue: VecDeque<Option<FrontmostApp>> = sequence.into();
            let current = queue.pop_front().unwrap_or(None);
            Self {
                sequence: Mutex::new(queue),
                current: Mutex::new(current),
            }
        }
    }

    impl FrontmostSource for FixtureSource {
        fn frontmost(&self) -> Option<FrontmostApp> {
            let mut queue = lock(&self.sequence);
            if let Some(next) = queue.pop_front() {
                *lock(&self.current) = next;
            }
            lock(&self.current).clone()
        }
    }

    /// Advances by `step` seconds on every call, in a fixed time zone.
    struct FixtureTime {
        seconds: Mutex<f64>,
        step: f64,
        offset: UtcOffset,
    }

    impl FixtureTime {
        fn new(base_apple_seconds: f64, step: f64) -> Self {
            Self {
                seconds: Mutex::new(base_apple_seconds),
                step,
                offset: UtcOffset::from_hms(9, 0, 0).unwrap(),
            }
        }
    }

    impl TimeContext for FixtureTime {
        fn now_apple_seconds(&self) -> f64 {
            let mut seconds = lock(&self.seconds);
            *seconds += self.step;
            *seconds
        }

        fn local_offset(&self) -> Result<UtcOffset, DayLogError> {
            Ok(self.offset)
        }
    }

    #[test]
    fn poll_records_only_when_the_frontmost_app_changes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DayLogStore::new(dir.path()));
        let source = FixtureSource::new(vec![app("a"), app("a"), app("b"), None, app("a")]);
        let time = FixtureTime::new(1_000.0, 300.0);
        let tracker = ActivityTracker::new(Arc::new(source), Arc::new(time), store);

        assert_eq!(tracker.poll_once().unwrap(), PollOutcome::Recorded);
        assert_eq!(tracker.poll_once().unwrap(), PollOutcome::Skipped);
        assert_eq!(tracker.poll_once().unwrap(), PollOutcome::Recorded);
        assert_eq!(tracker.poll_once().unwrap(), PollOutcome::Skipped);
        assert_eq!(tracker.poll_once().unwrap(), PollOutcome::Recorded);
    }

    #[tokio::test]
    async fn start_seeds_today_and_the_thread_debounces() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DayLogStore::new(dir.path()));
        let time = Arc::new(FixtureTime::new(0.0, 600.0));
        let offset = time.local_offset().unwrap();

        // First run: one switch a -> b, then the thread keeps seeing b.
        let first = ActivityTracker::new(
            Arc::new(FixtureSource::new(vec![app("a"), app("b"), app("b")])),
            Arc::clone(&time),
            Arc::clone(&store),
        )
        .with_interval(Duration::from_millis(1))
        .start()
        .unwrap();
        std::thread::sleep(Duration::from_millis(120));
        first.stop().unwrap();

        let day = day_for_apple_seconds(time.now_apple_seconds(), offset).unwrap();
        let entries = store.read_date(day).unwrap();
        assert_eq!(entries.len(), 2, "expected a and b only: {entries:?}");
        assert_eq!(entries[0].bundle_id, "a");
        assert_eq!(entries[1].bundle_id, "b");

        // Second run over the same file: seeding sees b, so a appends once and
        // the repeated a polls append nothing.
        let second = ActivityTracker::new(
            Arc::new(FixtureSource::new(vec![app("a"), app("a")])),
            Arc::clone(&time),
            Arc::clone(&store),
        )
        .with_interval(Duration::from_millis(1))
        .start()
        .unwrap();
        std::thread::sleep(Duration::from_millis(120));
        second.stop().unwrap();

        let entries = store.read_date(day).unwrap();
        assert_eq!(entries.len(), 3, "expected a, b, a: {entries:?}");
        assert_eq!(entries[2].bundle_id, "a");
    }
}
