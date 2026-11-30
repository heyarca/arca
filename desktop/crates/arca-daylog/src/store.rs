use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde_json::to_vec;
use time::{Date, Month, UtcOffset};

use crate::entry::{DayLogTimelineEntry, day_for_apple_seconds};
use crate::error::DayLogError;

/// Day folders older than this many days are removed on tracker start, matching
/// the Swift engine's `cleanupOldDayLogFolders`.
pub const DEFAULT_RETENTION_DAYS: i32 = 14;

/// The day folder label, Swift's `DayDigestGuard.dayString`: `YYYY-MM-DD`.
pub fn day_string(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

/// Parses a day folder name back into a date, Swift's `DayLogRoot.folderDate`.
pub fn folder_date(name: &str) -> Option<Date> {
    let mut parts = name.split('-');
    let (year, month, day) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(year), Some(month), Some(day), None) => (
            year.parse::<i32>().ok()?,
            month.parse::<u8>().ok()?,
            day.parse::<u8>().ok()?,
        ),
        _ => return None,
    };
    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}

/// Reads and appends `timeline.jsonl` files under
/// `{app_data_dir}/daylog/YYYY-MM-DD/timeline.jsonl`, the same layout the Swift
/// app writes under `~/Library/Application Support/ArcaVoice/daylog/`.
pub struct DayLogStore {
    daylog_root: PathBuf,
}

impl DayLogStore {
    pub fn new(app_data_dir: impl Into<PathBuf>) -> Self {
        Self {
            daylog_root: app_data_dir.into().join("daylog"),
        }
    }

    pub fn daylog_root(&self) -> &Path {
        &self.daylog_root
    }

    pub fn timeline_path(&self, date: Date) -> PathBuf {
        self.daylog_root
            .join(day_string(date))
            .join("timeline.jsonl")
    }

    /// Appends one entry, choosing the day folder from the entry timestamp in
    /// `offset`. The file stays append-only JSON Lines.
    pub fn append(
        &self,
        entry: &DayLogTimelineEntry,
        offset: UtcOffset,
    ) -> Result<PathBuf, DayLogError> {
        let day = day_for_apple_seconds(entry.timestamp, offset).ok_or(DayLogError::LocalTime)?;
        let path = self.timeline_path(day);
        self.append_on(day, entry)?;
        Ok(path)
    }

    /// Appends one entry to a specific day folder.
    pub fn append_on(&self, day: Date, entry: &DayLogTimelineEntry) -> Result<(), DayLogError> {
        let path = self.timeline_path(day);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut line = to_vec(entry)?;
        line.push(b'\n');
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        file.write_all(&line)?;
        Ok(())
    }

    /// Reads every entry recorded for `date`. A missing file is an empty day;
    /// undecodable files and lines are skipped, matching the Swift reader.
    pub fn read_date(&self, date: Date) -> Result<Vec<DayLogTimelineEntry>, DayLogError> {
        let bytes = match fs::read(self.timeline_path(date)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return Ok(Vec::new());
        };
        let mut entries = Vec::new();
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<DayLogTimelineEntry>(line) {
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    /// Removes day folders older than `keep_days` behind `today`, returning the
    /// removed folder names. A missing daylog root means nothing to clean.
    pub fn cleanup_old_days(
        &self,
        today: Date,
        keep_days: i32,
    ) -> Result<Vec<String>, DayLogError> {
        let mut removed = Vec::new();
        let Ok(read_dir) = fs::read_dir(&self.daylog_root) else {
            return Ok(removed);
        };
        for item in read_dir {
            let item = item?;
            if !item.file_type()?.is_dir() {
                continue;
            }
            let name = item.file_name().to_string_lossy().to_string();
            let Some(date) = folder_date(&name) else {
                continue;
            };
            if today.to_julian_day() - date.to_julian_day() >= keep_days {
                fs::remove_dir_all(item.path())?;
                removed.push(name);
            }
        }
        removed.sort();
        Ok(removed)
    }
}
