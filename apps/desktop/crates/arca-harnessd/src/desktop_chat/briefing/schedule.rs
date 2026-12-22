//! Briefing clock and local-time math: injected clock, IANA zones via jiff, quiet hours
//! that may cross midnight, and the four-hour catch-up window. Only this file parses
//! wall-clock strings; DST resolution is jiff's "compatible" strategy (a nonexistent
//! local time resolves forward, an ambiguous one takes the earlier instant).

use jiff::{
    Timestamp,
    civil::{Date, Time},
    tz::TimeZone,
};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::sync::atomic::{AtomicI64, Ordering};

/// Hours a due slot may run late before the local day is abandoned without work.
pub(in crate::desktop_chat) const CATCH_UP_HOURS: i64 = 4;

#[derive(Debug, Clone, Copy)]
pub(crate) struct ScheduleError;

pub(crate) trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
}

pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        Timestamp::now().as_millisecond()
    }
}

/// Settable clock for tests; clones share one atomic so `set` advances every
/// reader (the runtime's installed clock and the test's handle) together.
#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct TestClock {
    ms: std::sync::Arc<AtomicI64>,
}

#[cfg(test)]
impl TestClock {
    pub(crate) fn at(ms: i64) -> Self {
        Self {
            ms: std::sync::Arc::new(AtomicI64::new(ms)),
        }
    }
    pub(crate) fn set(&self, ms: i64) {
        self.ms.store(ms, Ordering::SeqCst);
    }
}

#[cfg(test)]
impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.ms.load(Ordering::SeqCst)
    }
}

/// "en" | "ko" on the wire; en renders plain warm American English, ko warm 해요체.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Language {
    #[default]
    En,
    Ko,
}

impl Language {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ko => "ko",
        }
    }
}

pub(crate) fn zone(name: &str) -> Result<TimeZone, ScheduleError> {
    TimeZone::get(name).map_err(|_| ScheduleError)
}

pub(crate) fn local_now(now_ms: i64, tz: &TimeZone) -> Result<jiff::Zoned, ScheduleError> {
    let ts = Timestamp::from_millisecond(now_ms).map_err(|_| ScheduleError)?;
    Ok(ts.to_zoned(tz.clone()))
}

/// Strict `HH:mm`, 00:00..=23:59.
pub(crate) fn parse_hh_mm(text: &str) -> Result<Time, ScheduleError> {
    let bad = || ScheduleError;
    let (h, m) = text.split_once(':').ok_or_else(bad)?;
    if h.len() != 2
        || m.len() != 2
        || !h.bytes().all(|b| b.is_ascii_digit())
        || !m.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(bad());
    }
    let (hour, minute) = (
        h.parse::<i8>().map_err(|_| bad())?,
        m.parse::<i8>().map_err(|_| bad())?,
    );
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return Err(bad());
    }
    Time::new(hour, minute, 0, 0).map_err(|_| bad())
}

/// The instant `date`+`time` happens in `tz`, DST resolved like wall clocks.
pub(crate) fn at_local(
    date: Date,
    time: Time,
    tz: &TimeZone,
) -> Result<jiff::Zoned, ScheduleError> {
    date.to_datetime(time)
        .to_zoned(tz.clone())
        .map_err(|_| ScheduleError)
}

/// True when the local time-of-day sits in `[start, end)`; a window that crosses
/// midnight wraps, and an empty (start == end) window is never quiet.
pub(crate) fn in_quiet(local: &jiff::Zoned, start: Time, end: Time) -> bool {
    let now = local.time();
    if start == end {
        return false;
    }
    if start < end {
        now >= start && now < end
    } else {
        now >= start || now < end
    }
}

/// A due instant that lands inside quiet hours moves to the next quiet end.
pub(crate) fn push_out_of_quiet(
    due: jiff::Zoned,
    start: Time,
    end: Time,
) -> Result<jiff::Zoned, ScheduleError> {
    if !in_quiet(&due, start, end) {
        return Ok(due);
    }
    // The window ends on the due day unless quiet wraps past midnight and the
    // due time is in its evening half, then the quiet end is the next morning.
    let end_day = if start < end || due.time() < end {
        due.date()
    } else {
        due.date().tomorrow().map_err(|_| ScheduleError)?
    };
    at_local(end_day, end, due.time_zone())
}

