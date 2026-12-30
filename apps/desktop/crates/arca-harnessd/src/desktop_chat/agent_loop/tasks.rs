//! Heavy work leaves the main chat here. A reply that ends in `arca-task` blocks starts one worker
//! thread per block, or goes on in the thread of an earlier task. Only a reply to a person's own
//! message can do that: what Arca writes about an event never passes through here.
use super::super::captain::{self, Book, OpenTurn, Run, Task};
use super::super::*;
use super::blocks::{self, TaskBlock};
use super::recordings::clip;
use super::{PersonTurn, models, speak};
use crate::desktop_chat::briefing::schedule;
use crate::desktop_chat::todos::Refusal;
use arca_t3::ThreadId;
use std::collections::HashMap;

/// A worker turn to follow: the message that carries the instructions, and how to send it.
pub(in crate::desktop_chat) struct Job {
    pub thread: String,
    pub message: String,
    pub text: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub metered: bool,
}

/// How a worker turn ended.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::desktop_chat) enum End {
    Done {
        reply: String,
        run: String,
    },
    Failed(String),
    /// The person stopped it.
    Stopped,
}

/// Where the turn that a message started stands.
#[derive(Debug, PartialEq)]
pub(super) enum Turn {
    Missing,
    /// Still going, under this message id.
    Working(String),
    /// Cut off by a restart. The engine usually goes on with it in a new run.
    Cut,
    Ended(End),
}

fn rows<'a>(p: &'a Value, key: &str) -> impl DoubleEndedIterator<Item = &'a Value> {
    p[key].as_array().into_iter().flatten()
}

/// The run a message started or steered, or the one that went on with it after a restart.
fn run_of<'a>(p: &'a Value, message: &str) -> Option<&'a Value> {
    let steered = rows(p, "turnItems").find(|i| turns::is_steer(i, message));
    let mut run = rows(p, "runs").find(|r| match steered {
        Some(item) => r["id"] == item["runId"],
        None => r["userMessageId"] == message,
    })?;
    for _ in 0..50 {
        match rows(p, "runs").find(|r| r["restartContinuationOfRunId"] == run["id"]) {
            Some(next) => run = next,
            None => break,
        }
    }
    Some(run)
}

pub(super) fn turn_of(p: &Value, message: &str) -> Turn {
    let Some(run) = run_of(p, message) else {
        // The engine has the message and is about to make its run.
        let stored = rows(p, "messages").any(|m| m["id"] == message);
        return if stored {
            Turn::Working(message.to_owned())
        } else {
            Turn::Missing
        };
    };
    if turns::in_progress(run) {
        let message = run["userMessageId"].as_str().unwrap_or(message);
        return Turn::Working(message.to_owned());
    }
    let item = |kind: &str| {
        rows(p, "turnItems")
            .rev()
            .find(|i| i["type"] == kind && i["runId"] == run["id"])
    };
    Turn::Ended(match run["status"].as_str() {
        Some("completed") => {
            let reply = rows(p, "messages")
                .rev()
                .find(|m| m["runId"] == run["id"] && m["role"] == "assistant")
                .and_then(|m| m["text"].as_str())
                .map(|text| blocks::choices_as_text(&blocks::visible(text)))
                .filter(|text| !text.trim().is_empty());
            match reply {
                Some(reply) => End::Done {
                    reply,
                    run: run["id"].as_str().unwrap_or_default().to_owned(),
                },
                None => End::Failed("It ended without an answer.".into()),
            }
        }
        Some("failed") => End::Failed(
            item("error")
                .and_then(|i| i["failure"]["message"].as_str())
                .unwrap_or("The AI stopped with an error.")
                .to_owned(),
        ),
        // The engine notes a stop the person asked for; a restart leaves no such note.
        Some("interrupted" | "cancelled")
            if run["startedAt"].is_string() && item("run_interrupt_request").is_none() =>
        {
            return Turn::Cut;
        }
        _ => End::Stopped,
    })
}

// --- Handing off -----------------------------------------------------------------------------

