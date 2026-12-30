//! One reviewed calendar event on this Mac.
//!
//! The shell lists the writable calendars (`GET /v3/chat/calendars`), grants
//! Full Calendar Access only when the person asks (`POST /v3/chat/calendar-access`),
//! and writes only a confirmed draft (`POST /v3/chat/calendar-events`). Every
//! request carries an idempotency key. The claim is recorded before the write:
//! a replayed key answers with the recorded event, a replayed key with an edited
//! draft fails closed, and a key whose reply was lost is rechecked read-only for
//! the marker - never written a second time on its own. A claim also carries
//! the promise it came from: while it is unconfirmed, or once it saved this
//! same draft, a new key for that promise replays it instead of writing, and
//! the form reads it back (`GET /v3/chat/calendar-events/claim`). A chat draft
//! without a promise replays an unconfirmed claim for the identical draft.
//! Only the person releases an unconfirmed claim (`POST .../release`), after
//! one more read-only recheck finds nothing. The provider is the
//! precompiled `arca-calendar-helper` beside this daemon; writes refuse without
//! Full Calendar Access, when the chosen calendar is gone, or outside macOS.
//! The event is the title plus its times; no attendees, no notes.
use super::*;
use jiff::tz::TimeZone;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A calendar the daemon may write into.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CalendarSummary {
    pub id: String,
    pub title: String,
}

/// How the Mac answers about Calendar access. `fullAccess` is the only state
/// that lists calendars or writes; read access is never treated as consent.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Authorization {
    FullAccess,
    WriteOnly,
    Denied,
    Restricted,
    NotDetermined,
}

impl Authorization {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "fullAccess" => Self::FullAccess,
            "writeOnly" => Self::WriteOnly,
            "denied" => Self::Denied,
            "restricted" => Self::Restricted,
            "notDetermined" => Self::NotDetermined,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::FullAccess => "fullAccess",
            Self::WriteOnly => "writeOnly",
            Self::Denied => "denied",
            Self::Restricted => "restricted",
            Self::NotDetermined => "notDetermined",
        }
    }
}

/// A confirmed draft from the shell. `date` is `YYYY-MM-DD` and `start_time`/
/// `end_time` are wall-clock `HH:MM` in `time_zone`; both times are absent
/// when `all_day` is set. `subject` names what the event is for (a promise),
/// so a reopened form cannot write the same item under a fresh key.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateRequest {
    pub idempotency_key: String,
    #[serde(default)]
    pub subject: Option<String>,
    pub calendar_id: String,
    pub title: String,
    pub date: String,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
    pub all_day: bool,
    pub time_zone: String,
}

/// The provider's answer for one confirmed draft.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Written {
    /// "created" after a fresh save, "adopted" when the marker matched an
    /// event a lost reply already saved.
    pub outcome: &'static str,
    pub event_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProviderError {
    /// The Mac has not granted Full Calendar Access.
    NeedsAuth,
    /// The chosen calendar is gone or stopped accepting writes.
    MissingCalendar,
    /// The draft did not pass the provider's own checks.
    BadRequest,
    /// The helper is not beside the daemon, or one call failed.
    Unavailable,
    /// The helper may have written the event, but lost the reply.
    Unconfirmed,
    /// Calendar writes need macOS.
    Unsupported,
}

/// What one provider call may write: the resolved draft, keyed by the marker.
#[derive(Debug)]
pub(crate) struct WriteDraft {
    pub key: String,
    pub calendar_id: String,
    pub title: String,
    /// The civil `YYYY-MM-DD`: an all-day event floats on this day in the
    /// Mac's own calendar, without a time zone.
    pub date: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub all_day: bool,
    pub time_zone: String,
}

pub(crate) trait CalendarProvider: Send + Sync {
    /// The access state and, under `fullAccess`, the writable calendars.
    fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)>;
    /// Ask the person for Full Calendar Access; only ever started by them.
    fn request_access(&self) -> ProviderResult<Authorization>;
    /// Saves the draft, or adopts the event an earlier attempt with the same
    /// marker already saved. One marker never becomes two events.
    fn write(&self, draft: &WriteDraft) -> ProviderResult<Written>;
    /// Read-only marker search for an uncertain outcome. Never writes.
    fn find(&self, draft: &WriteDraft) -> ProviderResult<Option<String>>;
}

/// The event's marker URL, how a retried key finds the event a lost reply
/// already saved. The key is validated to plain URL-safe characters.
fn marker(key: &str) -> String {
    format!("arca-draft://{key}")
}

const MAX_TITLE: usize = 200;
const MAX_ZONE: usize = 64;
const MAX_CALENDAR_ID: usize = 256;
const MAX_SUBJECT: usize = 512;

/// Why a request never reached the provider. The route turns every case into
/// a 400 so the shell can ask for the missing choice again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrepareError {
    Key,
    Subject,
    Calendar,
    Title,
    Date,
    Zone,
    Times,
    AmbiguousTime,
    Order,
}

/// `HH:MM`, both parts two digits. No other shape is accepted, so the review
/// stays the same on every platform.
fn parse_hm(value: &str) -> Option<(i8, i8)> {
    let (hour, minute) = value.split_once(':')?;
    if hour.len() != 2
        || minute.len() != 2
        || !hour.bytes().all(|byte| byte.is_ascii_digit())
        || !minute.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let (hour, minute): (i8, i8) = (hour.parse().ok()?, minute.parse().ok()?);
    if hour > 23 || minute > 59 {
        return None;
    }
    Some((hour, minute))
}

