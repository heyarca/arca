//! Arca's one agent loop. The main chat is the conversation; this module makes Arca speak first in
//! it and come back with results.
//!
//! - What happens (a recording finished, the morning, a deadline, a task ended) becomes an event in
//!   a durable queue (`briefing/events.rs`).
//! - While the main chat is idle, everything that waits is told in one message (`news.rs` gathers
//!   the evidence, `speak.rs` writes). The chat's own model writes it where it can only write: in
//!   a call without tools, or in a throwaway thread that may use none (`draft.rs`). So other
//!   people's words in the evidence cannot make Arca act, and never reach the main thread.
//! - The person answers in their own words. That turn runs in the engine with the context from
//!   `context.rs`; work its reply hands off (`tasks.rs`) comes back here as the next event.
//!
//! `docs/agent-loop.md` describes the whole loop, with what the clients show.
#[cfg(target_os = "macos")]
pub(super) mod agenda;
mod blocks;
mod context;
mod draft;
#[cfg(test)]
mod fixture;
mod main_chat;
pub(super) mod models;
mod news;
mod owner;
pub(super) mod promises;
pub(super) mod recordings;
mod speak;
mod tasks;

pub(super) use blocks::{Kind, choices_as_text, task_blocks, visible, without_connect};
pub(super) use context::context;
pub(super) use main_chat::{
    Picked, claim_main, forget, is_main, messages, model as main_model, one_line, open_main,
    own_message, pick, pick_for, pick_model, show_main, show_row,
};
pub(super) use owner::{is_owner, normalize as normalize_name, only_owner};
pub(super) use tasks::{
    End, Job, ended_work, follow_job, label_work, launch, open_turn, progress, settle_turn,
    task_text, turn_ended, without_rules, working_on,
};

use super::briefing::events::{ArcaMessage, Event, EventKind};
use super::briefing::records;
use super::briefing::schedule;
use super::briefing::store::{self, Store, StoreError, StoreResult};
use super::briefing::{BriefingApp, BriefingSettings};
use super::*;
use jiff::ToSpan;
use jiff::tz::TimeZone;
use news::{DAY, HOUR, News};
use speak::{Silent, Way};

const TICK: Duration = Duration::from_secs(60);
/// A recording that waited longer than this is not news any more.
const RECORDING_NEWS: i64 = 3 * DAY;
const TASK_NEWS: i64 = 7 * DAY;
/// Minutes between tries when writing fails. After the last one the event is given up.
const RETRY_MINUTES: [i64; 7] = [1, 5, 15, 60, 120, 240, 480];
/// Looks for a model that can write before waiting for the list of models to have one.
const LOOKS: u32 = 3;
/// Looks at a list of models the engine is still checking. Its own look at a sign-in takes up to 20
/// seconds, and only then is it known whether a model bills by use.
const CHECKS: u32 = 40;
const CHECK_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 500 });
/// Events the person asked for in Settings ("Send now").
const ASKED: &str = "morning:ask:";

// --- Who has the word ------------------------------------------------------------------------

/// Who is talking in the main chat. A person's message always goes first: it waits for nothing,
/// and a message Arca was still writing when it arrived is thrown away.
#[derive(Default)]
pub(super) struct Conversation {
    talk: std::sync::Mutex<Talk>,
    // There is one main thread. Hold the FIFO only through storage, never through a reply.
    pub(super) sending: Arc<tokio::sync::Mutex<()>>,
    pub(super) waiting: std::sync::Mutex<Vec<std::sync::Weak<turns::PendingSend>>>,
}

#[derive(Default)]
struct Talk {
    /// The person's messages whose turns are still going.
    open: usize,
    /// All of their messages since this daemon started.
    said: u64,
    /// The last looks for a model that can write found none: why, and how many there were.
    mute: Option<(Silent, u32)>,
}

impl Conversation {
    fn talk(&self) -> std::sync::MutexGuard<'_, Talk> {
        self.talk.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How much the person has said, while none of their turns is going.
    fn idle(&self) -> Option<u64> {
        let talk = self.talk();
        (talk.open == 0).then_some(talk.said)
    }