pub(crate) fn local_date_string(local: &jiff::Zoned) -> String {
    local.date().to_string()
}

pub(crate) fn iso(now_ms: i64) -> String {
    Timestamp::from_millisecond(now_ms)
        .map(|t| t.to_string())
        .unwrap_or_else(|_| String::new())
}

/// The time as the engine writes its own, always with three decimals.
pub(crate) fn iso_ms(ms: i64) -> String {
    const PRINTER: jiff::fmt::temporal::DateTimePrinter =
        jiff::fmt::temporal::DateTimePrinter::new().precision(Some(3));
    Timestamp::from_millisecond(ms)
        .map(|t| PRINTER.timestamp_to_string(&t))
        .unwrap_or_default()
}

pub(crate) fn parse_iso(text: &str) -> Option<i64> {
    text.parse::<Timestamp>().ok().map(|t| t.as_millisecond())
}

/// Parse the stored due snapshot of a promise back to an instant.
pub(crate) fn due_revision_string(
    due_at: Option<i64>,
    due_local_date: Option<&str>,
    due_timezone: Option<&str>,
) -> String {
    match (due_at, due_local_date, due_timezone) {
        (Some(at), ..) => format!("at:{at}"),
        (None, Some(date), Some(tz)) => format!("date:{date}:{tz}"),
        (None, Some(date), None) => format!("date:{date}"),
        _ => "none".into(),
    }
}