fn trimmed(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// Turns the request into a resolved draft: every missing or ambiguous field
/// stops here, so the provider only ever sees a complete event.
fn prepare(request: &CreateRequest) -> Prepared<WriteDraft> {
    let key = request.idempotency_key.trim();
    let key_ok = (8..=128).contains(&key.chars().count())
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !key_ok {
        return Err(PrepareError::Key);
    }
    if let Some(subject) = &request.subject
        && (subject.trim().is_empty() || subject.chars().count() > MAX_SUBJECT)
    {
        return Err(PrepareError::Subject);
    }
    let calendar_id = request.calendar_id.trim();
    if calendar_id.is_empty() || calendar_id.chars().count() > MAX_CALENDAR_ID {
        return Err(PrepareError::Calendar);
    }
    let title = request.title.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE {
        return Err(PrepareError::Title);
    }
    let date: jiff::civil::Date = request
        .date
        .trim()
        .parse()
        .map_err(|_| PrepareError::Date)?;
    let zone_name = request.time_zone.trim();
    if zone_name.chars().count() > MAX_ZONE {
        return Err(PrepareError::Zone);
    }
    let zone = TimeZone::get(zone_name).map_err(|_| PrepareError::Zone)?;
    let (start_ms, end_ms) = if request.all_day {
        if trimmed(&request.start_time).is_some() || trimmed(&request.end_time).is_some() {
            return Err(PrepareError::Times);
        }
        let start = date
            .to_zoned(zone.clone())
            .map_err(|_| PrepareError::Times)?;
        // All-day spans local midnight to local midnight, which is not always 24h.
        let end = date
            .tomorrow()
            .map_err(|_| PrepareError::Date)?
            .to_zoned(zone)
            .map_err(|_| PrepareError::Times)?;
        if start.date() != date || end <= start {
            return Err(PrepareError::AmbiguousTime);
        }
        (
            start.timestamp().as_millisecond(),
            end.timestamp().as_millisecond(),
        )
    } else {
        let (Some(start_text), Some(end_text)) =
            (trimmed(&request.start_time), trimmed(&request.end_time))
        else {
            return Err(PrepareError::Times);
        };
        let (Some((start_hour, start_minute)), Some((end_hour, end_minute))) =
            (parse_hm(start_text), parse_hm(end_text))
        else {
            return Err(PrepareError::Times);
        };
        let resolve = |hour, minute| {
            let time =
                jiff::civil::Time::new(hour, minute, 0, 0).map_err(|_| PrepareError::Times)?;
            zone.to_ambiguous_zoned(date.to_datetime(time))
                .unambiguous()
                .map_err(|_| PrepareError::AmbiguousTime)
        };
        let start = resolve(start_hour, start_minute)?;
        let end = resolve(end_hour, end_minute)?;
        if end <= start {
            return Err(PrepareError::Order);
        }
        (
            start.timestamp().as_millisecond(),
            end.timestamp().as_millisecond(),
        )
    };
    Ok(WriteDraft {
        key: key.to_owned(),
        calendar_id: calendar_id.to_owned(),
        title: title.to_owned(),
        date: date.to_string(),
        start_ms,
        end_ms,
        all_day: request.all_day,
        time_zone: zone_name.to_owned(),
    })
}

/// The exact approved draft, hashed once: a replayed key carrying anything
/// else fails closed instead of writing a different event.
fn fingerprint(draft: &WriteDraft) -> String {
    let canonical = json!({
        "calendarId": draft.calendar_id,
        "title": draft.title,
        "startMs": draft.start_ms,
        "endMs": draft.end_ms,
        "allDay": draft.all_day,
        "timeZone": draft.time_zone,
    });
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&canonical).unwrap_or_default())
    )
}

/// The confirmed writes this profile has made, kept whole in one small file so
/// a replayed key answers even after a restart. A confirmed claim keeps only
/// the state, the fingerprint, its subject and where the event went; the
/// draft itself stays only while the outcome is unknown, so a reopened form
/// can show it again.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct LedgerEntry {
    /// "pending" (a claim whose outcome is unknown) or "created" (confirmed).
    status: String,
    fingerprint: String,
    event_id: Option<String>,
    calendar_id: String,
    written_at: i64,
    subject: Option<String>,
    request: Option<CreateRequest>,
}

fn ledger_load(path: &Path) -> ProviderResult<HashMap<String, LedgerEntry>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| ProviderError::Unavailable),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(_) => Err(ProviderError::Unavailable),
    }
}

fn ledger_edit(path: &Path, key: &str, entry: Option<LedgerEntry>) -> ProviderResult<()> {
    use std::io::Write as _;
    let mut book = ledger_load(path)?;
    match entry {
        Some(entry) => {
            book.insert(key.to_owned(), entry);
        }
        None => {
            book.remove(key);
        }
    }
    let bytes = serde_json::to_vec(&book).map_err(|_| ProviderError::Unavailable)?;
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)?;
        if let Some(parent) = path.parent() {
            std::fs::File::open(parent)?.sync_all()?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|_| ProviderError::Unavailable)
}

/// The precompiled helper beside this daemon: the packaged daemon and the dev
/// daemon each carry their own (`Resources/harnessd` or the workspace target
/// dir). There is no fallback interpreter.
fn helper_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("arca-calendar-helper"))
}

pub(crate) struct Calendar {
    #[cfg(target_os = "macos")]
    pub(super) links: super::meetings::calendars::Links,
    provider: Arc<dyn CalendarProvider>,
    ledger_path: PathBuf,
    /// Serializes claims, rechecks and provider writes, so a retried key
    /// cannot run two at once.
    writes: tokio::sync::Mutex<()>,
}

impl Calendar {
    pub(crate) fn open(state_dir: &Path) -> Self {
        Self::with_provider(Arc::new(EventKit), state_dir.join("calendar-writes.json"))
    }

    pub(crate) fn with_provider(provider: Arc<dyn CalendarProvider>, ledger_path: PathBuf) -> Self {
        Self {
            provider,
            ledger_path,
            #[cfg(target_os = "macos")]
            links: Default::default(),
            writes: tokio::sync::Mutex::new(()),
        }
    }

    /// The access state plus, under `fullAccess`, the writable calendars.
    pub(crate) async fn access(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
        let provider = Arc::clone(&self.provider);
        tokio::task::spawn_blocking(move || provider.calendars())
            .await
            .map_err(|_| ProviderError::Unavailable)?
    }

    /// One explicit ask for Full Calendar Access, started from the review form.
    pub(crate) async fn request_access(&self) -> ProviderResult<Authorization> {
        let provider = Arc::clone(&self.provider);
        tokio::task::spawn_blocking(move || provider.request_access())
            .await
            .map_err(|_| ProviderError::Unavailable)?
    }

    /// Writes one confirmed draft, once per key. The claim goes down before the
    /// provider runs: a replayed key answers from the ledger, an edited draft on
    /// the same key fails closed, and an uncertain outcome is rechecked
    /// read-only instead of saved a second time. A new key for a subject that
    /// still holds an unconfirmed claim is a replay of that claim.
    pub(crate) async fn create(&self, request: CreateRequest) -> CreateResult<WriteReply> {
        let (mut draft, fingerprint, subject) = resolve(&request)?;
        let _one = self.writes.lock().await;
        match self.claim(&mut draft, &fingerprint, subject.as_deref())? {
            Some(entry) if entry.status == "created" => Ok(WriteReply {
                status: "duplicate",
                event_id: entry.event_id,
                calendar_id: entry.calendar_id,
            }),
            Some(entry) => {
                // Uncertain claim: one read-only recheck, never a second save.
                let calendar_id = entry.calendar_id.clone();
                Ok(self.recheck(draft, entry).await?.unwrap_or(WriteReply {
                    status: "unconfirmed",
                    event_id: None,
                    calendar_id,
                }))
            }
            None => {
                let key = draft.key.clone();
                let calendar_id = draft.calendar_id.clone();
                ledger_edit(
                    &self.ledger_path,
                    &key,
                    Some(LedgerEntry {
                        status: "pending".into(),
                        fingerprint: fingerprint.clone(),
                        event_id: None,
                        calendar_id: calendar_id.clone(),
                        written_at: now_ms(),
                        subject: subject.clone(),
                        request: Some(request),
                    }),
                )
                .map_err(CalendarCreateError::Provider)?;
                let provider = Arc::clone(&self.provider);
                let outcome = tokio::task::spawn_blocking(move || provider.write(&draft)).await;
                match outcome {
                    Ok(Ok(written)) => {
                        self.record_created(
                            &key,
                            fingerprint,
                            subject,
                            &written.event_id,
                            &calendar_id,
                        )?;
                        Ok(WriteReply {
                            status: written.outcome,
                            event_id: Some(written.event_id),
                            calendar_id,
                        })
                    }
                    Ok(Err(ProviderError::Unconfirmed)) | Err(_) => Ok(WriteReply {
                        status: "unconfirmed",
                        event_id: None,
                        calendar_id,
                    }),
                    Ok(Err(error)) => {
                        // The provider did not attempt a write.
                        ledger_edit(&self.ledger_path, &key, None)
                            .map_err(CalendarCreateError::Provider)?;
                        Err(CalendarCreateError::Provider(error))
                    }
                }
            }
        }
    }

