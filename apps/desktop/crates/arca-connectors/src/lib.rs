mod recordings;
mod sanitize;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use arca_brain::{
    BrainStore, Commit, EntityKind, EventChannel, EventRole, EventTrust, NewEvent, NewSearchDoc,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub use recordings::Recordings;

#[derive(Clone, Copy, Debug)]
pub enum ReadError {
    NotAuthorized,
    Unavailable,
}

pub trait Source: Send + Sync {
    fn read(&self) -> Result<Vec<Item>, ReadError>;
}

#[derive(Serialize)]
pub struct Item {
    pub account: String,
    pub id: String,
    pub at: i64,
    pub body: String,
    pub participants: Vec<Value>,
    pub candidates: Vec<Value>,
    pub reference: Value,
}

pub struct Calendar;

#[derive(Deserialize)]
struct CalendarRow {
    id: String,
    account: String,
    title: String,
    start: i64,
    end: i64,
    recorder: Option<Value>,
    uid: Option<String>,
    date: Option<String>,
    response: Option<String>,
    participants: Vec<Value>,
}

impl Source for Calendar {
    fn read(&self) -> Result<Vec<Item>, ReadError> {
        self.read_events(None)
    }
}

impl Calendar {
    /// Include the calendar owner's identity only for the meeting roster's self filter.
    pub fn for_meeting(&self, start_ms: i64, end_ms: i64) -> Result<Vec<Item>, ReadError> {
        self.read_events(Some((start_ms, end_ms)))
    }

    fn read_events(&self, recording: Option<(i64, i64)>) -> Result<Vec<Item>, ReadError> {
        if !cfg!(target_os = "macos") {
            return Err(ReadError::NotAuthorized);
        }
        let mut command = std::process::Command::new("/usr/bin/swift");
        command.args(["-e", include_str!("calendar_reader.swift")]);
        if let Some((start, end)) = recording {
            command.args(["-", &start.to_string(), &end.to_string()]);
        }
        let output = command
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|_| ReadError::Unavailable)?;
        if output.status.code() == Some(77) {
            return Err(ReadError::NotAuthorized);
        }
        if !output.status.success() {
            return Err(ReadError::Unavailable);
        }
        let rows: Vec<CalendarRow> =
            serde_json::from_slice(&output.stdout).map_err(|_| ReadError::Unavailable)?;
        Ok(rows
            .into_iter()
            .map(|row| Item {
                account: row.account,
                id: row.id,
                at: row.start,
                body: row.title,
                participants: row.participants,
                candidates: vec![],
                reference: if recording.is_some() {
                    json!({"endAt":row.end,"recorder":row.recorder,"uid":row.uid,"date":row.date,"response":row.response})
                } else {
                    json!({"endAt":row.end})
                },
            })
            .collect())
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Recordings,
    Calendar,
}

impl Kind {
    fn channel(self) -> EventChannel {
        match self {
            Self::Recordings => EventChannel::Recording,
            Self::Calendar => EventChannel::Calendar,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub status: &'static str,
    pub detail: &'static str,
    pub last_sync: Option<u64>,
    pub imported: usize,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            status: "needs_auth",
            detail: "read access not yet verified",
            last_sync: None,
            imported: 0,
        }
    }
}

pub struct Connectors {
    brain_path: PathBuf,
    owner: Option<String>,
    recordings: Box<dyn Source>,
    calendar: Box<dyn Source>,
    status: Mutex<[Status; 2]>,
}

impl Connectors {
    pub fn new(
        brain_path: PathBuf,
        recordings: Box<dyn Source>,
        calendar: Box<dyn Source>,
    ) -> Self {
        Self {
            brain_path,
            owner: None,
            recordings,
            calendar,
            status: Mutex::default(),
        }
    }

    pub fn for_owner(mut self, owner: &str) -> Self {
        self.owner = Some(owner.to_owned());
        self
    }

    pub fn status(&self) -> [Status; 2] {
        self.status.lock().unwrap().clone()
    }

