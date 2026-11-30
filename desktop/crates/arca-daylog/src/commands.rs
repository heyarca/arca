use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use time::Date;

use crate::digest::{
    DEFAULT_ANTHROPIC_ORIGIN, DEFAULT_DIGEST_MODEL, DayDigest, DayDigestGenerator,
};
use crate::entry::{DayLogTimelineEntry, day_for_apple_seconds, system_time_to_apple_seconds};
use crate::error::DayLogError;
use crate::store::{DayLogStore, folder_date};
use crate::sync::lock;
use crate::timeline::timeline_markdown;
use crate::tracker::{ActivityTracker, SystemTimeContext, TimeContext, TrackingHandle};

/// Whether the app-usage poller is running, plus the most recent poll failure
/// for status display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct DayLogStatus {
    pub tracking: bool,
    pub last_error: Option<String>,
}

/// The IPC-facing state the parent shell keeps in `tauri::State`. The digest
/// generator is built once on first use; the key still rides on every request.
pub struct DayLogState {
    store: Arc<DayLogStore>,
    tracker: Mutex<Option<TrackingHandle>>,
    generator: OnceLock<DayDigestGenerator>,
    generator_origin: String,
}

impl DayLogState {
    pub fn new(app_data_dir: impl Into<PathBuf>) -> Self {
        Self::with_generator_origin(app_data_dir, DEFAULT_ANTHROPIC_ORIGIN)
    }

    /// An explicit digest endpoint origin; tests point this at a mock server.
    /// An invalid origin surfaces on the first digest call, not here.
    pub fn with_generator_origin(app_data_dir: impl Into<PathBuf>, origin: &str) -> Self {
        Self {
            store: Arc::new(DayLogStore::new(app_data_dir)),
            tracker: Mutex::new(None),
            generator: OnceLock::new(),
            generator_origin: origin.to_owned(),
        }
    }

    pub fn store(&self) -> &Arc<DayLogStore> {
        &self.store
    }

    fn generator(&self) -> Result<DayDigestGenerator, DayLogError> {
        if let Some(generator) = self.generator.get() {
            return Ok(generator.clone());
        }
        let generator = DayDigestGenerator::new(&self.generator_origin)?;
        let _ = self.generator.set(generator.clone());
        Ok(generator)
    }
}

/// The macOS production tracker: the real workspace frontmost app and the
/// system clock, at the shared [`crate::tracker::POLL_INTERVAL`].
#[cfg(target_os = "macos")]
fn default_tracker(store: &Arc<DayLogStore>) -> Result<ActivityTracker, DayLogError> {
    use crate::macos::WorkspaceFrontmostSource;

    Ok(ActivityTracker::new(
        Arc::new(WorkspaceFrontmostSource),
        Arc::new(SystemTimeContext),
        Arc::clone(store),
    ))
}

#[cfg(not(target_os = "macos"))]
fn default_tracker(_: &Arc<DayLogStore>) -> Result<ActivityTracker, DayLogError> {
    Err(DayLogError::UnsupportedPlatform)
}

/// Reports whether the app-usage poller runs.
pub fn daylog_status(state: &DayLogState) -> DayLogStatus {
    let tracker = lock(&state.tracker);
    DayLogStatus {
        tracking: tracker.is_some(),
        last_error: tracker.as_ref().and_then(|handle| handle.last_error()),
    }
}

/// Starts app-usage tracking with the production source. Idempotent refusal:
/// starting twice returns [`DayLogError::AlreadyTracking`].
pub fn daylog_start_tracking(state: &DayLogState) -> Result<(), DayLogError> {
    let tracker = default_tracker(&state.store)?;
    daylog_start_tracking_with(state, tracker)
}

/// Starts app-usage tracking with an injected source, so tests and hosts can
/// supply their own [`ActivityTracker`].
pub fn daylog_start_tracking_with(
    state: &DayLogState,
    tracker: ActivityTracker,
) -> Result<(), DayLogError> {
    let mut slot = lock(&state.tracker);
    if slot.is_some() {
        return Err(DayLogError::AlreadyTracking);
    }
    *slot = Some(tracker.start()?);
    Ok(())
}

/// Stops app-usage tracking and waits for the polling thread. Returns whether
/// a tracker was running.
pub fn daylog_stop_tracking(state: &DayLogState) -> Result<bool, DayLogError> {
    let slot = lock(&state.tracker).take();
    match slot {
        Some(handle) => {
            handle.stop()?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Reads every timeline entry for `date` (a `YYYY-MM-DD` folder name); `None`
/// reads today in the local time zone.
pub fn daylog_read_date(
    state: &DayLogState,
    date: Option<&str>,
) -> Result<Vec<DayLogTimelineEntry>, DayLogError> {
    let day = match date {
        Some(date) => folder_date(date).ok_or_else(|| DayLogError::InvalidDate {
            input: date.to_owned(),
        })?,
        None => today()?,
    };
    state.store.read_date(day)
}

/// Builds the digest timeline markdown from today's entries with the Swift
/// format. Session and task titles stay empty here; the host fills them once
/// it can read its own stores.
pub fn daylog_timeline_markdown(state: &DayLogState) -> Result<String, DayLogError> {
    let entries = daylog_read_date(state, None)?;
    let time = SystemTimeContext;
    let offset = time.local_offset()?;
    Ok(timeline_markdown(
        &entries,
        time.now_apple_seconds(),
        offset,
        &[],
        &[],
    ))
}

/// Generates today's digest through the Anthropic Messages API. `model` falls
/// back to [`DEFAULT_DIGEST_MODEL`], matching the Swift engine.
pub async fn daylog_generate_digest(
    state: &DayLogState,
    api_key: &str,
    model: Option<&str>,
) -> Result<DayDigest, DayLogError> {
    let timeline = daylog_timeline_markdown(state)?;
    let generator = state.generator()?;
    generator
        .generate(api_key, model.unwrap_or(DEFAULT_DIGEST_MODEL), &timeline)
        .await
}

/// Today's calendar day in the local time zone.
pub(crate) fn today() -> Result<Date, DayLogError> {
    let time = SystemTimeContext;
    let now_apple = system_time_to_apple_seconds(SystemTime::now());
    let offset = time.local_offset()?;
    day_for_apple_seconds(now_apple, offset).ok_or(DayLogError::LocalTime)
}