    /// The claim this draft replays: its own key, else its promise's
    /// unconfirmed claim or the same draft already saved for that promise, else
    /// an unconfirmed claim for the same draft. The draft then takes that
    /// claim's key. A claim holding a different draft fails closed.
    fn claim(
        &self,
        draft: &mut WriteDraft,
        fingerprint: &str,
        subject: Option<&str>,
    ) -> CreateResult<Option<LedgerEntry>> {
        let mut book = ledger_load(&self.ledger_path).map_err(CalendarCreateError::Provider)?;
        let entry = match book.remove(&draft.key) {
            Some(entry) => Some(entry),
            None => book
                .into_iter()
                .filter(|(_, entry)| match subject {
                    Some(subject) => {
                        entry.subject.as_deref() == Some(subject)
                            && (entry.status == "pending" || entry.fingerprint == fingerprint)
                    }
                    None => entry.status == "pending" && entry.fingerprint == fingerprint,
                })
                .min_by_key(|(_, entry)| entry.status != "pending")
                .map(|(key, entry)| {
                    draft.key = key;
                    entry
                }),
        };
        if entry
            .as_ref()
            .is_some_and(|entry| entry.fingerprint != fingerprint)
        {
            return Err(CalendarCreateError::Conflict);
        }
        Ok(entry)
    }

    /// What this promise already holds: the confirmed draft still waiting on
    /// an unknown outcome (with its key, so a reopened form shows it again), or
    /// the event a reply the form never received already saved.
    pub(crate) async fn claimed(&self, subject: &str) -> ProviderResult<Option<Claimed>> {
        let _one = self.writes.lock().await;
        let mut entries: Vec<_> = ledger_load(&self.ledger_path)?
            .into_values()
            .filter(|entry| entry.subject.as_deref() == Some(subject))
            .collect();
        entries.sort_by_key(|entry| entry.status != "pending");
        Ok(entries.into_iter().next().map(|entry| match entry.request {
            Some(request) if entry.status == "pending" => Claimed::Pending { request },
            _ => Claimed::Created {
                event_id: entry.event_id,
                calendar_id: entry.calendar_id,
            },
        }))
    }

    /// The person checked their calendar and did not find the event: one more
    /// read-only recheck, then the unconfirmed claim is released so the draft
    /// can be confirmed again. A found event is adopted instead.
    pub(crate) async fn release(&self, request: CreateRequest) -> CreateResult<WriteReply> {
        let (mut draft, fingerprint, subject) = resolve(&request)?;
        let calendar_id = draft.calendar_id.clone();
        let _one = self.writes.lock().await;
        let released = WriteReply {
            status: "released",
            event_id: None,
            calendar_id,
        };
        match self.claim(&mut draft, &fingerprint, subject.as_deref())? {
            None => Ok(released),
            Some(entry) if entry.status == "created" => Ok(WriteReply {
                status: "duplicate",
                event_id: entry.event_id,
                calendar_id: entry.calendar_id,
            }),
            Some(entry) => {
                let key = draft.key.clone();
                // A calendar that is gone cannot hold the event either.
                match self.recheck(draft, entry).await {
                    Ok(Some(adopted)) => return Ok(adopted),
                    Ok(None)
                    | Err(CalendarCreateError::Provider(ProviderError::MissingCalendar)) => {}
                    Err(error) => return Err(error),
                }
                ledger_edit(&self.ledger_path, &key, None)
                    .map_err(CalendarCreateError::Provider)?;
                Ok(released)
            }
        }
    }

    /// The read-only marker search for a pending claim; a found event is
    /// recorded and answered as adopted.
    async fn recheck(
        &self,
        draft: WriteDraft,
        entry: LedgerEntry,
    ) -> CreateResult<Option<WriteReply>> {
        let key = draft.key.clone();
        let provider = Arc::clone(&self.provider);
        let found = tokio::task::spawn_blocking(move || provider.find(&draft))
            .await
            .map_err(|_| CalendarCreateError::Provider(ProviderError::Unavailable))?
            .map_err(CalendarCreateError::Provider)?;
        let Some(event_id) = found else {
            return Ok(None);
        };
        self.record_created(
            &key,
            entry.fingerprint,
            entry.subject,
            &event_id,
            &entry.calendar_id,
        )?;
        Ok(Some(WriteReply {
            status: "adopted",
            event_id: Some(event_id),
            calendar_id: entry.calendar_id,
        }))
    }

    fn record_created(
        &self,
        key: &str,
        fingerprint: String,
        subject: Option<String>,
        event_id: &str,
        calendar_id: &str,
    ) -> CreateResult<()> {
        ledger_edit(
            &self.ledger_path,
            key,
            Some(LedgerEntry {
                status: "created".into(),
                fingerprint,
                event_id: Some(event_id.to_owned()),
                calendar_id: calendar_id.to_owned(),
                written_at: now_ms(),
                subject,
                request: None,
            }),
        )
        .map_err(CalendarCreateError::Provider)
    }
}

/// The checked draft, its fingerprint and the promise it came from.
fn resolve(request: &CreateRequest) -> CreateResult<(WriteDraft, String, Option<String>)> {
    let draft = prepare(request).map_err(CalendarCreateError::Prepare)?;
    let fingerprint = fingerprint(&draft);
    let subject = request
        .subject
        .as_deref()
        .map(|subject| subject.trim().to_owned());
    Ok((draft, fingerprint, subject))
}

fn now_ms() -> i64 {
    jiff::Zoned::now().timestamp().as_millisecond()
}

