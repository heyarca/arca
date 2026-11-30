use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, UtcOffset};

/// One frontmost-app sample in `daylog/YYYY-MM-DD/timeline.jsonl`.
///
/// The JSON shape is the one Swift's `JSONEncoder` writes for
/// `DayLogTimelineEntry` (in
/// `apps/arca/Packages/ArcaVoiceKit/Sources/ArcaVoiceCore/DayLogSupport.swift`),
/// so both apps read the same files unchanged:
///
/// ```json
/// {"timestamp":817554630.5,"bundleId":"com.apple.Safari","appName":"Safari"}
/// ```
///
/// `timestamp` is seconds since 2001-01-01T00:00:00Z — Swift's default `Date`
/// encoding (`timeIntervalSinceReferenceDate`) — not a Unix timestamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DayLogTimelineEntry {
    pub timestamp: f64,
    #[serde(rename = "bundleId")]
    pub bundle_id: String,
    #[serde(rename = "appName")]
    pub app_name: String,
}

impl DayLogTimelineEntry {
    pub fn new(timestamp: f64, bundle_id: impl Into<String>, app_name: impl Into<String>) -> Self {
        Self {
            timestamp,
            bundle_id: bundle_id.into(),
            app_name: app_name.into(),
        }
    }
}

/// Unix seconds between 1970-01-01 and Swift's `Date` reference date
/// 2001-01-01T00:00:00Z.
pub const APPLE_REFERENCE_EPOCH_UNIX_SECONDS: i64 = 978_307_200;

pub fn unix_to_apple_seconds(unix_seconds: f64) -> f64 {
    unix_seconds - APPLE_REFERENCE_EPOCH_UNIX_SECONDS as f64
}

pub fn apple_to_unix_seconds(apple_seconds: f64) -> f64 {
    apple_seconds + APPLE_REFERENCE_EPOCH_UNIX_SECONDS as f64
}

pub fn system_time_to_apple_seconds(time: SystemTime) -> f64 {
    unix_to_apple_seconds(
        time.duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64(),
    )
}

pub fn apple_seconds_to_offset_datetime(apple_seconds: f64) -> Option<OffsetDateTime> {
    let unix_nanos = apple_to_unix_seconds(apple_seconds) * 1_000_000_000.0;
    OffsetDateTime::from_unix_timestamp_nanos(unix_nanos as i128).ok()
}

/// The calendar day `apple_seconds` falls on in `offset`, the way Swift picks
/// the day folder with `Calendar.current`.
pub fn day_for_apple_seconds(apple_seconds: f64, offset: UtcOffset) -> Option<time::Date> {
    Some(
        apple_seconds_to_offset_datetime(apple_seconds)?
            .to_offset(offset)
            .date(),
    )
}

#[cfg(test)]
mod tests {
    use time::{Date, Month, PrimitiveDateTime, Time};

    use super::*;

    fn utc(year: i32, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> OffsetDateTime {
        let date = Date::from_calendar_date(year, Month::try_from(month).unwrap(), day).unwrap();
        let time = Time::from_hms(hour, minute, second).unwrap();
        PrimitiveDateTime::new(date, time).assume_utc()
    }

    #[test]
    fn reference_epoch_matches_swift() {
        // Date(timeIntervalSinceReferenceDate: 0) == 2001-01-01T00:00:00Z.
        let epoch = apple_seconds_to_offset_datetime(0.0).unwrap();
        assert_eq!(epoch, utc(2001, 1, 1, 0, 0, 0));
        assert_eq!(
            unix_to_apple_seconds(APPLE_REFERENCE_EPOCH_UNIX_SECONDS as f64),
            0.0
        );
    }

    #[test]
    fn converts_apple_seconds_with_subsecond_precision() {
        let instant = apple_seconds_to_offset_datetime(817_554_630.5).unwrap();
        let expected = utc(2026, 11, 28, 10, 30, 30) + std::time::Duration::from_millis(500);
        assert_eq!(instant, expected);
    }

    #[test]
    fn day_follows_the_requested_offset() {
        // 2026-11-30T15:30Z is already 2026-12-01 00:30 in KST but still
        // 2026-11-30 10:30 in New York.
        let apple = unix_to_apple_seconds(1_796_052_600.0);
        let kst = day_for_apple_seconds(apple, UtcOffset::from_hms(9, 0, 0).unwrap()).unwrap();
        let est = day_for_apple_seconds(apple, UtcOffset::from_hms(-5, 0, 0).unwrap()).unwrap();
        assert_eq!(
            (kst.year(), u8::from(kst.month()), kst.day()),
            (2026, 12, 1)
        );
        assert_eq!(
            (est.year(), u8::from(est.month()), est.day()),
            (2026, 11, 30)
        );
    }
}