/// One block of a finished reply, by the reply's id and its place in it.
struct Handed {
    reply: String,
    index: usize,
    block: TaskBlock,
}

/// What the finished reply to a person's message hands off. Nothing when nobody typed that
/// message, or while it is not finished.
fn replies<'a>(p: &'a Value, message: &str, notes: &[&str]) -> Vec<(&'a str, &'a str)> {
    let typed = rows(p, "messages").any(|m| {
        m["id"] == message
            && m["role"] == "user"
            && m["createdBy"] == "user"
            && m["creationSource"] == "web"
            && m["notification"].is_null()
            && m["delegatedCompletion"].is_null()
            && m["scheduledTaskId"].is_null()
            && !captain::has_calendar(m["text"].as_str().unwrap_or_default())
            && !notes.contains(&message)
    });
    let Some(run) = run_of(p, message).filter(|r| typed && r["status"] == "completed") else {
        return vec![];
    };
    // An agent that keeps working after the block writes more than one message in a run.
    rows(p, "messages")
        .filter(|m| m["runId"] == run["id"] && m["role"] == "assistant")
        .filter_map(|m| Some((m["id"].as_str()?, m["text"].as_str()?)))
        .collect()
}

fn handed_off(p: &Value, message: &str, notes: &[&str]) -> Vec<Handed> {
    replies(p, message, notes)
        .into_iter()
        .flat_map(|(id, text)| {
            let blocks = blocks::task_blocks(text).into_iter().enumerate();
            blocks.map(move |(index, block)| Handed {
                reply: id.to_owned(),
                index,
                block,
            })
        })
        .take(blocks::MAX_TASKS)
        .collect()
}

/// An earlier task by its id or title: the newest one that has a thread to go on in.
fn earlier<'a>(book: &'a Book, main: &str, name: &str) -> Option<(&'a Run, &'a Task)> {
    let want = name.trim().trim_matches('"').to_lowercase();
    let parts = || {
        book.runs
            .iter()
            .rev()
            .filter(|r| r.main == main)
            .flat_map(|r| r.tasks.iter().map(move |t| (r, t)))
            .filter(|(_, t)| t.thread_id.is_some())
    };
    parts()
        .find(|(r, t)| r.id == name || t.title.to_lowercase() == want)
        .or_else(|| parts().find(|(_, t)| t.title.to_lowercase().starts_with(&want)))
}

/// Adds the tasks to the book. One already there is not added again, so reading the same reply
/// twice starts nothing twice. Returns the ids of the new ones.
fn add(book: &mut Book, main: &str, message: &str, handed: Vec<Handed>, now: i64) -> Vec<String> {
    let mut added = vec![];
    for Handed {
        reply,
        index,
        block,
    } in handed
    {
        let id = format!("task:{reply}:{index}");
        if book.runs.iter().any(|r| r.id == id) {
            continue;
        }
        let before = block
            .continues
            .as_deref()
            .and_then(|name| earlier(book, main, name));
        let first_line = || block.task.lines().next().unwrap_or_default();
        let title: String = match before {
            Some((_, before)) => before.title.clone(),
            None if block.title.is_empty() => first_line().chars().take(60).collect(),
            None => block.title.clone(),
        };
        let metered = before.is_some_and(|(run, _)| run.metered);
        let task = Task {
            title: title.clone(),
            status: "waiting".into(),
            ..match before {
                // The same thread goes on: its folder, its model.
                Some((_, before)) => Task {
                    emoji: before.emoji.clone().or(block.emoji),
                    project_id: before.project_id.clone(),
                    provider: before.provider.clone(),
                    model: before.model.clone(),
                    kind: before.kind,
                    thread_id: before.thread_id.clone(),
                    task: block.task,
                    ..Default::default()
                },
                // The project's name until its thread is made, then its id.
                None => Task {
                    emoji: block.emoji,
                    project_id: block.project.unwrap_or_default(),
                    kind: block.kind,
                    task: block.task,
                    ..Default::default()
                },
            }
        };
        book.runs.push(Run {
            id: id.clone(),
            main: main.to_owned(),
            title,
            created_at: schedule::iso_ms(now),
            tasks: vec![task],
            reply_id: Some(reply),
            asked_in: Some(message.to_owned()),
            metered,
            ..Default::default()
        });
        added.push(id);
    }
    added
}