/// A promise's standing claim, read back by a reopened form.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Claimed {
    Pending {
        request: CreateRequest,
    },
    Created {
        event_id: Option<String>,
        calendar_id: String,
    },
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WriteReply {
    /// "created" after a fresh save, "adopted" when the marker matched an
    /// earlier write, "duplicate" for a replayed key, "unconfirmed" when the
    /// outcome is still unknown after a read-only recheck, "released" when the
    /// person found no event and the claim was dropped.
    pub status: &'static str,
    pub event_id: Option<String>,
    pub calendar_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CalendarCreateError {
    Prepare(PrepareError),
    Provider(ProviderError),
    /// The key already holds a different draft; nothing was written.
    Conflict,
}

/// The module alias in `super` carries `Failure`, so these spell their own:
/// the provider's result, the confirmed-write result, and the draft checks.
pub(crate) type ProviderResult<T> = std::result::Result<T, ProviderError>;
pub(crate) type CreateResult<T> = std::result::Result<T, CalendarCreateError>;
type Prepared<T> = std::result::Result<T, PrepareError>;

/// The EventKit helper: the precompiled `arca-calendar-helper` staged beside
/// this daemon by the packaging build. It never prompts except for the access
/// mode a person starts; without Full Calendar Access it exits before
/// touching the store.
pub(crate) struct EventKit;

impl CalendarProvider for EventKit {
    fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
        let value = self.run("calendars", None)?;
        let authorization = value
            .get("authorization")
            .and_then(Value::as_str)
            .and_then(Authorization::parse)
            .ok_or(ProviderError::Unavailable)?;
        let rows = value
            .get("calendars")
            .and_then(Value::as_array)
            .ok_or(ProviderError::Unavailable)?;
        let calendars = rows
            .iter()
            .map(|row| {
                Some(CalendarSummary {
                    id: row.get("id")?.as_str()?.to_owned(),
                    title: row.get("title")?.as_str()?.to_owned(),
                })
            })
            .collect::<Option<_>>()
            .ok_or(ProviderError::Unavailable)?;
        Ok((authorization, calendars))
    }

    fn request_access(&self) -> ProviderResult<Authorization> {
        let value = self.run("request-access", None)?;
        value
            .get("authorization")
            .and_then(Value::as_str)
            .and_then(Authorization::parse)
            .ok_or(ProviderError::Unavailable)
    }

    fn write(&self, draft: &WriteDraft) -> ProviderResult<Written> {
        let body = json!({
            "calendarId": draft.calendar_id,
            "title": draft.title,
            "date": draft.date,
            "startMs": draft.start_ms,
            "endMs": draft.end_ms,
            "allDay": draft.all_day,
            "timeZone": draft.time_zone,
            "marker": marker(&draft.key),
        });
        let value = self.run("write", Some(&body))?;
        let outcome = value.get("outcome").and_then(Value::as_str);
        let event_id = value
            .get("eventId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if event_id.is_empty() || !matches!(outcome, Some("created") | Some("adopted")) {
            return Err(ProviderError::Unconfirmed);
        }
        Ok(Written {
            outcome: if outcome == Some("adopted") {
                "adopted"
            } else {
                "created"
            },
            event_id: event_id.to_owned(),
        })
    }

    fn find(&self, draft: &WriteDraft) -> ProviderResult<Option<String>> {
        let body = json!({
            "calendarId": draft.calendar_id,
            "startMs": draft.start_ms,
            "endMs": draft.end_ms,
            "marker": marker(&draft.key),
        });
        let value = self.run("find", Some(&body))?;
        match value.get("found").and_then(Value::as_bool) {
            Some(false) => Ok(None),
            Some(true) => {
                let event_id = value
                    .get("eventId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if event_id.is_empty() {
                    return Err(ProviderError::Unavailable);
                }
                Ok(Some(event_id.to_owned()))
            }
            None => Err(ProviderError::Unavailable),
        }
    }
}

impl EventKit {
    /// One run of the helper: `calendars` and `request-access` take no input;
    /// `write` and `find` take the request as JSON on stdin.
    fn run(&self, mode: &str, input: Option<&Value>) -> ProviderResult<Value> {
        use std::io::Write as _;
        use std::process::{Command, Stdio};
        if !cfg!(target_os = "macos") {
            return Err(ProviderError::Unsupported);
        }
        let Some(path) = helper_path() else {
            return Err(ProviderError::Unavailable);
        };
        let mut command = Command::new(&path);
        command
            .arg(mode)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                eprintln!("Arca calendar helper is missing at {}", path.display());
            }
            ProviderError::Unavailable
        })?;
        if let Some(body) = input
            && let Some(mut stdin) = child.stdin.take()
        {
            let _ = stdin.write_all(body.to_string().as_bytes());
        }
        let failed_reply = if mode == "write" {
            ProviderError::Unconfirmed
        } else {
            ProviderError::Unavailable
        };
        let output = child.wait_with_output().map_err(|_| failed_reply)?;
        match output.status.code() {
            Some(0) => {}
            Some(77) => return Err(ProviderError::NeedsAuth),
            Some(66) => return Err(ProviderError::MissingCalendar),
            Some(65) => return Err(ProviderError::BadRequest),
            _ => return Err(failed_reply),
        }
        serde_json::from_slice(&output.stdout).map_err(|_| failed_reply)
    }
}

fn error_response(error: ProviderError) -> Response {
    let (status, code, message) = match error {
        ProviderError::NeedsAuth => (
            StatusCode::FORBIDDEN,
            "calendarNeedsAccess",
            "Calendar access was not granted",
        ),
        ProviderError::MissingCalendar => (
            StatusCode::CONFLICT,
            "calendarMissing",
            "The chosen calendar is no longer writable",
        ),
        ProviderError::BadRequest => (
            StatusCode::BAD_REQUEST,
            "badRequest",
            "The event draft is not valid",
        ),
        ProviderError::Unavailable | ProviderError::Unconfirmed => (
            StatusCode::SERVICE_UNAVAILABLE,
            "calendarUnavailable",
            "The calendar could not be reached",
        ),
        ProviderError::Unsupported => (
            StatusCode::NOT_IMPLEMENTED,
            "calendarUnsupported",
            "Calendar events need macOS",
        ),
    };
    (status, Json(json!({ "code": code, "message": message }))).into_response()
}

/// `GET /v3/chat/calendars`: the access state and the writable destination
/// calendars for the review form.
pub(super) async fn calendars(State(s): State<App>) -> Response {
    match s.calendar.access().await {
        Ok((authorization, calendars)) => Json(json!({
            "authorization": authorization.name(),
            "calendars": calendars,
        }))
        .into_response(),
        Err(error) => error_response(error),
    }
}

/// `POST /v3/chat/calendar-access`: the one explicit ask for Full Calendar
/// Access, started only from the review form. Read access is never treated
/// as consent to write; every draft still needs its own confirmation.
pub(super) async fn grant_access(State(s): State<App>) -> Response {
    match s.calendar.request_access().await {
        Ok(authorization) => Json(json!({ "authorization": authorization.name() })).into_response(),
        Err(error) => error_response(error),
    }
}

/// `POST /v3/chat/calendar-events`: write one confirmed draft, once per key.
pub(super) async fn create(State(s): State<App>, Json(request): Json<CreateRequest>) -> Response {
    create_response(s.calendar.create(request).await)
}

