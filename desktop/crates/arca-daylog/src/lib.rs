//! Day Log: macOS app-usage tracking for the Arca Day screen.
//!
//! A Rust port of the Swift engines in
//! `apps/arca/ArcaVoice/Features/DayLog/DayLogEngine.swift` and
//! `apps/arca/Packages/ArcaVoiceKit/Sources/ArcaVoiceCore/DayLogSupport.swift`.
//! A polling thread reads the frontmost app from NSWorkspace, debounces by
//! bundle identifier, and appends one JSON line per app switch to
//! `{app_data_dir}/daylog/YYYY-MM-DD/timeline.jsonl` in the same JSON shape
//! the Swift app writes, so both apps read the same files. Summaries follow
//! `DayLogTimeline.summaries`, and the day digest calls the Anthropic Messages
//! API with the forced `write_day_digest` tool, exactly like
//! `DayDigestGenerator`. Screen snapshots, screen-lock/idle gating, Obsidian
//! export, and the auto-digest timer stay in the Swift app for now.

pub mod commands;
pub mod digest;
pub mod entry;
pub mod error;
pub mod store;
pub mod sync;
pub mod timeline;
pub mod tracker;

#[cfg(target_os = "macos")]
pub mod macos;

pub use commands::{
    DayLogState, DayLogStatus, daylog_generate_digest, daylog_read_date, daylog_start_tracking,
    daylog_start_tracking_with, daylog_status, daylog_stop_tracking, daylog_timeline_markdown,
};
pub use digest::{
    ANTHROPIC_MESSAGES_PATH, ANTHROPIC_VERSION, DEFAULT_ANTHROPIC_ORIGIN, DEFAULT_DIGEST_MODEL,
    DIGEST_PROMPT, DayDigest, DayDigestGenerator,
};
pub use entry::{
    APPLE_REFERENCE_EPOCH_UNIX_SECONDS, DayLogTimelineEntry, apple_seconds_to_offset_datetime,
    apple_to_unix_seconds, day_for_apple_seconds, system_time_to_apple_seconds,
    unix_to_apple_seconds,
};
pub use error::DayLogError;
pub use store::{DEFAULT_RETENTION_DAYS, DayLogStore, day_string, folder_date};
pub use timeline::{
    DayLogAppSummary, MAX_SEGMENT_SECONDS, compressed_story, should_append, summaries,
    timeline_markdown,
};
pub use tracker::{
    ActivityTracker, FrontmostApp, FrontmostSource, POLL_INTERVAL, PollOutcome, SystemTimeContext,
    TimeContext, TrackingHandle,
};