    pub fn sync(&self, kind: Kind) -> Status {
        let (source, index) = match kind {
            Kind::Recordings => (&self.recordings, 0),
            Kind::Calendar => (&self.calendar, 1),
        };
        let mut statuses = self.status.lock().unwrap();
        let status = &mut statuses[index];
        status.imported = 0;
        match source.read() {
            Ok(items) => match self.store(kind, items, &mut status.imported) {
                Ok(()) => {
                    status.status = "connected";
                    status.detail = "read completed";
                    status.last_sync = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .ok()
                        .and_then(|elapsed| elapsed.as_millis().try_into().ok());
                }
                Err(_) => {
                    status.status = "error";
                    status.detail = "Brain commit failed";
                }
            },
            Err(ReadError::NotAuthorized) => {
                status.status = "needs_auth";
                status.detail = "not authorized";
            }
            Err(ReadError::Unavailable) => {
                status.status = "error";
                status.detail = "source read unavailable";
            }
        }
        status.clone()
    }

    fn store(
        &self,
        kind: Kind,
        items: Vec<Item>,
        imported: &mut usize,
    ) -> Result<(), arca_brain::BrainError> {
        if items.is_empty() {
            return Ok(());
        }
        let brain = match &self.owner {
            Some(owner) => BrainStore::open_for_owner(&self.brain_path, owner)?,
            None => BrainStore::open(&self.brain_path)?,
        };
        for mut item in items {
            item.account = hash(item.account.as_bytes());
            item.id = hash(item.id.as_bytes());
            item.body = sanitize::text(&item.body);
            item.participants.iter_mut().for_each(sanitize::value);
            item.candidates.iter_mut().for_each(sanitize::value);
            sanitize::value(&mut item.reference);
            let revision = hash(&serde_json::to_vec(&item)?);
            let channel = kind.channel();
            let commit_id = hash(&serde_json::to_vec(&(
                channel,
                &item.account,
                &item.id,
                &revision,
            ))?);
            let event = brain.record_event(&commit("event", &commit_id), NewEvent {
                channel,
                source_account: item.account,
                source_object: item.id,
                source_revision: revision,
                segment_key: match kind { Kind::Recordings => "session", Kind::Calendar => "occurrence" }.into(),
                thread_key: None,
                occurred_at: item.at,
                trust: EventTrust::External,
                source_ref: json!({"origin": item.reference, "actionItemCandidates": item.candidates}),
                content_hash: hash(item.body.as_bytes()),
            })?;
            if !item.body.trim().is_empty() {
                brain.add_search_doc(
                    &commit("text", &commit_id),
                    NewSearchDoc {
                        event_id: event.value.id.clone(),
                        span_key: "body".into(),
                        normalized_text: item.body,
                    },
                )?;
            }
            for person in item.participants {
                let name = person["name"].as_str().unwrap_or_default().trim();
                let email = person["email"].as_str().unwrap_or_default().trim();
                let display = if name.is_empty() { email } else { name };
                if display.is_empty() || display.contains("[redacted]") {
                    continue;
                }
                // A name alone identifies an attendee only within this source object.
                let key = if email.is_empty() {
                    hash(&serde_json::to_vec(&(
                        &event.value.source_account,
                        &event.value.source_object,
                        display,
                    ))?)
                } else {
                    hash(email.to_lowercase().as_bytes())
                };
                let entity =
                    brain.create_entity(&commit("person", &key), EntityKind::Person, display)?;
                let link = hash(&serde_json::to_vec(&(&commit_id, key))?);
                brain.link_event_entity(
                    &commit("attendee", &link),
                    &event.value.id,
                    &entity.value.id,
                    EventRole::Attendee,
                )?;
            }
            *imported += usize::from(!event.existed);
        }
        Ok(())
    }
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn commit(operation: &str, id: &str) -> Commit {
    Commit::new("desktop-connectors", format!("{operation}:{id}"), id)
}