fn create_response(result: CreateResult<WriteReply>) -> Response {
    match result {
        Ok(reply) => Json(reply).into_response(),
        Err(CalendarCreateError::Prepare(PrepareError::AmbiguousTime)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"code":"calendarAmbiguousTime", "message":"Choose an unambiguous local calendar time"})),
        )
            .into_response(),
        Err(CalendarCreateError::Prepare(_)) => error_response(ProviderError::BadRequest),
        Err(CalendarCreateError::Provider(error)) => error_response(error),
        Err(CalendarCreateError::Conflict) => (
            StatusCode::CONFLICT,
            Json(json!({
                "code": "calendarDraftConflict",
                "message": "Another confirmed draft already used this idempotency key",
            })),
        )
            .into_response(),
    }
}

/// `GET /v3/chat/calendar-events/claim?subject=`: what this promise already
/// holds, so a reopened form shows the waiting draft or the saved event
/// instead of starting a second write. `{"status": "none"}` when nothing.
pub(super) async fn claimed(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<ClaimQuery>,
) -> Response {
    match s.calendar.claimed(q.subject.trim()).await {
        Ok(Some(claimed)) => Json(claimed).into_response(),
        Ok(None) => Json(json!({ "status": "none" })).into_response(),
        Err(error) => error_response(error),
    }
}

#[derive(Deserialize)]
pub(super) struct ClaimQuery {
    subject: String,
}

/// `POST /v3/chat/calendar-events/release`: the person found no event for an
/// unconfirmed draft. One more read-only recheck adopts it if it is there;
/// otherwise the claim is dropped and the draft can be confirmed again.
pub(super) async fn release(State(s): State<App>, Json(request): Json<CreateRequest>) -> Response {
    create_response(s.calendar.release(request).await)
}

/// The calendar routes live on their own router, merged after the phone
/// relay's copy of the chat routes: a phone session never reaches calendar
/// writes.
pub(crate) fn router(app: App) -> Router {
    Router::new()
        .route("/v3/chat/calendars", get(calendars))
        .route("/v3/chat/calendar-events", post(create))
        .route("/v3/chat/calendar-events/claim", get(claimed))
        .route("/v3/chat/calendar-events/release", post(release))
        .route("/v3/chat/calendar-access", post(grant_access))
        .with_state(app)
}

