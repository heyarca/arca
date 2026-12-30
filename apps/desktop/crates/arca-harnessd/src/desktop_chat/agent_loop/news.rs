//! What a message Arca starts may use: for every event a small piece of evidence, built when the
//! message is written so it is never older than that. It becomes JSON the model reads as data.
use super::super::brain::{Memory, hash};
use super::super::captain;
use super::super::*;
use super::blocks::Reason;
use super::context::{local_time, todo_line};
use super::promises::Signals;
use super::recordings::{self, Recording, clip, when};
use crate::desktop_chat::briefing::events::{Event, EventKind, Told};
use crate::desktop_chat::briefing::evidence::{BriefingSource, ExternalEvidence, SourceChannel};
use crate::desktop_chat::briefing::records::{self, Commitment};
use crate::desktop_chat::briefing::store::{Store, StoreError};
use crate::desktop_chat::briefing::{BriefingSettings, schedule};
use arca_brain::PromiseStatus;
use jiff::tz::TimeZone;
use std::collections::{BTreeSet, HashMap};

pub(super) const HOUR: i64 = 3_600_000;
pub(super) const DAY: i64 = 24 * HOUR;
/// Recordings and tasks told in detail in one message; the rest are named.
const DETAILED: usize = 4;

#[derive(Default)]
pub(super) struct News {
    /// One entry per event, as the model reads it.
    pub data: Vec<Value>,
    pub reasons: Vec<Reason>,
    pub told: Told,
    /// Dates to recheck after writing, independent of what suppresses a later message.
    pub checked: Vec<(String, String)>,
    /// Addresses the evidence itself names. A message may show no other.
    pub links: BTreeSet<String>,
    /// Events there is nothing left to say about, with why.
    pub gone: Vec<(String, &'static str)>,
}

impl News {
    fn add(&mut self, data: Value, kind: EventKind, title: Option<String>, outcome: Option<&str>) {
        links_in(&data, &mut self.links);
        self.data.push(data);
        self.reasons.push(Reason {
            kind: kind.as_str().into(),
            title,
            outcome: outcome.map(str::to_owned),
        });
    }
}

/// `http` and `https` addresses anywhere in the evidence.
fn links_in(data: &Value, out: &mut BTreeSet<String>) {
    match data {
        Value::String(text) => out.extend(addresses(text)),
        Value::Array(list) => list.iter().for_each(|v| links_in(v, out)),
        Value::Object(map) => map.values().for_each(|v| links_in(v, out)),
        _ => {}
    }
}

pub(super) fn addresses(text: &str) -> impl Iterator<Item = String> + '_ {
    static URL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"https?://[^\s<>()\[\]"'`]+"#).expect("valid address pattern")
    });
    URL.find_iter(text).map(|m| bare(m.as_str()))
}

/// An address without the punctuation of the sentence around it.
pub(super) fn bare(address: &str) -> String {
    address
        .trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_', '/'])
        .to_owned()
}

// --- Recordings ------------------------------------------------------------------------------

/// The ledger's word on an action item.
struct Saved {
    open: bool,
    /// The date as it was corrected.
    due: Option<String>,
    /// The person owes it, by whatever name the recording has for them.
    theirs: bool,
    unclear: bool,
    person: Option<String>,
}
#[derive(Default)]
pub(super) struct Ledger(HashMap<String, Saved>);

impl Ledger {
    pub(super) fn read(
        memory: &Memory,
        names: &[String],
        now: i64,
        tz: &TimeZone,
        recordings: &[Arc<Recording>],
    ) -> Result<(Vec<Commitment>, Self)> {
        let rows = memory
            .store
            .list_promises(None)
            .map_err(|_| Failure("could not read promises"))?;
        let reviews = memory.review_ids();
        let titles: HashMap<_, _> = recordings
            .iter()
            .map(|r| (r.id.as_str(), &r.title))
            .collect();
        let open = match reviews.as_ref() {
            Some(ids) => records::visible_commitments(memory, names, now, &rows, ids, |id| {
                (*titles.get(id.to_lowercase().as_str())?).clone()
            })?,
            None => vec![],
        };
        let mut ledger = Self::default();
        for p in rows {
            let theirs = p.promisor_id == memory.owner;
            let person = if theirs {
                None
            } else {
                memory
                    .store
                    .get_entity(&p.promisor_id)
                    .ok()
                    .filter(|e| e.kind == arca_brain::EntityKind::Person)
                    .map(|e| e.display_name)
            };
            ledger.0.insert(
                p.id.clone(),
                Saved {
                    open: matches!(p.status, PromiseStatus::Open | PromiseStatus::Snoozed),
                    due: p.due_at.map(|at| when(at, tz)).or(p.due_local_date),
                    theirs,
                    unclear: reviews.as_ref().is_none_or(|ids| ids.contains(&p.id))
                        || (!theirs && person.is_none()),
                    person,
                },
            );
        }
        Ok((open, ledger))
    }