    /// Runs `post` unless the person spoke since `idle` returned `said`. A message that arrives
    /// during `post` waits for it and then finds Arca's message already in place.
    fn if_still<T>(&self, said: u64, post: impl FnOnce() -> T) -> Option<T> {
        let talk = self.talk();
        (talk.open == 0 && talk.said == said).then(post)
    }

    fn mute(&self) -> Option<(Silent, u32)> {
        self.talk().mute
    }

    fn set_mute(&self, why: Option<Silent>) {
        let mut talk = self.talk();
        let looks = talk.mute.map_or(0, |(_, looks)| looks);
        talk.mute = why.map(|why| (why, looks + 1));
    }
}

/// The person's turn in the main chat, from their message until its reply is done.
pub(super) struct PersonTurn(BriefingApp);

pub(super) fn person_turn(b: &BriefingApp) -> PersonTurn {
    let mut talk = b.conversation.talk();
    talk.open += 1;
    talk.said += 1;
    PersonTurn(b.clone())
}

impl Drop for PersonTurn {
    fn drop(&mut self) {
        self.0.conversation.talk().open -= 1;
        // What waited for the person goes out now.
        self.0.notify.notify_one();
    }
}

/// What keeps Arca from writing in the main chat, as the last list of models has it and Settings
/// shows it. A sign-in the engine still looks at keeps it only for a moment, so that is nothing.
pub(super) fn silent(s: &Service) -> Option<&'static str> {
    let Some(catalog) = s.idle.catalog() else {
        let mute = s.briefing.conversation.mute();
        return mute.and_then(|(why, _)| why.as_str());
    };
    let own = main_chat::model(s);
    let own = own
        .as_ref()
        .map(|m| (m.provider.as_str(), m.model.as_str()));
    let tool_free = turns::require_toolless(&s.binary).is_ok();
    let picked = captain::load(&s.state).picked;
    let on = own.map(|own| picked.as_ref().map_or(own, Picked::model));
    let way = speak::way(&catalog, on, picked.as_ref(), tool_free);
    way.err().and_then(Silent::as_str)
}

// --- What happens ----------------------------------------------------------------------------

fn failed(e: StoreError) -> Failure {
    Failure(e.0)
}

fn stored<T>(b: &BriefingApp, f: impl FnOnce(&mut Store) -> StoreResult<T>) -> Result<T> {
    let mut store = b
        .store
        .lock()
        .map_err(|_| Failure("the event queue is unavailable"))?;
    f(&mut store).map_err(failed)
}

/// The work on a recording is over, whether this Mac or the phone made it. One that failed is the
/// recording alert's business.
pub(super) fn recording_finished(s: &Service, id: uuid::Uuid, outcome: &str) {
    if !matches!(outcome, "notes" | "transcript") {
        return;
    }
    let id = id.to_string();
    let Some(recording) = recordings::one(&s.state, &id).filter(|r| !r.imported) else {
        return;
    };
    let b = &s.briefing;
    let now = b.clock().now_ms();
    let added = stored(b, |store| {
        // Nothing from before this profile's first start is news.
        if recording.created_at < store.baseline(now)?.max(now - RECORDING_NEWS) {
            return Ok(false);
        }
        let event = |outcome: &str| format!("recording:{id}:{outcome}");
        // Notes that the phone sends after its recording was told are not news again.
        if recording.from_phone
            && (store.event(&event("notes"))?.is_some()
                || store.event(&event("transcript"))?.is_some())
        {
            return Ok(false);
        }
        store.add_event(&event(outcome), EventKind::Recording, &id, now)
    });
    wake(b, added);
}

/// A part of a run ended by itself: Arca reports it.
pub(super) fn task_ended(s: &App, run: &captain::Run, index: usize) {
    let ended = |t: &&captain::Task| matches!(t.status.as_str(), "done" | "failed");
    let Some(task) = run.tasks.get(index).filter(ended) else {
        return;
    };
    let b = &s.briefing;
    let now = b.clock().now_ms();
    let subject = format!("{}:{index}", run.id);
    let added = stored(b, |store| {
        store.add_event(&format!("task:{subject}"), EventKind::Task, &subject, now)
    });
    if let (Ok(true), "done", Some(message)) = (&added, task.status.as_str(), &run.asked_in) {
        let (main, message) = (run.main.clone(), message.clone());
        tokio::spawn(asks::after_task(s.clone(), main, message, task.clone()));
    }
    wake(b, added);
}