/// A provider for test fixtures whose handlers must never touch the calendar.
#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    pub(crate) struct Refusing;

    impl CalendarProvider for Refusing {
        fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
            Err(ProviderError::Unsupported)
        }

        fn request_access(&self) -> ProviderResult<Authorization> {
            Err(ProviderError::Unsupported)
        }

        fn write(&self, _draft: &WriteDraft) -> ProviderResult<Written> {
            Err(ProviderError::Unsupported)
        }

        fn find(&self, _draft: &WriteDraft) -> ProviderResult<Option<String>> {
            Err(ProviderError::Unsupported)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A stub calendar: records one event per marker, resolves a repeated
    /// marker as an adoption, and refuses however the test asks it to.
    struct Stub {
        calendars: Vec<CalendarSummary>,
        events: Mutex<HashMap<String, String>>,
        writes: Mutex<HashMap<String, usize>>,
        finds: Mutex<usize>,
        write_error: Option<ProviderError>,
    }

    impl Stub {
        fn ok() -> Self {
            Self {
                calendars: vec![
                    CalendarSummary {
                        id: "cal-1".into(),
                        title: "Home".into(),
                    },
                    CalendarSummary {
                        id: "cal-2".into(),
                        title: "Work".into(),
                    },
                ],
                events: Mutex::new(HashMap::new()),
                writes: Mutex::new(HashMap::new()),
                finds: Mutex::new(0),
                write_error: None,
            }
        }
    }

    impl CalendarProvider for Stub {
        fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
            Ok((Authorization::FullAccess, self.calendars.clone()))
        }

        fn request_access(&self) -> ProviderResult<Authorization> {
            Ok(Authorization::FullAccess)
        }

        fn write(&self, draft: &WriteDraft) -> ProviderResult<Written> {
            if let Some(error) = self.write_error {
                return Err(error);
            }
            if !self
                .calendars
                .iter()
                .any(|calendar| calendar.id == draft.calendar_id)
            {
                return Err(ProviderError::MissingCalendar);
            }
            *self
                .writes
                .lock()
                .unwrap()
                .entry(draft.key.clone())
                .or_default() += 1;
            let mut events = self.events.lock().unwrap();
            if let Some(event_id) = events.get(&draft.key).cloned() {
                return Ok(Written {
                    outcome: "adopted",
                    event_id,
                });
            }
            let event_id = format!("event-{}", events.len() + 1);
            events.insert(draft.key.clone(), event_id.clone());
            Ok(Written {
                outcome: "created",
                event_id,
            })
        }

        fn find(&self, draft: &WriteDraft) -> ProviderResult<Option<String>> {
            *self.finds.lock().unwrap() += 1;
            Ok(self.events.lock().unwrap().get(&draft.key).cloned())
        }
    }

    /// Delegates to a shared Stub the test can inspect after the Calendar owns it.
    #[derive(Clone)]
    struct Shared(Arc<Stub>);
    impl CalendarProvider for Shared {
        fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
            self.0.calendars()
        }

        fn request_access(&self) -> ProviderResult<Authorization> {
            self.0.request_access()
        }

        fn write(&self, draft: &WriteDraft) -> ProviderResult<Written> {
            self.0.write(draft)
        }

        fn find(&self, draft: &WriteDraft) -> ProviderResult<Option<String>> {
            self.0.find(draft)
        }
    }

    fn a_request(key: &str) -> CreateRequest {
        CreateRequest {
            idempotency_key: key.into(),
            subject: None,
            calendar_id: "cal-1".into(),
            title: "Compare the two quotes".into(),
            date: "2026-12-11".into(),
            start_time: Some("14:00".into()),
            end_time: Some("15:30".into()),
            all_day: false,
            time_zone: "Asia/Seoul".into(),
        }
    }

    fn ledger_read(path: &Path, key: &str) -> ProviderResult<Option<LedgerEntry>> {
        Ok(ledger_load(path)?.remove(key))
    }

    /// A ledger path in a leaked tempdir, so the file outlives the call.
    fn ledger_path() -> PathBuf {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("calendar-writes.json");
        std::mem::forget(dir);
        path
    }

    fn calendar_with(write_error: Option<ProviderError>) -> (Calendar, PathBuf) {
        let path = ledger_path();
        let mut stub = Stub::ok();
        stub.write_error = write_error;
        (Calendar::with_provider(Arc::new(stub), path.clone()), path)
    }

    fn zone() -> TimeZone {
        TimeZone::get("Asia/Seoul").unwrap()
    }

    #[test]
    fn a_timed_draft_resolves_wall_clock_in_the_chosen_zone() {
        let draft = prepare(&a_request("11111111-2222-4333-8444-555555555555")).unwrap();
        let start = jiff::Timestamp::from_millisecond(draft.start_ms)
            .unwrap()
            .to_zoned(zone());
        assert_eq!(
            (
                start.year(),
                start.month(),
                start.day(),
                start.hour(),
                start.minute()
            ),
            (2026, 12, 11, 14, 0)
        );
        let end = jiff::Timestamp::from_millisecond(draft.end_ms)
            .unwrap()
            .to_zoned(zone());
        assert_eq!((end.hour(), end.minute()), (15, 30));
        assert!(draft.start_ms < draft.end_ms);
    }

    #[test]
    fn all_day_spans_local_midnights() {
        let mut request = a_request("11111111-2222-4333-8444-555555555555");
        request.all_day = true;
        request.start_time = None;
        request.end_time = None;
        let draft = prepare(&request).unwrap();
        let start = jiff::Timestamp::from_millisecond(draft.start_ms)
            .unwrap()
            .to_zoned(zone());
        let end = jiff::Timestamp::from_millisecond(draft.end_ms)
            .unwrap()
            .to_zoned(zone());
        assert_eq!((start.hour(), start.minute()), (0, 0));
        assert_eq!((end.hour(), end.minute(), end.day()), (0, 0, 12));
        // The helper saves an all-day event on the civil date, not the instants.
        assert_eq!(draft.date, "2026-12-11");
    }

    #[test]
    fn incomplete_or_ambiguous_drafts_never_reach_the_provider() {
        let mut request = a_request("11111111-2222-4333-8444-555555555555");
        assert!(prepare(&request).is_ok());
        request.title = "  ".into();
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Title);
        request.title = "ok".repeat(120);
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Title);
        request.title = "Fine".into();
        request.date = "2026-13-40".into();
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Date);
        request.date = "2026-12-11".into();
        request.time_zone = "Mars/Olympus".into();
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Zone);
        request.time_zone = "Asia/Seoul".into();
        request.end_time = Some("13:00".into());
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Order);
        request.end_time = Some("15:30".into());
        request.start_time = None;
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Times);
        request.start_time = Some("9:00".into());
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Times);
        request.start_time = Some("14:00".into());
        request.all_day = true;
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Times);
        request.start_time = None;
        request.end_time = None;
        assert!(prepare(&request).is_ok());
        let mut request = a_request("x");
        request.idempotency_key = "short".into();
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Key);
        let mut request = a_request("x");
        request.idempotency_key = "with space and/slash".into();
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Key);
        let mut request = a_request("11111111-2222-4333-8444-555555555555");
        request.calendar_id = " ".into();
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::Calendar);
    }

    #[test]
    fn timed_draft_does_not_shift_or_guess_a_daylight_saving_time() {
        let mut request = a_request("11111111-2222-4333-8444-555555555555");
        request.time_zone = "America/New_York".into();
        request.date = "2026-03-08".into();
        request.start_time = Some("02:30".into());
        request.end_time = Some("04:00".into());
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::AmbiguousTime);
        request.date = "2026-11-01".into();
        request.start_time = Some("01:30".into());
        assert_eq!(prepare(&request).unwrap_err(), PrepareError::AmbiguousTime);
        request.start_time = Some("03:00".into());
        assert!(prepare(&request).is_ok());
    }

    #[tokio::test]
    async fn one_confirmed_draft_writes_once_and_records_the_event() {
        let stub = Shared(Arc::new(Stub::ok()));
        let path = ledger_path();
        let calendar = Calendar::with_provider(Arc::new(stub.clone()), path.clone());
        let key = "11111111-2222-4333-8444-555555555555";
        let reply = calendar.create(a_request(key)).await.unwrap();
        assert_eq!(reply.status, "created");
        assert_eq!(reply.event_id.as_deref(), Some("event-1"));
        // The lost-reply retry: the same key answers with the recorded event,
        // and the provider is never called again.
        let retry = calendar.create(a_request(key)).await.unwrap();
        assert_eq!(
            retry,
            WriteReply {
                status: "duplicate",
                event_id: Some("event-1".into()),
                calendar_id: "cal-1".into(),
            }
        );
        assert_eq!(stub.0.writes.lock().unwrap().get(key), Some(&1));
        assert_eq!(*stub.0.finds.lock().unwrap(), 0);
        // A different key is a different draft and writes again.
        let other = calendar
            .create(a_request("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"))
            .await
            .unwrap();
        assert_eq!(other.event_id.as_deref(), Some("event-2"));
        // The ledger outlives the daemon: a fresh Calendar answers from the file.
        let reopened = Calendar::with_provider(Arc::new(Stub::ok()), path);
        let again = reopened.create(a_request(key)).await.unwrap();
        assert_eq!(again.status, "duplicate");
        assert_eq!(again.event_id.as_deref(), Some("event-1"));
    }

    #[tokio::test]
    async fn the_claim_is_recorded_before_the_provider_write() {
        struct Watching {
            ledger: PathBuf,
            seen_pending: Arc<Mutex<bool>>,
        }
        impl CalendarProvider for Watching {
            fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
                Err(ProviderError::Unsupported)
            }

            fn request_access(&self) -> ProviderResult<Authorization> {
                Err(ProviderError::Unsupported)
            }

            fn write(&self, draft: &WriteDraft) -> ProviderResult<Written> {
                if let Some(entry) = ledger_read(&self.ledger, &draft.key)? {
                    *self.seen_pending.lock().unwrap() = entry.status == "pending";
                }
                Ok(Written {
                    outcome: "created",
                    event_id: "event-9".into(),
                })
            }

            fn find(&self, _draft: &WriteDraft) -> ProviderResult<Option<String>> {
                Err(ProviderError::Unsupported)
            }
        }
        let path = ledger_path();
        let key = "11111111-2222-4333-8444-555555555555";
        let seen_pending = Arc::new(Mutex::new(false));
        let calendar = Calendar::with_provider(
            Arc::new(Watching {
                ledger: path.clone(),
                seen_pending: Arc::clone(&seen_pending),
            }),
            path,
        );
        let reply = calendar.create(a_request(key)).await.unwrap();
        assert_eq!(reply.status, "created");
        assert!(
            *seen_pending.lock().unwrap(),
            "the provider write must see the pending claim"
        );
    }

    #[tokio::test]
    async fn a_lost_reply_is_rechecked_read_only_and_adopted_without_a_second_save() {
        let stub = Shared(Arc::new(Stub::ok()));
        let path = ledger_path();
        let calendar = Calendar::with_provider(Arc::new(stub.clone()), path.clone());
        let key = "11111111-2222-4333-8444-555555555555";
        // The provider saved the event, but the reply and the confirmation were
        // lost with the daemon: only the pending claim and the marker remain.
        let draft = prepare(&a_request(key)).unwrap();
        let lost = stub.0.write(&draft).unwrap();
        assert_eq!(lost.outcome, "created");
        ledger_edit(
            &path,
            key,
            Some(LedgerEntry {
                status: "pending".into(),
                fingerprint: fingerprint(&draft),
                event_id: None,
                calendar_id: draft.calendar_id.clone(),
                written_at: now_ms(),
                subject: None,
                request: None,
            }),
        )
        .unwrap();
        let retry = calendar.create(a_request(key)).await.unwrap();
        assert_eq!(retry.status, "adopted");
        assert_eq!(retry.event_id.as_deref(), Some("event-1"));
        assert_eq!(*stub.0.finds.lock().unwrap(), 1);
        // One marker, one event: the provider wrote exactly once.
        assert_eq!(stub.0.writes.lock().unwrap().get(key), Some(&1));
    }

    #[tokio::test]
    async fn an_uncertain_outcome_is_reported_unconfirmed_and_never_saved_twice() {
        let stub = Shared(Arc::new(Stub::ok()));
        let path = ledger_path();
        let calendar = Calendar::with_provider(Arc::new(stub.clone()), path.clone());
        let key = "11111111-2222-4333-8444-555555555555";
        // The claim survived but no event can be found: the recheck is
        // read-only and the retry never writes again.
        let draft = prepare(&a_request(key)).unwrap();
        ledger_edit(
            &path,
            key,
            Some(LedgerEntry {
                status: "pending".into(),
                fingerprint: fingerprint(&draft),
                event_id: None,
                calendar_id: draft.calendar_id.clone(),
                written_at: now_ms(),
                subject: None,
                request: None,
            }),
        )
        .unwrap();
        let retry = calendar.create(a_request(key)).await.unwrap();
        assert_eq!(retry.status, "unconfirmed");
        assert_eq!(retry.event_id, None);
        assert_eq!(*stub.0.finds.lock().unwrap(), 1);
        assert!(stub.0.writes.lock().unwrap().get(key).is_none());
    }

    #[tokio::test]
    async fn a_replayed_key_with_an_edited_draft_fails_closed() {
        let (calendar, _path) = calendar_with(None);
        let key = "11111111-2222-4333-8444-555555555555";
        let reply = calendar.create(a_request(key)).await.unwrap();
        assert_eq!(reply.status, "created");
        let mut edited = a_request(key);
        edited.title = "A different meeting".into();
        let conflict = calendar.create(edited).await.unwrap_err();
        assert_eq!(conflict, CalendarCreateError::Conflict);
        // A key still pending is just as closed to an edited draft.
        let path = ledger_path();
        let draft = prepare(&a_request(key)).unwrap();
        ledger_edit(
            &path,
            key,
            Some(LedgerEntry {
                status: "pending".into(),
                fingerprint: fingerprint(&draft),
                event_id: None,
                calendar_id: draft.calendar_id.clone(),
                written_at: now_ms(),
                subject: None,
                request: None,
            }),
        )
        .unwrap();
        let pending = Calendar::with_provider(Arc::new(Stub::ok()), path);
        let mut edited = a_request(key);
        edited.date = "2026-12-12".into();
        assert_eq!(
            pending.create(edited).await.unwrap_err(),
            CalendarCreateError::Conflict
        );
        // And the original draft still answers from the claim, read-only.
        let again = pending.create(a_request(key)).await.unwrap();
        assert_eq!(again.status, "unconfirmed");
    }

    #[tokio::test]
    async fn a_lost_helper_reply_keeps_the_confirmed_draft_pending() {
        let path = ledger_path();
        let key = "11111111-2222-4333-8444-555555555555";
        let provider = Arc::new(Stub {
            write_error: Some(ProviderError::Unconfirmed),
            ..Stub::ok()
        });
        let calendar = Calendar::with_provider(provider.clone(), path.clone());
        assert_eq!(
            calendar.create(a_request(key)).await.unwrap().status,
            "unconfirmed"
        );
        assert_eq!(ledger_read(&path, key).unwrap().unwrap().status, "pending");
        let mut edited = a_request(key);
        edited.date = "2026-12-22".into();
        assert_eq!(
            calendar.create(edited).await.unwrap_err(),
            CalendarCreateError::Conflict
        );
        assert_eq!(
            calendar.create(a_request(key)).await.unwrap().status,
            "unconfirmed"
        );
        assert_eq!(*provider.finds.lock().unwrap(), 1);
    }

    fn a_promise_request(key: &str) -> CreateRequest {
        CreateRequest {
            subject: Some("arca:meeting-calendar:[\"me\",\"m-1\",\"receipt-1\"]".into()),
            ..a_request(key)
        }
    }

    #[tokio::test]
    async fn a_reopened_form_with_a_new_key_never_writes_the_promise_twice() {
        let stub = Shared(Arc::new(Stub::ok()));
        let path = ledger_path();
        let calendar = Calendar::with_provider(Arc::new(stub.clone()), path.clone());
        let first = "11111111-2222-4333-8444-555555555555";
        let reopened = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
        let subject = a_promise_request(first).subject.unwrap();
        // EventKit saved the event, but the reply was lost: only the claim stays.
        let lost = Calendar::with_provider(
            Arc::new(Stub {
                write_error: Some(ProviderError::Unconfirmed),
                ..Stub::ok()
            }),
            path.clone(),
        );
        assert_eq!(
            lost.create(a_promise_request(first)).await.unwrap().status,
            "unconfirmed"
        );
        stub.0.write(&prepare(&a_request(first)).unwrap()).unwrap();
        // The reopened form reads the waiting draft back under its first key.
        let Some(Claimed::Pending { request }) = calendar.claimed(&subject).await.unwrap() else {
            panic!("the unconfirmed claim must be readable for the promise");
        };
        assert_eq!(request, a_promise_request(first));
        // Even a fresh key for the same promise only rechecks, then adopts.
        let reply = calendar.create(a_promise_request(reopened)).await.unwrap();
        assert_eq!(reply.status, "adopted");
        assert_eq!(reply.event_id.as_deref(), Some("event-1"));
        assert_eq!(stub.0.events.lock().unwrap().len(), 1);
        assert_eq!(stub.0.writes.lock().unwrap().get(reopened), None);
        // Once saved, the same draft under yet another key is a duplicate; a
        // different draft for the promise is a different event.
        let again = calendar
            .create(a_promise_request("bbbbbbbb-bbbb-4ccc-8ddd-eeeeeeeeeeee"))
            .await
            .unwrap();
        assert_eq!(again.status, "duplicate");
        assert_eq!(
            calendar.claimed(&subject).await.unwrap(),
            Some(Claimed::Created {
                event_id: Some("event-1".into()),
                calendar_id: "cal-1".into()
            })
        );
        let mut edited = a_promise_request("cccccccc-bbbb-4ccc-8ddd-eeeeeeeeeeee");
        edited.title = "Something else".into();
        let edited = calendar.create(edited).await;
        assert_eq!(edited.unwrap().status, "created");
        assert_eq!(stub.0.events.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn an_unconfirmed_chat_draft_is_replayed_under_a_new_key() {
        let stub = Shared(Arc::new(Stub {
            write_error: Some(ProviderError::Unconfirmed),
            ..Stub::ok()
        }));
        let calendar = Calendar::with_provider(Arc::new(stub.clone()), ledger_path());
        let first = "11111111-2222-4333-8444-555555555555";
        assert_eq!(
            calendar.create(a_request(first)).await.unwrap().status,
            "unconfirmed"
        );
        let reply = calendar
            .create(a_request("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"))
            .await
            .unwrap();
        assert_eq!(reply.status, "unconfirmed");
        assert_eq!(*stub.0.finds.lock().unwrap(), 1);
        assert!(stub.0.writes.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn releasing_an_unconfirmed_claim_rechecks_first_and_then_allows_one_write() {
        let stub = Shared(Arc::new(Stub::ok()));
        let path = ledger_path();
        let calendar = Calendar::with_provider(Arc::new(stub.clone()), path.clone());
        let key = "11111111-2222-4333-8444-555555555555";
        let lost = Calendar::with_provider(
            Arc::new(Stub {
                write_error: Some(ProviderError::Unconfirmed),
                ..Stub::ok()
            }),
            path.clone(),
        );
        assert_eq!(
            lost.create(a_promise_request(key)).await.unwrap().status,
            "unconfirmed"
        );
        // Nothing was saved: the release drops the claim after one recheck.
        let released = calendar.release(a_promise_request(key)).await.unwrap();
        assert_eq!(released.status, "released");
        assert_eq!(*stub.0.finds.lock().unwrap(), 1);
        assert!(ledger_read(&path, key).unwrap().is_none());
        let subject = a_promise_request(key).subject.unwrap();
        assert_eq!(calendar.claimed(&subject).await.unwrap(), None);
        let fresh = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
        assert_eq!(
            calendar
                .create(a_promise_request(fresh))
                .await
                .unwrap()
                .status,
            "created"
        );
        // A release whose recheck finds the event adopts it instead.
        let other = "bbbbbbbb-bbbb-4ccc-8ddd-eeeeeeeeeeee";
        let mut request = a_request(other);
        request.date = "2026-12-12".into();
        assert_eq!(
            lost.create(request.clone()).await.unwrap().status,
            "unconfirmed"
        );
        stub.0.write(&prepare(&request).unwrap()).unwrap();
        let adopted = calendar.release(request).await.unwrap();
        assert_eq!(adopted.status, "adopted");
        assert_eq!(
            ledger_read(&path, other).unwrap().unwrap().status,
            "created"
        );
        // A calendar that is gone cannot hold the event: its claim is released.
        let gone = "cccccccc-bbbb-4ccc-8ddd-eeeeeeeeeeee";
        let mut request = a_request(gone);
        request.calendar_id = "gone".into();
        let draft = prepare(&request).unwrap();
        ledger_edit(
            &path,
            gone,
            Some(LedgerEntry {
                status: "pending".into(),
                fingerprint: fingerprint(&draft),
                event_id: None,
                calendar_id: "gone".into(),
                written_at: now_ms(),
                subject: None,
                request: Some(request.clone()),
            }),
        )
        .unwrap();
        struct Gone;
        impl CalendarProvider for Gone {
            fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
                Err(ProviderError::Unsupported)
            }
            fn request_access(&self) -> ProviderResult<Authorization> {
                Err(ProviderError::Unsupported)
            }
            fn write(&self, _draft: &WriteDraft) -> ProviderResult<Written> {
                Err(ProviderError::Unsupported)
            }
            fn find(&self, _draft: &WriteDraft) -> ProviderResult<Option<String>> {
                Err(ProviderError::MissingCalendar)
            }
        }
        let released = Calendar::with_provider(Arc::new(Gone), path.clone())
            .release(request)
            .await
            .unwrap();
        assert_eq!(released.status, "released");
        assert!(ledger_read(&path, gone).unwrap().is_none());
    }

    #[tokio::test]
    async fn a_missing_or_corrupt_ledger_that_cannot_record_the_claim_never_writes() {
        let tmp = tempfile::tempdir().unwrap();
        let corrupt = tmp.path().join("corrupt.json");
        std::fs::write(&corrupt, b"invalid ledger").unwrap();
        for path in [tmp.path().join("missing/ledger.json"), corrupt.clone()] {
            let provider = Arc::new(Stub::ok());
            let calendar = Calendar::with_provider(provider.clone(), path);
            let error = calendar
                .create(a_request("11111111-2222-4333-8444-555555555555"))
                .await
                .unwrap_err();
            assert_eq!(
                error,
                CalendarCreateError::Provider(ProviderError::Unavailable)
            );
            assert!(provider.writes.lock().unwrap().is_empty());
        }
        assert_eq!(std::fs::read(&corrupt).unwrap(), b"invalid ledger");
    }

    #[tokio::test]
    async fn a_failed_write_leaves_no_claim_so_the_retry_can_succeed() {
        let path = ledger_path();
        let allowed = Calendar::with_provider(Arc::new(Stub::ok()), path.clone());
        let key = "11111111-2222-4333-8444-555555555555";
        // Access revoked mid-review: the write refuses, the claim is released.
        let refused = Calendar::with_provider(
            Arc::new(Stub {
                write_error: Some(ProviderError::NeedsAuth),
                ..Stub::ok()
            }),
            path.clone(),
        );
        let error = refused.create(a_request(key)).await.unwrap_err();
        assert_eq!(
            error,
            CalendarCreateError::Provider(ProviderError::NeedsAuth)
        );
        assert!(ledger_read(&path, key).unwrap().is_none());
        // Granted again: the same draft writes.
        let reply = allowed.create(a_request(key)).await.unwrap();
        assert_eq!(reply.status, "created");
    }

    #[tokio::test]
    async fn an_expired_calendar_is_a_typed_error() {
        let (calendar, path) = calendar_with(None);
        let mut request = a_request("11111111-2222-4333-8444-555555555555");
        request.calendar_id = "gone".into();
        let error = calendar.create(request).await.unwrap_err();
        assert_eq!(
            error,
            CalendarCreateError::Provider(ProviderError::MissingCalendar)
        );
        assert!(
            ledger_read(&path, "11111111-2222-4333-8444-555555555555")
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn access_lists_calendars_only_when_full_access_is_granted() {
        let (calendar, _path) = calendar_with(None);
        let (authorization, list) = calendar.access().await.unwrap();
        assert_eq!(authorization, Authorization::FullAccess);
        assert_eq!(list.len(), 2);
        assert_eq!(
            list[0],
            CalendarSummary {
                id: "cal-1".into(),
                title: "Home".into()
            }
        );
    }

    #[test]
    fn authorization_names_round_trip() {
        for name in [
            "fullAccess",
            "writeOnly",
            "denied",
            "restricted",
            "notDetermined",
        ] {
            assert_eq!(Authorization::parse(name).unwrap().name(), name);
        }
        assert!(Authorization::parse("unavailable").is_none());
    }
}