    /// Both the recording announcement and a later chat turn use the answer,
    /// even when the original extraction still says "Me".
    pub(super) fn action<'a>(
        &'a self,
        a: &'a recordings::Action,
        names: &[String],
    ) -> Option<(&'a str, Option<&'a str>)> {
        let Some(saved) = a.receipt.as_ref().and_then(|id| self.0.get(id)) else {
            let who = if a.receipt.is_some() || records::mine(&a.who, names) == Some(true) {
                ""
            } else {
                &a.who
            };
            return Some((who, a.due.as_deref()));
        };
        if !saved.open {
            return None;
        }
        let who = if saved.unclear {
            ""
        } else if saved.theirs {
            "the owner"
        } else {
            saved.person.as_deref().unwrap_or(&a.who)
        };
        Some((who, saved.due.as_deref()))
    }
}

fn recording(
    r: &Recording,
    names: &[String],
    ledger: &Ledger,
    tz: &TimeZone,
    checked: &[(String, String)],
) -> Value {
    let (mut mine, mut others, mut unclear) = (vec![], vec![], vec![]);
    for a in &r.actions {
        if a.receipt
            .as_ref()
            .is_some_and(|id| checked.iter().any(|(other, _)| id == other))
        {
            continue;
        }
        let Some((who, due)) = ledger.action(a, names) else {
            continue;
        };
        let mut item = json!({"what":clip(&a.what, 200),"due":due});
        if who.is_empty() {
            unclear.push(item);
        } else if a
            .receipt
            .as_ref()
            .and_then(|id| ledger.0.get(id))
            .is_some_and(|s| s.theirs)
        {
            mine.push(item);
        } else {
            item["who"] = json!(who);
            others.push(item);
        }
    }
    unclear.truncate(6);
    mine.truncate(6);
    others.truncate(4);
    let mut row = json!({"title":r.title,"recordedAt":when(r.created_at, tz),"theirToDos":mine,
        "otherPeoplesToDos":others,"unclearWhose":unclear,"minutes":(r.duration_ms + 30_000) / 60_000});
    if r.has_notes {
        let decisions = r.decisions.iter().take(4).map(|d| clip(d, 160));
        row["event"] = json!("a recording finished and its notes are ready");
        row["summary"] = json!(clip(&r.tldr, 700));
        row["decisions"] = decisions.collect();
    } else {
        row["event"] =
            json!("a recording finished; only its transcript is saved, there are no notes yet");
        row["saidInIt"] = json!(recordings::sample(r, 1_600));
    }
    row
}

// --- Dates -----------------------------------------------------------------------------------

pub(super) const MAX_DATES: usize = 8;

pub(super) fn due_window(c: &Commitment) -> Option<(i64, i64)> {
    let at = c.at?;
    (c.mine == Some(true)).then(|| {
        (
            at.saturating_sub(DAY),
            at.saturating_add(super::promises::LONG_OVERDUE),
        )
    })
}

/// What is due for the morning: theirs, overdue by up to a week or due within a
/// day, and not told before with this date.
fn due_today<'a>(open: &'a [Commitment], store: &Store, now: i64) -> Vec<&'a Commitment> {
    open.iter()
        .filter(|c| due_window(c).is_some_and(|(start, end)| (start..end).contains(&now)))
        .filter(|c| !store.dedup_seen(&c.id, &c.revision).unwrap_or(true))
        .take(MAX_DATES)
        .collect()
}

