//! The recordings on this Mac, read from their saved files: the newest ones for the main chat's
//! context, the one a message is about ("the meeting this morning"), and the transcript passages
//! that match its words. Reading never changes a recording.
use super::super::briefing::schedule;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use jiff::{Zoned, tz::TimeZone};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

#[derive(Debug, Default)]
pub(in crate::desktop_chat) struct Recording {
    pub id: String,
    pub created_at: i64,
    pub duration_ms: i64,
    pub phase: String,
    /// It came out of the older app's archive.
    pub imported: bool,
    pub device_only: bool,
    /// The phone made it and sent it here.
    pub from_phone: bool,
    /// The phone may still be writing its notes.
    pub waiting: bool,
    pub title: Option<String>,
    /// Notes were written. A title does not say so: the phone gives every recording one.
    pub has_notes: bool,
    pub tldr: String,
    pub decisions: Vec<String>,
    pub actions: Vec<Action>,
    /// Saved roster and explicitly named speakers, never mentions in the text.
    pub participants: Vec<(Option<String>, String)>,
    /// What was said, in order, each with its start in milliseconds.
    pub said: Vec<(i64, String)>,
}

#[derive(Debug, Clone, Default)]
pub(in crate::desktop_chat) struct Action {
    pub who: String,
    pub what: String,
    pub due: Option<String>,
    /// The promise it became in the ledger, which holds its state and corrected date.
    pub receipt: Option<String>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_owned()
}

/// The to-dos of a recording the phone made. They stay in the phone's own record; the owner's are
/// in the ledger too, and `filed` names their promises.
fn phone_actions(relay: &Value) -> Vec<Action> {
    let saved = relay["wire"]["actionItemsJSON"].as_str();
    let saved = saved.and_then(|raw| STANDARD.decode(raw).ok());
    let items: Option<Vec<Value>> = saved.and_then(|raw| serde_json::from_slice(&raw).ok());
    // The phone writes an id in capitals, this Mac in small letters.
    let filed: HashMap<String, &Value> = relay["filed"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(id, item)| (id.to_lowercase(), &item["receipt"]))
        .collect();
    let items = items.unwrap_or_default();
    let actions = items.iter().map(|item| {
        let due = ["dueDay", "dueText"].map(|key| text(&item[key]));
        let due = due.into_iter().find(|due| !due.is_empty());
        let receipt = filed.get(&text(&item["id"]).to_lowercase());
        Action {
            who: text(&item["assigneeName"]),
            what: text(&item["text"]),
            due: due.filter(|_| item["dueCleared"] != true),
            receipt: receipt.and_then(|r| r.as_str()).map(str::to_owned),
        }
    });
    actions.filter(|a| !a.what.is_empty()).collect()
}

/// What the phone calls a recording nobody named.
const UNNAMED: &str = "Meeting";

impl Recording {
    fn parse(id: &str, v: &Value) -> Option<Self> {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let (notes, relay) = (&v["notes"], &v["relay"]);
        let written = !text(&notes["tldr"]).is_empty()
            || ["topics", "decisions", "promises"]
                .iter()
                .any(|key| !list(&notes[*key]).is_empty());
        let mut actions: Vec<Action> = list(&notes["promises"])
            .iter()
            .map(|p| Action {
                who: text(&p["who"]),
                what: text(&p["what"]),
                due: p["due"].as_str().map(str::to_owned),
                receipt: p["receipt"].as_str().map(str::to_owned),
            })
            .collect();
        if actions.is_empty() {
            actions = phone_actions(relay);
        }
        Some(Self {
            id: id.to_owned(),
            created_at: v["createdAt"].as_i64()?,
            duration_ms: v["durationMs"].as_i64().unwrap_or(0),
            phase: text(&v["phase"]),
            imported: !v["origin"].is_null(),
            device_only: v["deviceOnly"].as_bool().unwrap_or(false),
            // A recording of this Mac has a `relay` too, once the phone has edited it.
            from_phone: !relay.is_null() && relay["local_author"] != true,
            waiting: !relay["announce_by"].is_null(),
            title: [&notes["title"], &relay["wire"]["title"]]
                .map(text)
                .into_iter()
                .find(|t| !t.is_empty() && (relay.is_null() || t != UNNAMED)),
            has_notes: !notes.is_null() && (relay.is_null() || written),
            tldr: text(&notes["tldr"]),
            decisions: list(&notes["decisions"]).iter().map(text).collect(),
            actions,
            participants: list(&v["participants"])
                .iter()
                .map(|p| (p["personId"].as_str().map(str::to_owned), text(&p["name"])))
                .collect(),
            said: list(&v["segments"])
                .iter()
                .map(|s| (s["startMs"].as_i64().unwrap_or(0), text(&s["text"])))
                .filter(|(_, t)| !t.is_empty())
                .collect(),
        })
    }

