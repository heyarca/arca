//! Clock abstraction. The service reads time only through `Clock`, and tests advance a
//! `TestClock` instead of sleeping. Stored timestamps are RFC 3339 strings in UTC.

use std::sync::Mutex;
use std::sync::MutexGuard;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> OffsetDateTime;
}

#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
}

#[derive(Debug)]
pub struct TestClock {
    current: Mutex<OffsetDateTime>,
}

impl TestClock {
    pub fn new(start: OffsetDateTime) -> Self {
        Self {
            current: Mutex::new(start),
        }
    }

    pub fn advance(&self, by: time::Duration) {
        *self.guard() += by;
    }

    fn guard(&self) -> MutexGuard<'_, OffsetDateTime> {
        match self.current.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl Clock for TestClock {
    fn now(&self) -> OffsetDateTime {
        *self.guard()
    }
}

pub fn format_timestamp(at: OffsetDateTime) -> Result<String, time::error::Format> {
    at.format(&Rfc3339)
}

pub fn parse_timestamp(raw: &str) -> Result<OffsetDateTime, time::error::Parse> {
    OffsetDateTime::parse(raw, &Rfc3339)
}