/// What needs a word during the day because nothing told it yet: a time within three hours, or a
/// date that is today, from four in the afternoon.
pub(super) fn due_soon<'a>(
    open: &'a [Commitment],
    store: &Store,
    now: i64,
    tz: &TimeZone,
) -> Vec<&'a Commitment> {
    let late = schedule::local_now(now, tz).is_ok_and(|z| z.hour() >= 16);
    open.iter()
        .filter(|c| c.mine == Some(true))
        .filter(|c| {
            c.at.is_some_and(|at| {
                let soon = if c.day.is_some() {
                    late && at <= now + 8 * HOUR
                } else {
                    at <= now + 3 * HOUR
                };
                at > now && soon
            })
        })
        .filter(|c| !store.dedup_seen(&c.id, &c.revision).unwrap_or(true))
        .take(5)
        .collect()
}

fn due_items(due: &[&Commitment], tz: &TimeZone, told: &mut Told) -> Vec<String> {
    let known = |t: &Told, c: &Commitment| t.deadlines.iter().any(|(id, _)| *id == c.id);
    for c in due {
        if !known(told, c) {
            told.deadlines.push((c.id.clone(), c.revision.clone()));
        }
    }
    due.iter()
        .map(|c| todo_line(c, tz).trim_start_matches("- ").to_owned())
        .collect()
}

// --- The morning -----------------------------------------------------------------------------

/// Runs that ended in other T3 threads since `since`: title, project, how and when.
async fn finished_threads(s: &App, since: i64) -> Vec<Value> {
    let shell = match s.engine().await {
        Ok(engine) => engine.read("/api/orchestration/shell").await,
        Err(e) => Err(e),
    };
    let Ok(shell) = shell else { return vec![] };
    let book = captain::load(&s.state);
    let handed: BTreeSet<&str> = book
        .runs
        .iter()
        .flat_map(|r| &r.tasks)
        .filter_map(|t| t.thread_id.as_deref())
        .chain(book.main.as_deref())
        .collect();
    let mut rows = shell_rows(&shell, &s.hidden()).unwrap_or_default();
    rows.retain(|t| {
        let run = &t["latestRun"];
        let ended = run["completedAt"].as_str().and_then(schedule::parse_iso);
        t["system"] != true
            && t["lineage"]["relationshipToParent"] != "subagent"
            && !t["id"].as_str().is_none_or(|id| handed.contains(id))
            && matches!(run["status"].as_str(), Some("completed" | "failed"))
            && ended.is_some_and(|at| at > since)
    });
    rows.sort_by(|a, b| {
        let at = |v: &Value| v["latestRun"]["completedAt"].as_str().map(str::to_owned);
        at(b).cmp(&at(a))
    });
    rows.truncate(6);
    rows
}

struct Morning<'a> {
    now: i64,
    tz: &'a TimeZone,
    since: i64,
    threads: &'a [Value],
    external: &'a ExternalEvidence,
    recordings: &'a [Arc<Recording>],
    signals: &'a Signals,
    /// Other events told in the same message.
    others: usize,
}