    /// What is there once the work on it is over: its notes, or only its transcript. None while
    /// this Mac or the phone is still at it.
    pub fn outcome(&self) -> Option<&'static str> {
        let over = match self.phase.as_str() {
            "complete" | "transcriptReady" => !self.waiting,
            // Older versions called a recording failed when only its notes were missing.
            "failed" => !self.has_notes && !self.said.is_empty(),
            _ => false,
        };
        over.then_some(if self.has_notes {
            "notes"
        } else {
            "transcript"
        })
    }
}

pub(super) fn folder(state: &Path) -> PathBuf {
    state.join("meetings")
}

/// When a phone first reached this Mac. What it had recorded by then is its library, not news.
pub(super) fn phone_since(state: &Path) -> Option<i64> {
    let saved = std::fs::read(folder(state).join("phone-library.json")).ok()?;
    serde_json::from_slice(&saved).ok()
}

type Cached = ((SystemTime, Option<SystemTime>), Arc<Recording>);
/// Parsed once per saved version: a transcript is large and most turns read the same few.
static CACHE: LazyLock<Mutex<HashMap<PathBuf, Cached>>> = LazyLock::new(Default::default);

fn read(path: &Path, id: &str) -> Option<Arc<Recording>> {
    #[cfg(target_os = "macos")]
    let speakers = path.with_file_name(super::super::meetings::SPEAKERS_FILE);
    #[cfg(target_os = "macos")]
    let edited = speakers.metadata().and_then(|m| m.modified()).ok();
    #[cfg(not(target_os = "macos"))]
    let edited = None;
    let changed = (path.metadata().ok()?.modified().ok()?, edited);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, found)) = cache.get(path)
        && *at == changed
    {
        return Some(found.clone());
    }
    let v: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let mut recording = Recording::parse(id, &v)?;
    // Being invited is not having met.
    #[cfg(target_os = "macos")]
    {
        let names = edited.map(|_| super::super::meetings::confirmed_names(&v, &speakers));
        let (there, names) = super::super::meetings::attended(&v, names.unwrap_or_default());
        let mut there = there.into_iter();
        recording
            .participants
            .retain(|_| there.next() != Some(false));
        recording
            .participants
            .extend(names.into_iter().map(|name| (None, name)));
    }
    let found = Arc::new(recording);
    cache.insert(path.to_owned(), (changed, found.clone()));
    Some(found)
}

pub(super) fn one(state: &Path, id: &str) -> Option<Arc<Recording>> {
    let id = uuid::Uuid::parse_str(id).ok()?.to_string();
    read(&folder(state).join(&id).join("meeting.json"), &id)
}

/// Every readable recording, newest first.
pub(in crate::desktop_chat) fn all(state: &Path) -> Vec<Arc<Recording>> {
    let folder = folder(state);
    let mut rows: Vec<_> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| one(state, entry.ok()?.file_name().to_str()?))
        .collect();
    let kept: BTreeSet<PathBuf> = rows
        .iter()
        .map(|r| folder.join(&r.id).join("meeting.json"))
        .collect();
    CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|path, _| !path.starts_with(&folder) || kept.contains(path));
    rows.sort_by_key(|r| std::cmp::Reverse(r.created_at));
    rows
}