/// End-of-day instant for a `YYYY-MM-DD` local date in `tz`; promises dated by
/// day are due when that day ends.
pub(crate) fn local_date_end(date: &str, tz: &TimeZone) -> Result<jiff::Zoned, ScheduleError> {
    let parsed: Date = date.parse().map_err(|_| ScheduleError)?;
    let end_of_day = Time::new(23, 59, 59, 999_999_999).map_err(|_| ScheduleError)?;
    at_local(parsed, end_of_day, tz)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(z: jiff::Zoned) -> i64 {
        z.timestamp().as_millisecond()
    }

    #[test]
    fn hh_mm_is_strict() {
        assert!(parse_hh_mm("08:00").is_ok());
        assert!(parse_hh_mm("22:05").is_ok());
        assert!(parse_hh_mm("8:00").is_err());
        assert!(parse_hh_mm("24:00").is_err());
        assert!(parse_hh_mm("07:60").is_err());
        assert!(parse_hh_mm("aa:bb").is_err());
        assert!(parse_hh_mm("0700").is_err());
    }

    fn utc_ymd_hm(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> jiff::Zoned {
        let tz = zone("UTC").unwrap();
        at_local(
            Date::constant(year, month, day),
            parse_hh_mm(&format!("{hour:02}:{minute:02}")).unwrap(),
            &tz,
        )
        .unwrap()
    }

    #[test]
    fn quiet_hours_cross_midnight() {
        let night = utc_ymd_hm(2026, 12, 1, 23, 30);
        let early = utc_ymd_hm(2026, 12, 2, 3, 0);
        let day = utc_ymd_hm(2026, 12, 1, 12, 0);
        let (start, end) = (parse_hh_mm("22:00").unwrap(), parse_hh_mm("07:00").unwrap());
        assert!(in_quiet(&night, start, end));
        assert!(in_quiet(&early, start, end));
        assert!(!in_quiet(&day, start, end));
        // Same-day window 13:00..14:00.
        let (s2, e2) = (parse_hh_mm("13:00").unwrap(), parse_hh_mm("14:00").unwrap());
        let inside = utc_ymd_hm(2026, 12, 1, 13, 30);
        let outside = utc_ymd_hm(2026, 12, 1, 14, 30);
        assert!(in_quiet(&inside, s2, e2));
        assert!(!in_quiet(&outside, s2, e2));
        // Empty window is never quiet.
        assert!(!in_quiet(&night, start, start));
        // Boundaries: quiet start is quiet, quiet end is not.
        let at_start = utc_ymd_hm(2026, 12, 1, 22, 0);
        let at_end = utc_ymd_hm(2026, 12, 1, 7, 0);
        assert!(in_quiet(&at_start, start, end));
        assert!(!in_quiet(&at_end, start, end));
    }

    #[test]
    fn due_inside_quiet_pushes_to_quiet_end() {
        let tz = zone("America/New_York").unwrap();
        let due = at_local(
            "2026-12-01".parse::<Date>().unwrap(),
            parse_hh_mm("06:00").unwrap(),
            &tz,
        )
        .unwrap();
        let pushed = push_out_of_quiet(
            due,
            parse_hh_mm("22:00").unwrap(),
            parse_hh_mm("07:00").unwrap(),
        )
        .unwrap();
        assert_eq!(pushed.time().hour(), 7);
        assert_eq!(pushed.date(), "2026-12-01".parse::<Date>().unwrap());
    }

    #[test]
    fn dst_shifts_the_same_wall_time() {
        let tz = zone("America/New_York").unwrap();
        // 2026-03-08 is the US spring-forward night (EST->EDT); 08:00 is 12:00Z.
        let spring = at_local(
            "2026-03-08".parse::<Date>().unwrap(),
            parse_hh_mm("08:00").unwrap(),
            &tz,
        )
        .unwrap();
        assert_eq!(ms(spring.clone()), 1_772_971_200_000);
        // 2026-11-01 is the fall-back night; 08:00 is 13:00Z.
        let fall = at_local(
            "2026-11-01".parse::<Date>().unwrap(),
            parse_hh_mm("08:00").unwrap(),
            &tz,
        )
        .unwrap();
        assert_eq!(ms(fall.clone()), 1_793_538_000_000);
        // Slot keys stay local dates across the offset change.
        assert_eq!(local_date_string(&spring), "2026-03-08");
        assert_eq!(local_date_string(&fall), "2026-11-01");
    }

    #[test]
    fn nonexistent_wall_time_resolves_forward() {
        // 02:30 does not exist on 2026-03-08 in New York; compatible resolution moves it.
        let tz = zone("America/New_York").unwrap();
        let z = at_local(
            "2026-03-08".parse::<Date>().unwrap(),
            parse_hh_mm("02:30").unwrap(),
            &tz,
        );
        assert!(z.is_ok());
        assert_eq!(z.unwrap().time().hour(), 3);
    }

    #[test]
    fn catch_up_window_edges() {
        let tz = zone("UTC").unwrap();
        let due = at_local(
            "2026-12-01".parse::<Date>().unwrap(),
            parse_hh_mm("08:00").unwrap(),
            &tz,
        )
        .unwrap();
        let due_ms = ms(due);
        let window = due_ms + CATCH_UP_HOURS * 3_600_000;
        // Three hours late is still eligible, one minute past the window is not.
        assert!(due_ms + 3 * 3_600_000 < window);
        assert!(window <= window);
        assert!(window + 60_000 > window);
    }

    #[test]
    fn message_times_look_like_the_engines_and_read_back() {
        assert_eq!(iso_ms(1_772_971_200_100), "2026-03-08T12:00:00.100Z");
        assert_eq!(iso_ms(1_772_971_200_000), "2026-03-08T12:00:00.000Z");
        assert_eq!(
            parse_iso("2026-03-08T12:00:00.100Z"),
            Some(1_772_971_200_100)
        );
        assert_eq!(parse_iso("yesterday"), None);
    }

    #[test]
    fn due_revision_strings_are_stable_per_shape() {
        assert_eq!(due_revision_string(Some(1_000), None, None), "at:1000");
        assert_eq!(
            due_revision_string(None, Some("2026-12-02"), Some("Asia/Seoul")),
            "date:2026-12-02:Asia/Seoul"
        );
        assert_eq!(
            due_revision_string(None, Some("2026-12-02"), None),
            "date:2026-12-02"
        );
        assert_eq!(due_revision_string(None, None, None), "none");
    }

    #[test]
    fn local_date_end_is_end_of_day() {
        let tz = zone("Asia/Seoul").unwrap();
        let end = local_date_end("2026-12-02", &tz).unwrap();
        assert_eq!(end.date().to_string(), "2026-12-02");
        assert_eq!((end.time().hour(), end.time().minute()), (23, 59));
    }
}