/// Notes that a message of the person is about to be sent in the main chat.
pub(in crate::desktop_chat) fn open_turn(s: &Service, chat: &str, message: &str) {
    captain::edit(&s.state, |b| {
        if !b.open_turns.iter().any(|t| t.message == message) {
            b.open_turns.push(OpenTurn {
                chat: chat.to_owned(),
                message: message.to_owned(),
            });
        }
    });
}

/// The person's turn `message` in the main chat is over: start what its reply hands off.
pub(in crate::desktop_chat) async fn turn_ended(s: &App, main: &str, message: &str) {
    let mut refused = vec![];
    let handed = match s.detail(main).await {
        Ok(p) => {
            let book = captain::load(&s.state);
            let notes: Vec<&str> = book
                .notes
                .iter()
                .filter(|n| n.delivery == "steered")
                .filter_map(|n| n.message_id.as_deref())
                .collect();
            let now = s.briefing.clock().now_ms();
            let zone = s.briefing.settings().and_then(|(_, v)| v.zone().ok());
            let input = rows(&p, "messages")
                .find(|m| m["id"] == message)
                .and_then(|m| m["text"].as_str())
                .unwrap_or_default();
            for (reply, text) in replies(&p, message, &notes) {
                for (index, answer) in blocks::answers(text, input).into_iter().enumerate() {
                    let Some(action) = zone.as_ref().and_then(|zone| answer.action(now, zone))
                    else {
                        continue;
                    };
                    let command = format!("chat:{reply}:{index}");
                    let apply = || s.memory.answer_promise(&command, &answer.id, &action);
                    let mut done = apply();
                    // It moved in between: once more, on what it is now.
                    if let Err(Refusal::Changed) = done {
                        done = apply();
                    }
                    if !matches!(done, Ok(()) | Err(Refusal::Closed)) {
                        refused.push(clip(&answer.id, 128));
                    }
                }
            }
            handed_off(&p, message, &notes)
        }
        // Still open in the book, so the next start reads the reply again.
        Err(e) => return eprintln!("Arca loop: a reply could not be read ({})", e.0),
    };
    let now = s.briefing.clock().now_ms();
    let started = captain::edit(&s.state, |b| {
        b.open_turns.retain(|t| t.message != message);
        b.refused = refused;
        add(b, main, message, handed, now)
    });
    if !started.is_empty() {
        eprintln!("Arca loop: {} task(s) handed off", started.len());
    }
    for id in started {
        tokio::spawn(launch(s.clone(), id));
    }
}

/// Waits for a turn nobody follows (a steer, a lost connection, a restart) and then does the same.
/// The person has the word until it is over.
pub(in crate::desktop_chat) async fn settle_turn(
    s: App,
    main: String,
    message: String,
    person: PersonTurn,
) {
    let (mut errors, mut cut) = (0, 0);
    while !s.engine_child.is_closing() {
        match s.detail(&main).await.map(|p| turn_of(&p, &message)) {
            Ok(Turn::Working(_)) => (errors, cut) = (0, 0),
            Ok(Turn::Cut) if cut < GRACE => cut += 1,
            Ok(_) => {
                turn_ended(&s, &main, &message).await;
                break;
            }
            Err(_) if errors < MAX_ERRORS => errors += 1,
            // It stays open in the book for the next start.
            Err(_) => break,
        }
        tokio::time::sleep(PAUSE).await;
    }
    drop(person);
}

/// Makes the task's thread if it has none yet, then starts it.
pub(in crate::desktop_chat) async fn launch(s: App, run_id: String) {
    match prepare(&s, &run_id).await {
        Ok(()) => captain::begin(s, run_id, 0),
        Err(_) if s.engine_child.is_closing() => {}
        Err(e) => captain::finish(&s, &run_id, 0, End::Failed(e.0.to_owned())).await,
    }
}