/// Recordings that are there and were not read into `rows`: damaged, or out of reach for a moment.
pub(in crate::desktop_chat) fn unread(
    state: &Path,
    rows: &[Arc<Recording>],
) -> std::io::Result<BTreeSet<String>> {
    let dir = match std::fs::read_dir(folder(state)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        dir => dir?,
    };
    let read: BTreeSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let mut out = BTreeSet::new();
    for entry in dir {
        let entry = entry?;
        let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<uuid::Uuid>().ok())
        else {
            continue;
        };
        let id = id.to_string();
        if !read.contains(id.as_str())
            && !matches!(entry.path().join("meeting.json").try_exists(), Ok(false))
        {
            out.insert(id);
        }
    }
    Ok(out)
}

pub(super) fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}…", flat.chars().take(max).collect::<String>().trim_end())
    }
}

/// `2026-12-22 (Tue) 09:30`: a date the agent can compare without guessing the weekday.
pub(super) fn when(at: i64, tz: &TimeZone) -> String {
    schedule::local_now(at, tz)
        .map(|z| z.strftime("%Y-%m-%d (%a) %H:%M").to_string())
        .unwrap_or_default()
}

fn stamp(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

// --- Which recording a message is about ------------------------------------------------------

const ABOUT: [&str; 15] = [
    "회의",
    "미팅",
    "녹음",
    "통화",
    "면담",
    "인터뷰",
    "대화",
    "meeting",
    "recording",
    "call",
    "sync",
    "standup",
    "interview",
    "conversation",
    "1:1",
];
/// Words that say when or ask for something, never what was talked about.
const PLAIN: [&str; 62] = [
    "오늘",
    "어제",
    "그제",
    "그저께",
    "아침",
    "오전",
    "오후",
    "점심",
    "저녁",
    "방금",
    "아까",
    "지난",
    "이번",
    "무슨",
    "뭐라고",
    "뭐였지",
    "얘기",
    "이야기",
    "내용",
    "정리",
    "요약",
    "알려줘",
    "해줘",
    "했지",
    "했어",
    "나온",
    "관련",
    "그거",
    "이거",
    "저거",
    "우리",
    "내가",
    "다시",
    "today",
    "yesterday",
    "morning",
    "afternoon",
    "evening",
    "tonight",
    "this",
    "that",
    "last",
    "what",
    "when",
    "where",
    "which",
    "about",
    "said",
    "say",
    "tell",
    "please",
    "summary",
    "summarize",
    "notes",
    "with",
    "from",
    "the",
    "and",
    "for",
    "did",
    "was",
    "were",
];
const PARTICLES: [&str; 21] = [
    "에서는",
    "으로는",
    "이라고",
    "에서",
    "으로",
    "까지",
    "부터",
    "라고",
    "에는",
    "은",
    "는",
    "이",
    "가",
    "을",
    "를",
    "에",
    "의",
    "와",
    "과",
    "도",
    "로",
];

/// The words of a message worth looking up, in lower case and without Korean particles.
pub(super) fn terms(message: &str) -> BTreeSet<String> {
    message
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .map(|word| {
            PARTICLES
                .iter()
                .filter_map(|p| word.strip_suffix(p))
                .find(|stem| stem.chars().count() >= 2)
                .unwrap_or(word)
                .to_owned()
        })
        .filter(|w| {
            let long = if w.is_ascii() { 3 } else { 2 };
            w.chars().count() >= long
                && !PLAIN.contains(&w.as_str())
                && !ABOUT.contains(&w.as_str())
        })
        .collect()
}

/// The recording a message points at: by a word of its title, else by saying "the meeting" with a
/// day or a part of the day, else the newest one when it only says "the meeting".
pub(super) fn focus(
    rows: &[Arc<Recording>],
    message: &str,
    now: i64,
    tz: &TimeZone,
) -> Option<Arc<Recording>> {
    let lower = message.to_lowercase();
    let words = terms(message);
    let titled = rows.iter().take(40).find(|r| {
        let title = r.title.as_deref().unwrap_or_default().to_lowercase();
        words.iter().any(|w| title.contains(w.as_str()))
    });
    let says = |list: &[&str]| list.iter().any(|w| lower.contains(w));
    if !says(&ABOUT) {
        return titled.cloned();
    }
    let today = schedule::local_now(now, tz).ok()?;
    let back = if says(&["그제", "그저께", "day before yesterday"]) {
        Some(2)
    } else if says(&["어제", "yesterday", "last night"]) {
        Some(1)
    } else if says(&[
        "오늘", "아침", "오전", "오후", "today", "this ", "방금", "아까",
    ]) {
        Some(0)
    } else {
        None
    };
    let hours = if says(&["아침", "오전", "morning"]) {
        0..13
    } else if says(&["오후", "점심", "afternoon"]) {
        12..19
    } else if says(&["저녁", "밤", "evening", "tonight", "night"]) {
        17..24
    } else {
        0..24
    };
    let on = |r: &Recording| -> Option<(i32, i8)> {
        let at: Zoned = schedule::local_now(r.created_at, tz).ok()?;
        let days = (today.date() - at.date()).get_days();
        Some((days, at.hour()))
    };
    let timed = rows.iter().find(|r| {
        let Some((days, hour)) = on(r) else {
            return false;
        };
        back.is_none_or(|b| days == b) && hours.contains(&hour)
    });
    match (titled, back.is_some() || hours != (0..24)) {
        // "This morning" is more exact than a word that also happens to be in some title.
        (_, true) if timed.is_some() => timed.cloned(),
        (Some(found), _) => Some(found.clone()),
        (None, false) => rows.first().cloned(),
        (None, true) => None,
    }
}

// --- What was said ---------------------------------------------------------------------------

pub(super) struct Passage {
    pub recording: Arc<Recording>,
    pub text: String,
}

const PASSAGE: usize = 260;

/// Transcript passages that hold the message's words, best first: at most `max`, three from one
/// recording. More of the words in one place ranks higher, then the newer recording.
pub(super) fn passages(rows: &[Arc<Recording>], message: &str, max: usize) -> Vec<Passage> {
    let words = terms(message);
    if words.is_empty() {
        return vec![];
    }
    let mut found: Vec<(usize, usize, usize)> = vec![];
    for (row, recording) in rows.iter().enumerate() {
        for (line, (_, text)) in recording.said.iter().enumerate() {
            let text = text.to_lowercase();
            let hits = words.iter().filter(|w| text.contains(w.as_str())).count();
            if hits > 0 {
                found.push((hits, row, line));
            }
        }
    }
    found.sort_by_key(|(hits, row, line)| (std::cmp::Reverse(*hits), *row, *line));
    let mut out: Vec<Passage> = vec![];
    let mut taken: Vec<(usize, usize)> = vec![];
    for (_, row, line) in found {
        if out.len() == max {
            break;
        }
        // Lines next to one already quoted are in its passage.
        let near = |(r, l): &&(usize, usize)| *r == row && l.abs_diff(line) <= 2;
        if taken.iter().any(|t| near(&t)) || taken.iter().filter(|(r, _)| *r == row).count() == 3 {
            continue;
        }
        taken.push((row, line));
        out.push(Passage {
            recording: rows[row].clone(),
            text: quote(&rows[row].said, line),
        });
    }
    out
}

/// The line and what followed it, with where in the recording it was said.
fn quote(said: &[(i64, String)], line: usize) -> String {
    let words = said[line..said.len().min(line + 3)]
        .iter()
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    format!("[{}] {}", stamp(said[line].0), clip(&words, PASSAGE))
}

/// Lines spread over the whole transcript, for a recording that has no notes yet.
pub(super) fn sample(recording: &Recording, max: usize) -> Vec<String> {
    let said = &recording.said;
    let lines = said.len().min((max / 80).max(1));
    let mut out = vec![];
    let mut size = 0;
    for i in 0..lines {
        let line = &said[i * said.len() / lines];
        let text = format!("[{}] {}", stamp(line.0), clip(&line.1, 160));
        size += text.chars().count();
        if size > max {
            break;
        }
        out.push(text);
    }
    out
}

#[cfg(test)]
#[path = "recordings_tests.rs"]
mod tests;