fn wake(b: &BriefingApp, added: Result<bool>) {
    match added {
        Ok(true) => b.notify.notify_one(),
        Ok(false) => {}
        Err(e) => eprintln!("Arca loop: an event was not saved ({})", e.0),
    }
}

/// "Send now" in Settings: a morning message, whatever the hour. The same command is one event.
pub(super) fn ask_morning(b: &BriefingApp, command: &str) -> Result<Event> {
    let now = b.clock().now_ms();
    let id = format!("{ASKED}{command}");
    let event = stored(b, |store| {
        store.add_event(&id, EventKind::Morning, "now", now)?;
        store.event(&id)
    })?;
    event.ok_or(Failure("the event queue is unavailable"))
}

/// When the morning message of `date` is due: its time, or the end of the quiet hours around it.
fn morning_due(settings: &BriefingSettings, date: jiff::civil::Date, tz: &TimeZone) -> Option<i64> {
    let time = |text: &str| schedule::parse_hh_mm(text).ok();
    let due = schedule::at_local(date, time(&settings.morning_time)?, tz).ok()?;
    let (start, end) = (time(&settings.quiet_start)?, time(&settings.quiet_end)?);
    let due = schedule::push_out_of_quiet(due, start, end).ok()?;
    Some(due.timestamp().as_millisecond())
}

/// The morning whose time has come and is not over: its date and when it was due.
fn this_morning(settings: &BriefingSettings, now: i64, tz: &TimeZone) -> Option<(String, i64)> {
    let today = schedule::local_now(now, tz).ok()?.date();
    let window = schedule::CATCH_UP_HOURS * HOUR;
    [today.yesterday().ok()?, today]
        .into_iter()
        .filter_map(|date| Some((date.to_string(), morning_due(settings, date, tz)?)))
        .find(|(_, due)| (*due..*due + window).contains(&now))
}

/// The next morning message, for Settings.
pub(super) fn next_morning(settings: &BriefingSettings, now: i64) -> Option<i64> {
    if !settings.enabled {
        return None;
    }
    let tz = settings.zone().ok()?;
    let today = schedule::local_now(now, &tz).ok()?.date();
    (0..3).find_map(|n| {
        let date = today.checked_add(n.days()).ok()?;
        morning_due(settings, date, &tz).filter(|due| *due > now)
    })
}

/// Queues the morning and the deadline nudge once their time has come.
fn queue_due(s: &App, settings: &BriefingSettings, now: i64) -> Result<()> {
    if !settings.enabled {
        return Ok(());
    }
    let b = &s.briefing;
    let tz = settings.zone().map_err(|_| Failure("invalid timezone"))?;
    let today = schedule::local_now(now, &tz).map_err(|_| Failure("invalid clock"))?;
    let morning = this_morning(settings, now, &tz);
    // The first start does not catch up on a morning that was already over.
    let baseline = stored(b, |store| store.baseline(now))?;
    if let Some((date, _)) = morning.filter(|(_, due)| *due >= baseline) {
        let id = format!("morning:{date}");
        stored(b, |store| {
            store.add_event(&id, EventKind::Morning, &date, now)
        })?;
    }
    let started = morning_due(settings, today.date(), &tz).is_some_and(|due| due <= now);
    let date = schedule::local_date_string(&today);
    let id = format!("deadline:{date}");
    if !settings.deadline_nudges || !started || stored(b, |store| store.event(&id))?.is_some() {
        return Ok(());
    }
    let names = records::owner_names(&s.state, &b.memory, settings);
    let open = records::commitments(&b.memory, &names, now)?;
    stored(b, |store| {
        if !news::due_soon(&open, store, now, &tz).is_empty() {
            store.add_event(&id, EventKind::Deadline, &date, now)?;
        }
        Ok(())
    })
}

// --- The loop --------------------------------------------------------------------------------