async fn prepare(s: &App, run_id: &str) -> Result<()> {
    let book = captain::load(&s.state);
    let Some((run, task)) = book.part(&format!("{run_id}:0")) else {
        return Err(Failure("unknown task"));
    };
    let folder_head = |thread: &Value| thread["worktreePath"].as_str().and_then(captain::head);
    if let Some(thread) = &task.thread_id {
        // It goes on in the same folder; a new commit is one past where that folder is now.
        let base = folder_head(&s.detail(thread).await?["thread"]);
        captain::edit(&s.state, |b| {
            if let Some(run) = b.runs.iter_mut().find(|r| r.id == run_id) {
                run.tasks[0].base = base;
            }
        });
        return Ok(());
    }
    let _turn = s.admit_turn()?;
    let rpc = s.rpc().await?;
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let project = project(&shell, &task.project_id);
    let git = project.filter(|p| p.git);
    // A signed-in subscription first. When there is none, the model of the chat that asked for it.
    let main = s.detail(&run.main).await?;
    let own = speak::model_of(&main["thread"]).map(|(provider, model)| models::Pick {
        provider: provider.to_owned(),
        model: model.to_owned(),
    });
    let (pick, metered) = models::route(&catalog(&rpc).await?, task.kind, own)
        .ok_or(Failure("no AI is ready to do this"))?;
    let sel = Selection {
        provider: Some(pick.provider),
        model: Some(pick.model),
        allow_metered: metered,
        ..Default::default()
    };
    let (model, mode) = choose(&rpc, &sel).await?;
    let (folder, workspace) =
        projects::workspace(s, &rpc, git.map(|p| p.id), git.is_some(), None, None).await?;
    let id = engine::random_id();
    let mut launches = projects::ProtectedLaunches::new(s, &rpc);
    let made = launches
        .prepare(projects::LaunchThread {
            thread_id: &id,
            project: folder,
            title: &task.title,
            model: &model,
            runtime_mode: &mode,
            interaction_mode: "default",
            workspace,
        })
        .await;
    let base = folder_head(&launches.finish(made).await?["thread"]);
    // A project that has no Git keeps its files where they are; the task only gets to know it.
    let note = project
        .filter(|p| !p.git)
        .map(|p| format!("The project \"{}\" is the folder {}.", p.title, p.root));
    captain::edit(&s.state, |b| {
        let Some(run) = b.runs.iter_mut().find(|r| r.id == run_id) else {
            return;
        };
        run.metered = metered;
        let t = &mut run.tasks[0];
        if let Some(note) = note {
            t.task = format!("{}\n\n{note}", t.task);
        }
        t.project_id = git.map(|p| p.id.to_owned()).unwrap_or_default();
        t.thread_id = Some(id);
        t.provider = model["instanceId"].as_str().map(str::to_owned);
        t.model = model["model"].as_str().map(str::to_owned);
        t.base = base;
    });
    let _rows = list(State(s.clone())).await;
    Ok(())
}

#[derive(Clone, Copy)]
struct Named<'a> {
    id: &'a str,
    title: &'a str,
    root: &'a str,
    git: bool,
}

/// The project a task names: its title exactly, else the only one that contains it.
fn project<'a>(shell: &'a Value, name: &str) -> Option<Named<'a>> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    let live = || {
        rows(shell, "projects")
            .filter(|p| p["archivedAt"].is_null())
            .filter_map(|p| {
                let field = |key: &str| p[key].as_str();
                Some((field("id")?, field("title")?, field("workspaceRoot")?))
            })
    };
    let mut near = live().filter(|(_, title, _)| title.to_lowercase().contains(&want));
    let (id, title, root) = live()
        .find(|(id, title, _)| *id == name || title.to_lowercase() == want)
        .or_else(|| near.next().filter(|_| near.next().is_none()))?;
    Some(Named {
        id,
        title,
        root,
        git: projects::worktree_branch(root).is_some(),
    })
}