fn morning(
    s: &Service,
    settings: &BriefingSettings,
    open: &[Commitment],
    store: &Store,
    m: &Morning<'_>,
    news: &mut News,
) -> Option<Value> {
    let (now, tz) = (m.now, m.tz);
    let due = due_items(&due_today(open, store, now), tz, &mut news.told);
    news.checked.extend_from_slice(&news.told.deadlines);
    let (waiting, fading) = m.signals.morning(open, store, m.others, now, tz, news);
    let told_already = |id: String| {
        let event = store.event(&id).ok().flatten();
        event.is_some_and(|e| e.status == "said")
    };
    let recordings: Vec<Value> = m.recordings
        .iter()
        .filter(|r| r.created_at > m.since && r.outcome().is_some())
        .take(6)
        .map(|r| {
            let told = ["notes", "transcript"].iter().any(|o| told_already(format!("recording:{}:{o}", r.id)));
            json!({"title":r.title,"recordedAt":when(r.created_at, tz),"summary":clip(&r.tldr, 200),"toldAlready":told})
        })
        .collect();
    let book = captain::load(&s.state);
    let mut work: Vec<Value> = vec![];
    for run in book.runs.iter().rev() {
        for (index, t) in run.tasks.iter().enumerate() {
            if t.ended_at.is_some_and(|at| at > m.since) && t.status != "stopped" && work.len() < 6
            {
                work.push(json!({"title":t.title,"status":t.status,"result":t.summary.as_deref().map(|s| clip(s, 200)),
                    "toldAlready":told_already(format!("task:{}:{index}", run.id))}));
            }
        }
    }
    work.extend(m.threads.iter().map(|t| {
        json!({"title":t["title"],"project":t["projectTitle"],"status":t["latestRun"]["status"],
            "endedAt":local_time(&t["latestRun"]["completedAt"], tz)})
    }));
    let mut fresh = |source: &BriefingSource| {
        let print = hash(&format!(
            "{}\n{}",
            source.url.as_deref().unwrap_or(&source.id),
            source.excerpt
        ));
        let new = store
            .content_seen(std::slice::from_ref(&print))
            .is_ok_and(|seen| seen.is_empty());
        if new {
            news.told.content.push(print);
        }
        new
    };
    let interests = records::interests(&s.memory, settings, now);
    let interests: Vec<&BriefingSource> = interests.iter().filter(|c| fresh(c)).take(4).collect();
    let web = |c: SourceChannel| m.external.sources.iter().filter(move |s| s.kind == c);
    let news: Vec<&BriefingSource> = web(SourceChannel::Web)
        .filter(|c| fresh(c))
        .take(5)
        .collect();
    let new = |list: &[Value]| list.iter().any(|v| v["toldAlready"] != true);
    let today = schedule::local_now(now, tz).ok()?;
    let date = schedule::local_date_string(&today);
    let diary = records::diary(&s.memory, settings, &date, now);
    let weather = web(SourceChannel::Weather).next();
    if due.is_empty()
        && waiting.is_empty()
        && fading.is_empty()
        && !new(&recordings)
        && !new(&work)
        && interests.is_empty()
        && news.is_empty()
        && diary.is_none()
        && weather.is_none()
    {
        return None;
    }
    let short = |c: &&BriefingSource| json!({"title":clip(&c.title, 120),"text":clip(&c.excerpt, 240),"address":c.url});
    Some(
        json!({"event":"it is morning","due":due,"waitingFor":waiting,"maybeDone":fading,"recordingsSinceYesterday":recordings,"workInOtherThreads":work,
        "yesterday":diary.map(|d| clip(&d.excerpt, 700)),"aboutTheirInterests":interests.iter().map(short).collect::<Vec<_>>(),
        "weather":weather.map(|w| json!({"place":w.title,"now":w.excerpt})),"news":news.iter().map(short).collect::<Vec<_>>()}),
    )
}

// --- Work that ended -------------------------------------------------------------------------

fn work(run: &captain::Run, t: &captain::Task) -> Value {
    let minutes = t.started_at.zip(t.ended_at).map(|(a, b)| (b - a) / 60_000);
    let failed = t.status == "failed";
    let what = if failed {
        "work the person asked for failed"
    } else {
        "work the person asked for is done"
    };
    let mut row = json!({"event":what,"title":t.title,"theyAskedFor":clip(&t.task, 600),"minutes":minutes,
        "commit":t.commit,"filesAndCommands":t.work});
    // Line breaks carry meaning in a report.
    let result: String = t
        .summary
        .as_deref()
        .unwrap_or_default()
        .chars()
        .take(2_400)
        .collect();
    row[if failed { "whyItFailed" } else { "itsReport" }] = json!(result);
    if run.tasks.len() > 1 {
        let done = run.tasks.iter().filter(|t| t.status == "done").count();
        row["partOf"] = json!(format!(
            "{} ({done} of {} parts done)",
            run.title,
            run.tasks.len()
        ));
    }
    row
}

// --- All of it -------------------------------------------------------------------------------

