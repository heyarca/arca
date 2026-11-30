use std::cmp::Ordering;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use time::UtcOffset;

use crate::entry::{DayLogTimelineEntry, apple_seconds_to_offset_datetime};

/// One entry can cover at most 30 minutes, the same cap the Swift
/// `DayLogTimeline.summaries` applies so an idle frontmost app cannot gain hours.
pub const MAX_SEGMENT_SECONDS: f64 = 30.0 * 60.0;

/// `DayLogTimeline.compressedStory` keeps the first 30 switches by default.
pub const DEFAULT_STORY_ITEMS: usize = 30;

/// The digest prompt lists at most 15 apps, as the Swift engine does.
pub const DIGEST_APP_LINES: usize = 15;

/// Per-app usage for one day, what the Swift `DayLogAppSummary` carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct DayLogAppSummary {
    pub bundle_id: String,
    pub app_name: String,
    pub seconds: f64,
    pub last_active_at: f64,
}

impl DayLogAppSummary {
    /// Swift's `minutes`: at least one minute, rounded to the nearest minute.
    pub fn minutes(&self) -> i64 {
        ((self.seconds / 60.0).round() as i64).max(1)
    }
}

/// The Swift debounce rule: an entry is appended only while the frontmost
/// bundle identifier differs from the previously recorded one.
pub fn should_append(last: Option<&DayLogTimelineEntry>, candidate: &DayLogTimelineEntry) -> bool {
    match last {
        Some(last) => last.bundle_id != candidate.bundle_id,
        None => true,
    }
}

struct Bucket {
    name: String,
    seconds: f64,
    last: f64,
}

/// Aggregates timeline entries into per-app usage, porting
/// `DayLogTimeline.summaries` from `DayLogSupport.swift`. Entries may arrive in
/// any order. Each entry covers the time until the next entry, capped at
/// [`MAX_SEGMENT_SECONDS`]; the final entry covers until `until_apple_seconds`
/// (callers pass "now"). An app's name follows its last entry.
///
/// Ordering matches Swift: most-used first, ties broken by app name.
pub fn summaries(
    entries: &[DayLogTimelineEntry],
    until_apple_seconds: f64,
) -> Vec<DayLogAppSummary> {
    let mut ordered: Vec<&DayLogTimelineEntry> = entries.iter().collect();
    ordered.sort_by(|a, b| {
        a.timestamp
            .partial_cmp(&b.timestamp)
            .unwrap_or(Ordering::Equal)
    });

    let mut buckets: HashMap<String, Bucket> = HashMap::new();
    for (index, entry) in ordered.iter().enumerate() {
        let next = match ordered.get(index + 1) {
            Some(next) => next.timestamp,
            None => until_apple_seconds,
        };
        let duration = (next - entry.timestamp).max(0.0).min(MAX_SEGMENT_SECONDS);
        let bucket = buckets.entry(entry.bundle_id.clone()).or_insert(Bucket {
            name: entry.app_name.clone(),
            seconds: 0.0,
            last: entry.timestamp,
        });
        bucket.name = entry.app_name.clone();
        bucket.seconds += duration;
        bucket.last = bucket.last.max(entry.timestamp);
    }

    let mut out: Vec<DayLogAppSummary> = buckets
        .into_iter()
        .map(|(bundle_id, bucket)| DayLogAppSummary {
            bundle_id,
            app_name: bucket.name,
            seconds: bucket.seconds,
            last_active_at: bucket.last,
        })
        .collect();
    out.sort_by(|a, b| {
        b.seconds
            .partial_cmp(&a.seconds)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.app_name.cmp(&b.app_name))
    });
    out
}

/// Ports `DayLogTimeline.compressedStory`: the first `max_items` app switches
/// rendered as `HH:mm Name -> HH:mm Name` in `offset`. An empty timeline reads
/// 타임라인 없음.
pub fn compressed_story(
    entries: &[DayLogTimelineEntry],
    max_items: usize,
    offset: UtcOffset,
) -> String {
    let mut ordered: Vec<&DayLogTimelineEntry> = entries.iter().collect();
    ordered.sort_by(|a, b| {
        a.timestamp
            .partial_cmp(&b.timestamp)
            .unwrap_or(Ordering::Equal)
    });
    if ordered.is_empty() {
        return "타임라인 없음".to_owned();
    }
    ordered
        .iter()
        .filter_map(|entry| {
            let time = apple_seconds_to_offset_datetime(entry.timestamp)?.to_offset(offset);
            Some(format!(
                "{:02}:{:02} {}",
                time.hour(),
                time.minute(),
                entry.app_name
            ))
        })
        .take(max_items)
        .collect::<Vec<String>>()
        .join(" -> ")
}

/// Ports the Swift engine's `digestTimelineMarkdown` without the SwiftData
/// queries: sessions and tasks arrive as plain titles from the caller. Empty
/// sections read - 없음, matching the Swift format.
pub fn timeline_markdown(
    entries: &[DayLogTimelineEntry],
    until_apple_seconds: f64,
    offset: UtcOffset,
    session_titles: &[String],
    task_titles: &[String],
) -> String {
    let app_lines = summaries(entries, until_apple_seconds)
        .iter()
        .take(DIGEST_APP_LINES)
        .map(|summary| format!("- {}: {}분", summary.app_name, summary.minutes()))
        .collect::<Vec<String>>()
        .join("\n");
    let story = compressed_story(entries, DEFAULT_STORY_ITEMS, offset);
    let session_lines = if session_titles.is_empty() {
        "- 없음".to_owned()
    } else {
        session_titles
            .iter()
            .map(|title| format!("- {title}"))
            .collect::<Vec<String>>()
            .join("\n")
    };
    let task_lines = if task_titles.is_empty() {
        "- 없음".to_owned()
    } else {
        task_titles
            .iter()
            .map(|title| format!("- {title}"))
            .collect::<Vec<String>>()
            .join("\n")
    };
    format!(
        "# 오늘의 로컬 타임라인\n\n\
        ## 앱별 사용 시간\n\
        {app_lines}\n\n\
        ## 앱 전환 흐름\n\
        {story}\n\n\
        ## 오늘의 회의/세션\n\
        {session_lines}\n\n\
        ## 오늘 생성/완료한 Todo\n\
        {task_lines}"
    )
}