/// Where the ground rules under the instructions start.
const RULES: &str =
    "\n\n---\nArca's main chat handed you this because the person asked for it there.";

/// A worker's first message as its thread shows it: the instructions, without the ground rules.
pub(in crate::desktop_chat) fn without_rules(text: &str) -> &str {
    text.split_once(RULES).map_or(text, |(task, _)| task)
}

/// What the worker reads: the instructions and the ground rules. It cannot see the main chat.
pub(in crate::desktop_chat) fn task_text(t: &Task) -> String {
    let place = if t.project_id.is_empty() {
        "Work in this folder."
    } else {
        "Work only in this worktree, and commit your work on its branch when you finish."
    };
    format!(
        "{}{RULES} You cannot see that chat, and the person reads your result there. {place} Do not push, merge, delete branches, send or publish anything, spend money, or take any other step that cannot be undone, unless the task says so. If you cannot go on without the person, ask one clear question. End with a short report in the language of the task: the result first, then what shows it (files by their full path, test results, links), then what is still open.",
        t.task.trim()
    )
}

// --- Following -------------------------------------------------------------------------------

const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 40 } else { 2000 });
/// Looks at a turn a restart cut off, before giving up on the engine going on with it.
const GRACE: u32 = 15;
/// Failed looks in a row before the task counts as failed.
const MAX_ERRORS: u32 = 8;
const CUT_OFF: &str = "Arca was closed while this was running, and it did not go on by itself.";

enum Look {
    Ended(End),
    Cut,
    /// It was followed for as long as the connection lasted.
    Followed,
}

/// Follows a worker turn to its end and sends it first when its thread does not have it yet. The
/// engine's own record decides how it ended, so a lost connection or a restart in between changes
/// nothing. None while Arca is closing: the part stays open and the next start picks it up.
pub(in crate::desktop_chat) async fn follow_job(s: &App, job: Job) -> Option<End> {
    let (mut errors, mut cut) = (0, 0);
    while !s.engine_child.is_closing() {
        match look(s, &job).await {
            Ok(Look::Ended(end)) => return Some(end),
            Ok(Look::Followed) => (errors, cut) = (0, 0),
            Ok(Look::Cut) if cut < GRACE => cut += 1,
            Ok(Look::Cut) => return Some(End::Failed(CUT_OFF.into())),
            Err(Failure(UPDATING)) => {}
            Err(_) if errors < MAX_ERRORS => errors += 1,
            // Closing stops the engine first, which is not the task's failure.
            Err(_) if s.engine_child.is_closing() => return None,
            Err(e) => return Some(End::Failed(e.0.to_owned())),
        }
        tokio::time::sleep(PAUSE).await;
    }
    None
}

async fn look(s: &App, job: &Job) -> Result<Look> {
    let _turn = s.admit_turn()?;
    let p = s.detail(&job.thread).await?;
    let (rpc, mut stream, message) = match turn_of(&p, &job.message) {
        Turn::Ended(end) => return Ok(Look::Ended(end)),
        Turn::Cut => return Ok(Look::Cut),
        Turn::Missing => {
            let sel = Selection {
                provider: job.provider.clone(),
                model: job.model.clone(),
                allow_metered: job.metered,
                ..Default::default()
            };
            let busy = active_run(&p).is_some();
            turns::hand_off(s, &job.thread, &job.text, &job.message, sel, busy).await?
        }
        Turn::Working(message) => {
            let rpc = s.rpc().await?;
            let stream = rpc
                .subscribe_thread(ThreadId::new(&job.thread), None, true)
                .await?;
            (rpc, stream, message)
        }
    };
    // Arca tells the result in the main chat. Only when it cannot does the thread ring itself.
    let rings = super::silent(s).is_some();
    turns::follow_worker(&rpc, &mut stream, &job.thread, &message, rings).await;
    Ok(Look::Followed)
}