/// The evidence for `events`, read now. Events whose recording or task is gone say nothing.
pub(super) async fn gather(
    s: &App,
    settings: &BriefingSettings,
    events: &[Event],
    now: i64,
) -> Result<News> {
    const FAILED: Failure = Failure("could not read the evidence for a message");
    let unread = |e: StoreError| {
        eprintln!("Arca loop: {}", e.0);
        FAILED
    };
    let tz = settings.zone().map_err(|_| Failure("invalid timezone"))?;
    let morning_due = events.iter().any(|e| e.kind == EventKind::Morning);
    let (mut since, mut external, mut threads) = (now - DAY, ExternalEvidence::default(), vec![]);
    if morning_due {
        {
            let mut store = s.briefing.store.lock().map_err(|_| FAILED)?;
            let last = store.last_morning().map_err(unread)?;
            since = last.unwrap_or(since).max(now - 7 * DAY);
            since = since.max(store.baseline(now).map_err(unread)?);
        }
        let sources = s.briefing.sources();
        external = sources
            .collect(&settings.sources, settings.weather.as_ref(), now)
            .await;
        threads = finished_threads(s, since).await;
    }
    let (s, settings, mut events) = (s.clone(), settings.clone(), events.to_vec());
    let read = move || {
        let names = records::owner_names(&s.state, &s.memory, &settings);
        let needs_people = morning_due || events.iter().any(|e| e.kind == EventKind::Recording);
        let rows = recordings::all(&s.state);
        let (open, ledger) = Ledger::read(&s.memory, &names, now, &tz, &rows)?;
        let signals = if needs_people && !open.is_empty() {
            Signals::read(&s.memory, &names, &rows)
        } else {
            Signals::default()
        };
        // Reserve morning and deadline items before mentioning older promises in a recording.
        events.sort_by_key(|e| match e.kind {
            EventKind::Morning => 0,
            EventKind::Deadline => 1,
            _ => 2,
        });
        let book = captain::load(&s.state);
        let store = s.briefing.store.lock().map_err(|_| FAILED)?;
        let mut news = News::default();
        let (mut heard, mut tasks) = (BTreeSet::new(), 0);
        let mut morning_read = false;
        let mut counted_recordings = BTreeSet::new();
        let others = events
            .iter()
            .filter(|e| match e.kind {
                EventKind::Morning => false,
                EventKind::Recording => {
                    rows.iter().any(|r| r.id == e.subject) && counted_recordings.insert(&e.subject)
                }
                _ => true,
            })
            .count();
        let fresh: BTreeSet<String> = events
            .iter()
            .filter(|e| e.kind == EventKind::Recording)
            .map(|e| e.subject.to_lowercase())
            .collect();
        for e in &events {
            match e.kind {
                EventKind::Recording => match rows.iter().find(|r| r.id == e.subject) {
                    None => news.gone.push((e.id.clone(), "deleted")),
                    // Its transcript and its notes waited together: one piece of news.
                    Some(r) if !heard.insert(r.id.clone()) => {}
                    Some(r) if heard.len() > DETAILED => news.add(
                        json!({"event":"another recording finished","title":r.title,"recordedAt":when(r.created_at, &tz)}),
                        e.kind, r.title.clone(), None,
                    ),
                    Some(r) => {
                        let mut data = recording(r, &names, &ledger, &tz, &news.checked);
                        data["stillOpenWithThem"] = json!(signals.with_them(r, &fresh, &open, &tz, &mut news));
                        news.add(data, e.kind, r.title.clone(), Some(if r.has_notes { "notes" } else { "transcript" }));
                    }
                },
                EventKind::Task => match book.part(&e.subject) {
                    Some((run, t)) if matches!(t.status.as_str(), "done" | "failed") => {
                        tasks += 1;
                        let data = if tasks > DETAILED {
                            json!({"event":"other work ended","title":t.title,"status":t.status})
                        } else {
                            work(run, t)
                        };
                        news.add(data, e.kind, Some(t.title.clone()), Some(&t.status));
                    }
                    _ => news.gone.push((e.id.clone(), "deleted")),
                },
                EventKind::Deadline => {
                    let mut due = due_soon(&open, &store, now, &tz);
                    due.retain(|c| !news.checked.iter().any(|(id, _)| *id == c.id));
                    if due.is_empty() {
                        news.gone.push((e.id.clone(), "nothingNew"));
                        continue;
                    }
                    let title = due.first().map(|c| clip(&c.what, 80));
                    news.checked.extend(due.iter().map(|c| (c.id.clone(), c.revision.clone())));
                    let items = due_items(&due, &tz, &mut news.told);
                    news.add(json!({"event":"something is due soon","due":items}), e.kind, title, None);
                }
                EventKind::Morning => {
                    if morning_read { continue }
                    morning_read = true;
                    let m = Morning { now, tz: &tz, since, threads: &threads, external: &external, recordings: &rows, signals: &signals, others };
                    match morning(&s, &settings, &open, &store, &m, &mut news) {
                        Some(data) => news.add(data, e.kind, None, None),
                        None => news.gone.push((e.id.clone(), "nothingNew")),
                    }
                }
            }
        }
        Ok(news)
    };
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
#[path = "news_tests.rs"]
mod tests;