pub(super) fn spawn(
    b: &BriefingApp,
) -> (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<()>,
) {
    let (stop, mut stopped) = tokio::sync::watch::channel(false);
    let b = b.clone();
    let task = tokio::spawn(async move {
        let Some(s) = b.app() else { return };
        catch_up(&s).await;
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = stopped.changed() => return,
                _ = tick.tick() => {}
                () = b.notify.notified() => {}
            }
            if let Err(e) = pass(&s).await {
                eprintln!("Arca loop: {}", e.0);
            }
        }
    });
    (stop, task)
}

/// What a stop in between may have missed: events that were not queued, tasks nobody follows any
/// more, and a turn of the person whose reply was never read. The first start of a profile sets
/// the baseline, and nothing from before it counts.
async fn catch_up(s: &App) {
    // First of all: the engine may go on by itself with a turn that was cut off.
    draft::sweep(s).await;
    let now = s.briefing.clock().now_ms();
    let baseline = match stored(&s.briefing, |store| store.baseline(now)) {
        Ok(baseline) => baseline,
        Err(e) => return eprintln!("Arca loop: {}", e.0),
    };
    let service = s.clone();
    let recordings = tokio::task::spawn_blocking(move || {
        let phone_since = recordings::phone_since(&service.state);
        for r in recordings::all(&service.state) {
            let ended = r.created_at + r.duration_ms;
            let library = r.from_phone && phone_since.is_none_or(|at| ended < at);
            let Some(outcome) = r.outcome().filter(|_| !library) else {
                continue;
            };
            if let Ok(id) = r.id.parse() {
                recording_finished(&service, id, outcome);
            }
        }
    });
    let _ = recordings.await;
    let book = captain::load(&s.state);
    for run in &book.runs {
        for (index, t) in run.tasks.iter().enumerate() {
            if t.ended_at.is_some_and(|at| at >= now - TASK_NEWS) {
                task_ended(s, run, index);
            }
        }
    }
    captain::resume(s, baseline);
    for turn in book.open_turns {
        let person = person_turn(&s.briefing);
        tokio::spawn(settle_turn(s.clone(), turn.chat, turn.message, person));
    }
}

/// One look at the clock and the queue. Doing it again changes nothing.
async fn pass(s: &App) -> Result<()> {
    let b = &s.briefing;
    let now = b.clock().now_ms();
    let (_, settings) = b
        .settings()
        .ok_or(Failure("the briefing settings are unavailable"))?;
    queue_due(s, &settings, now)?;
    let quiet = store::quiet_now(&settings, now).map_err(failed)?;
    let events = tellable(b, &settings, quiet, now)?;
    if events.is_empty() {
        return Ok(());
    }
    tell(s, &settings, events, quiet, now).await
}

/// The waiting events that may be told now; the ones nobody needs any more are dropped. The
/// result of work the person asked for is always told, also at night and with Arca speaking first
/// turned off.
fn tellable(
    b: &BriefingApp,
    settings: &BriefingSettings,
    quiet: bool,
    now: i64,
) -> Result<Vec<Event>> {
    let tz = settings.zone().map_err(|_| Failure("invalid timezone"))?;
    let morning = this_morning(settings, now, &tz).map(|(date, _)| date);
    let today = schedule::local_now(now, &tz)
        .map(|z| schedule::local_date_string(&z))
        .unwrap_or_default();
    stored(b, |store| {
        let mut out = vec![];
        for e in store.waiting_events(now)? {
            let age = now - e.created_at;
            let over = match e.kind {
                // Every try ended before it could be settled: writing this one stops the daemon.
                _ if e.attempts as usize > RETRY_MINUTES.len() => Some("failed"),
                EventKind::Task => (age > TASK_NEWS).then_some("late"),
                _ if e.id.starts_with(ASKED) => (age > HOUR).then_some("late"),
                _ if !settings.enabled => Some("off"),
                EventKind::Recording => (age > RECORDING_NEWS).then_some("late"),
                EventKind::Morning => (morning.as_ref() != Some(&e.subject)).then_some("late"),
                EventKind::Deadline if !settings.deadline_nudges => Some("off"),
                EventKind::Deadline => (e.subject != today).then_some("late"),
            };
            if let Some(reason) = over {
                store.end_events(&[e.id], "dropped", reason, now)?;
            } else if !quiet || e.kind == EventKind::Task || e.id.starts_with(ASKED) {
                out.push(e);
            }
        }
        Ok(out)
    })
}