// --- What cards and views show ---------------------------------------------------------------

/// What a card shows about a thread that is working.
pub(in crate::desktop_chat) struct Progress {
    pub needs_you: bool,
    /// The newest row of its work log.
    pub step: Option<Value>,
}

/// A step in one short line. Codex runs every command through a shell, which says nothing on a card:
/// `/bin/zsh -lc "cargo test"` is `cargo test`.
fn short_step(detail: &str) -> String {
    static SHELL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(?:/\S*/)?(?:ba|z|da)?sh -[a-z]*c ").expect("valid shell pattern")
    });
    let line = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    let command = SHELL.find(&line).map_or(line.as_str(), |shell| {
        let quoted = &line[shell.end()..];
        let open = quoted.strip_prefix(['"', '\'']);
        open.map_or(quoted, |rest| {
            rest.strip_suffix(['"', '\'']).unwrap_or(rest)
        })
    });
    command.chars().take(120).collect()
}

/// Reads the engine's own record, so a card that is polled never loads a whole thread.
pub(in crate::desktop_chat) fn progress(
    state: &std::path::Path,
    threads: &[&str],
) -> HashMap<String, Progress> {
    let path = state.join("engine/userdata/statev2.sqlite");
    let mut out = HashMap::new();
    if threads.is_empty() {
        return out;
    }
    let Ok(db) =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return out;
    };
    for id in threads {
        let needs_you = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM orchestration_v2_projection_runtime_requests
             WHERE thread_id=?1 AND status='pending'
               AND json_extract(payload_json, '$.responseCapability.type') IS 'live')",
            [id],
            |r| r.get(0),
        );
        let step = db.query_row(
            "SELECT payload_json FROM orchestration_v2_projection_turn_items
             WHERE thread_id=?1 AND type IN ('command_execution','file_change','file_search',
               'web_search','dynamic_tool','subagent','todo_list')
             ORDER BY updated_at DESC LIMIT 1",
            [id],
            |r| r.get::<_, String>(0),
        );
        let step = step
            .ok()
            .and_then(|raw| work_item(&serde_json::from_str(&raw).ok()?))
            .map(|row| {
                let detail = row["detail"].as_str().map(short_step);
                json!({"type":row["type"],"title":row["title"],"detail":detail})
            });
        out.insert(
            (*id).to_owned(),
            Progress {
                needs_you: needs_you.unwrap_or(false),
                step,
            },
        );
    }
    out
}

/// In a worker thread, the message that carries the instructions was not typed by the person.
pub(in crate::desktop_chat) fn label_work(s: &Service, thread: &str, view: &mut Value) {
    let book = captain::load(&s.state);
    let sent: Vec<&str> = book
        .runs
        .iter()
        .flat_map(|r| &r.tasks)
        .filter(|t| t.thread_id.as_deref() == Some(thread))
        .filter_map(|t| t.message_id.as_deref())
        .collect();
    for m in view["messages"].as_array_mut().into_iter().flatten() {
        if m["id"].as_str().is_some_and(|id| sent.contains(&id)) {
            m["handedOff"] = json!(true);
        }
    }
}

/// Whether work this message asked for is still going, so its asks are not judged yet.
pub(in crate::desktop_chat) fn working_on(state: &std::path::Path, message: &str) -> bool {
    captain::load(state)
        .runs
        .iter()
        .filter(|r| r.asked_in.as_deref() == Some(message))
        .flat_map(|r| &r.tasks)
        .any(|t| matches!(t.status.as_str(), "waiting" | "running"))
}

/// The work these messages asked for that is done.
pub(in crate::desktop_chat) fn ended_work(
    state: &std::path::Path,
    messages: &[String],
) -> Vec<captain::Task> {
    let asked = |r: &captain::Run| r.asked_in.as_ref().is_some_and(|m| messages.contains(m));
    let runs = captain::load(state).runs.into_iter().filter(asked);
    runs.flat_map(|r| r.tasks)
        .filter(|t| t.status == "done")
        .collect()
}

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;