enum Written {
    /// The chat is busy or nothing can write yet. No model was asked.
    Later,
    Quiet(News, &'static str),
    Message {
        main: String,
        text: String,
        news: News,
    },
}

/// Something in the main chat is going on, or waits for the person.
fn busy(p: &Value) -> bool {
    p["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .any(turns::in_progress)
        || questions::pending(p).next().is_some()
        || !approvals::pending(p).is_empty()
}

/// How Arca can write now, and on what: in the main chat with this thread, or in a new one.
async fn way(s: &App, main: Option<&Value>) -> Result<Option<(Way, Value)>> {
    let picked = captain::load(&s.state).picked;
    let on = main.map(|thread| main_chat::writes_on(picked.as_ref(), thread));
    let model = on.as_ref().and_then(speak::names);
    let rpc = s.rpc().await?;
    let mut known = catalog(&rpc).await?;
    // Right after the engine starts it is still checking the providers.
    for _ in 0..CHECKS {
        if speak::checked(&known, model) {
            break;
        }
        tokio::time::sleep(CHECK_PAUSE).await;
        known = catalog(&rpc).await?;
    }
    s.idle.save_catalog(&known);
    let tool_free = turns::require_toolless(&s.binary).is_ok();
    let found = speak::way(&known, model, picked.as_ref(), tool_free);
    s.briefing.conversation.set_mute(found.err());
    Ok(found.ok().map(|way| (way, on.unwrap_or_default())))
}

async fn compose(
    s: &App,
    settings: &BriefingSettings,
    events: &[Event],
    now: i64,
) -> Result<Written> {
    // Without a chat yet, one is only made when something could write into it.
    if captain::load(&s.state).main.is_none() && way(s, None).await?.is_none() {
        return Ok(Written::Later);
    }
    let Some(main) = main_chat::ensure(s).await? else {
        return Ok(Written::Later);
    };
    let p = s.detail(&main).await?;
    let Some((way, on)) = way(s, Some(&p["thread"])).await? else {
        return Ok(Written::Later);
    };
    if busy(&p) {
        return Ok(Written::Later);
    }
    let news = news::gather(s, settings, events, now).await?;
    if news.data.is_empty() {
        return Ok(Written::Quiet(news, "nothingNew"));
    }
    let prompt = speak::prompt(s, &main, &p, settings, &news, now)?;
    let reply = speak::write(s, &on, &prompt, way).await?;
    if blocks::is_quiet(&reply) {
        return Ok(Written::Quiet(news, "quiet"));
    }
    let known = speak::Known {
        links: &news.links,
        folders: &captain::work_folders(&s.state, &main),
    };
    let text =
        speak::clean(&reply, &known).ok_or(Failure("the model answered with nothing usable"))?;
    // It may have taken a while: a run may be going now, or a to-do may be done or moved.
    let changed = !records::unchanged(&s.memory, &news.checked, now);
    if changed || busy(&s.detail(&main).await?) {
        return Ok(Written::Later);
    }
    Ok(Written::Message { main, text, news })
}

/// The id of the message that tells these events. The same events always make the same message.
fn message_id(events: &[String]) -> String {
    let mut ids = events.to_vec();
    ids.sort();
    let name = format!("arca-loop:{}", ids.join("\n"));
    uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, name.as_bytes()).to_string()
}

/// Tells the events in one message. The try is counted before the model is asked, so a crash loop
/// ends; the message and its events are settled together, so none is told twice.
async fn tell(
    s: &App,
    settings: &BriefingSettings,
    events: Vec<Event>,
    quiet: bool,
    now: i64,
) -> Result<()> {
    let b = &s.briefing;
    // The end of the person's turn wakes the loop again.
    let Some(said) = b.conversation.idle() else {
        return Ok(());
    };
    // After a few looks without a model that can write, only a list of models that has one now, or
    // that the engine had not finished, is a reason to start the engine again.
    let tired = b.conversation.mute().is_some_and(|(_, n)| n >= LOOKS);
    if !main_chat::known(&s.state) || tired && silent(s).is_some() {
        return Ok(());
    }
    let mut ids: Vec<String> = events.iter().map(|e| e.id.clone()).collect();
    stored(b, |store| store.count_try(&ids))?;
    let written = compose(s, settings, &events, now).await;
    let (news, message) = match written {
        Ok(Written::Later) => return stored(b, |store| store.give_back(&ids)),
        Err(e) => {
            give_up_or_retry(b, &events, e.0, now)?;
            return Err(e);
        }
        Ok(Written::Quiet(news, why)) => (news, Err(why)),
        Ok(Written::Message { main, text, news }) => (news, Ok((main, text))),
    };
    let at = b.clock().now_ms();
    for (id, why) in &news.gone {
        let status = if *why == "deleted" {
            "dropped"
        } else {
            "quiet"
        };
        stored(b, |store| {
            store.end_events(std::slice::from_ref(id), status, why, at)
        })?;
        ids.retain(|other| other != id);
    }
    let (main, text) = match message {
        Ok(message) => message,
        Err(why) => {
            return stored(b, |store| {
                store.end_events(&ids, "quiet", why, at)?;
                store.note_told(&news.told, "quiet", at)?;
                b.cloud_changed.notify_one();
                Ok(())
            });
        }
    };
    // Keep references even when an older offer falls outside the next turn's short to-do list.
    let references: Vec<_> = news
        .data
        .iter()
        .flat_map(|row| {
            ["waitingFor", "maybeDone", "stillOpenWithThem"]
                .into_iter()
                .flat_map(|key| row[key].as_array().into_iter().flatten())
        })
        .map(|item| json!({"id":item["id"],"what":item["what"]}))
        .collect();
    let reasons = if references.is_empty() {
        serde_json::to_string(&news.reasons).unwrap_or_else(|_| "[]".into())
    } else {
        let mut reasons = json!(news.reasons);
        reasons[0]["promises"] = json!(references);
        reasons.to_string()
    };
    let message = ArcaMessage {
        id: message_id(&ids),
        thread: main,
        reasons,
        markdown: text,
        created_at: at,
        carried_by: None,
    };
    let posted = b.conversation.if_still(said, || {
        stored(b, |store| store.say(&message, &ids, &news.told))
    });
    match posted.transpose()? {
        // The person spoke first. What waits is told after their turn, with that turn in mind.
        None => stored(b, |store| store.give_back(&ids)),
        // Told already, by this message or another one.
        Some(false) => Ok(()),
        Some(true) => {
            b.cloud_changed.notify_one();
            eprintln!("Arca loop: a message told {} event(s)", ids.len());
            let alert = settings.notifications && !quiet;
            b.notifier().arca_spoke(&message.thread, &message.id, alert);
            let result = news.reasons.iter().any(|r| r.kind == "task");
            tell_phone(&message, alert && result);
            Ok(())
        }
    }
}

/// An open phone view reads the thread again. A result also reaches a phone that is closed, as the
/// end of a run does: the work itself ran in another thread, which told the phone nothing.
fn tell_phone(message: &ArcaMessage, push: bool) {
    arca_relay_link::questions_changed(&message.thread);
    if push {
        let ended = json!({"id":message.id,"status":"completed"});
        arca_relay_link::observe("run.updated", &message.thread, &ended);
    }
}

fn give_up_or_retry(b: &BriefingApp, events: &[Event], why: &str, now: i64) -> Result<()> {
    stored(b, |store| {
        for e in events {
            let id = std::slice::from_ref(&e.id);
            match RETRY_MINUTES.get(e.attempts as usize) {
                Some(minutes) => store.retry_events(id, why, now + minutes * 60_000)?,
                None => store.end_events(id, "dropped", "failed", now)?,
            }
        }
        Ok(())
    })
}

#[cfg(test)]
#[path = "loop_tests.rs"]
mod tests;
