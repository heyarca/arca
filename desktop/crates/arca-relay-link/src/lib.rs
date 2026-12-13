//! Forwards authenticated chat operations to the same router used by Electron.
mod cards;
mod thumbnail;
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
    routing::post,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::LazyLock, time::Duration};
use tokio::{
    sync::{broadcast, mpsc, watch},
    task::JoinSet,
    time::{Instant, sleep_until},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Error, Message, client::IntoClientRequest},
};
use tower::ServiceExt;

const DEFAULT_RELAY: &str = "wss://arca-phone-link-test.arca-labs.workers.dev/host";
const LEASE_TTL: Duration = Duration::from_secs(45);
const RENEW_INTERVAL: Duration = Duration::from_secs(270);
const RENEW_TIMEOUT: Duration = Duration::from_secs(15);
const STABLE_CONNECTION: Duration = Duration::from_secs(30);
const MIN_BACKOFF: Duration = Duration::from_secs(3);
const MAX_BACKOFF: Duration = Duration::from_secs(300);
const REVISION_INTERVAL: Duration = Duration::from_secs(2);
const CHANGED_FILES_CAP: usize = 50;
const WORK_STEPS_CAP: usize = 30;
const WORK_STEP_CHARS: usize = 120;
// The relay closes frames over 256 KiB, so only the newest turns carry a file list.
const CHANGED_FILES_TURNS: usize = 10;
// The engine captures a turn's checkpoint just after the run settles.
const CHECKPOINT_SETTLE: Duration = Duration::from_secs(3);
static EVENTS: LazyLock<broadcast::Sender<Value>> = LazyLock::new(|| broadcast::channel(128).0);

// Local wakeups never enter the push queue or contain question text.
static QUESTIONS: LazyLock<broadcast::Sender<String>> = LazyLock::new(|| broadcast::channel(128).0);

pub fn questions_changed(thread: &str) {
    let _ = QUESTIONS.send(thread.to_owned());
}

/// Called only by the desktop-chat process for this account. Never copy engine payload text.
pub fn observe(kind: &str, thread: &str, payload: &Value) {
    let notification = match (kind, payload["status"].as_str()) {
        ("run.updated", Some("completed" | "cancelled" | "failed" | "interrupted")) => "finished",
        ("runtime-request.created" | "runtime-request.updated", Some("pending"))
            if payload["responseCapability"]["type"] == "live" =>
        {
            "approval"
        }
        _ => return,
    };
    let Some(event) = payload["id"].as_str() else {
        return;
    };
    let _ = EVENTS.send(json!({"type":"event","kind":notification,"thread":thread,"event":event}));
}

#[derive(Clone, Deserialize)]
struct Lease {
    token: String,
    account: String,
    #[serde(skip)]
    refreshed: Option<Instant>,
}

/// Identity asserted by the authenticated relay, never read from the phone's request body.
#[derive(Clone, Deserialize)]
pub struct MeetingPeer {
    pub account: String,
    pub device: String,
    pub host: String,
}

// The newest device sign-in the shell handed this account's daemon, for Arca server calls.
static DEVICE: std::sync::Mutex<Option<(String, Instant)>> = std::sync::Mutex::new(None);

/// The device sign-in the shell last handed over, while it is fresh (the shell renews it every
/// few seconds and clears it on sign-out). None otherwise.
pub fn device_credential() -> Option<String> {
    let (token, at) = DEVICE.lock().ok()?.clone()?;
    (at.elapsed() < LEASE_TTL).then_some(token)
}

/// Mount behind the existing caller-bearer middleware, on the account-specific desktop-chat instance.
pub fn routes(chat: Router, owner: String) -> Router {
    mount(chat, owner, |chat, owner, rx| {
        tokio::spawn(run(chat, owner, rx))
    })
}

/// Run the real message bridge against an isolated relay fixture.
#[cfg(all(debug_assertions, feature = "loopback-test"))]
pub fn loopback_routes(chat: Router, owner: String, url: String) -> Router {
    assert!(url.starts_with("ws://127.0.0.1:"));
    mount(chat, owner, move |chat, owner, rx| {
        tokio::spawn(async move {
            run_socket(chat, owner, rx, &url).await;
        })
    })
}

fn mount(
    chat: Router,
    owner: String,
    start: impl FnOnce(Router, String, watch::Receiver<Option<Lease>>) -> tokio::task::JoinHandle<()>,
) -> Router {
    let (tx, rx) = watch::channel(None);
    start(chat.clone(), owner.clone(), rx);
    Router::new().route("/phone-link/session",post(move |Json(input):Json<Option<Lease>>| async move {
        if input.as_ref().is_some_and(|l| l.account != owner || owner=="local" || !l.token.starts_with("d1.") || l.token.len()>512) {
            return StatusCode::FORBIDDEN
        }
        if let Ok(mut device) = DEVICE.lock() { *device = input.as_ref().map(|l| (l.token.clone(), Instant::now())); }
        tx.send_replace(input.map(|l|Lease{refreshed:Some(Instant::now()),..l})); StatusCode::NO_CONTENT
    })).route("/phone-link/test-finished",post(move ||async move{
        let Ok(rows)=read_json(&chat,"/v3/chat/threads").await else {return StatusCode::SERVICE_UNAVAILABLE};
        let Some(id)=rows.get(0).and_then(|r|r["id"].as_str()) else{return StatusCode::NOT_FOUND};
        if EVENTS.send(json!({"type":"event","thread":id,"kind":"finished","event":uuid::Uuid::new_v4().to_string()})).is_err(){
            return StatusCode::SERVICE_UNAVAILABLE
        }
        StatusCode::ACCEPTED
    }))
}

fn credential(rx: &watch::Receiver<Option<Lease>>) -> Option<(String, Instant)> {
    let current = rx.borrow();
    let lease = current.as_ref()?;
    let deadline = lease.refreshed? + LEASE_TTL;
    (deadline > Instant::now()).then(|| (lease.token.clone(), deadline))
}

struct Backoff {
    delay: Duration,
}

impl Backoff {
    fn new() -> Self {
        Self { delay: MIN_BACKOFF }
    }

    fn next(&mut self, jitter: u64) -> Duration {
        let base = self.delay.as_millis() as u64;
        let span = base / 4;
        let delay = Duration::from_millis(base - span + jitter % (2 * span + 1));
        self.delay = (self.delay * 2).min(MAX_BACKOFF);
        delay.clamp(MIN_BACKOFF, MAX_BACKOFF)
    }
}

async fn run(chat: Router, owner: String, lease: watch::Receiver<Option<Lease>>) {
    let url = std::env::var("ARCA_PHONE_RELAY_WSS").unwrap_or_else(|_| DEFAULT_RELAY.into());
    // The opt-in daemon fixture uses workerd on an ephemeral IPv4 loopback port.
    let loopback = cfg!(all(debug_assertions, feature = "loopback-test"))
        && url
            .strip_prefix("ws://127.0.0.1:")
            .and_then(|s| s.strip_suffix("/host"))
            .is_some_and(|port| port.parse::<u16>().is_ok());
    if !url.starts_with("wss://") && !loopback {
        return;
    }
    run_socket(chat, owner, lease, &url).await;
}

async fn run_socket(
    chat: Router,
    owner: String,
    mut lease: watch::Receiver<Option<Lease>>,
    url: &str,
) {
    let mut events = EVENTS.subscribe();
    let mut pending = HashMap::<String, (Value, Instant)>::new();
    let mut backoff = Backoff::new();
    let mut last_token = None;
    let mut retry_at = Instant::now();
    loop {
        let Some((token, expires)) = credential(&lease) else {
            pending.clear();
            events = EVENTS.subscribe();
            if lease.changed().await.is_err() {
                return;
            }
            continue;
        };
        if last_token.as_ref() != Some(&token) {
            if last_token.is_some() {
                pending.clear();
                events = EVENTS.subscribe();
            }
            last_token = Some(token.clone());
            backoff = Backoff::new();
            retry_at = Instant::now();
        }
        if retry_at > Instant::now() {
            tokio::select! {
                _ = sleep_until(retry_at.min(expires)) => {},
                change = lease.changed() => if change.is_err() { return },
            }
            continue;
        }
        let Ok(mut req) = url.into_client_request() else {
            return;
        };
        let (Ok(header), Ok(account)) = (token.parse(), owner.parse()) else {
            return;
        };
        req.headers_mut().insert("x-arca-device", header);
        req.headers_mut().insert("x-expected-account", account);
        let connection = tokio::time::timeout(Duration::from_secs(10), connect_async(req)).await;
        if matches!(&connection, Ok(Err(Error::Http(response))) if response.status() == StatusCode::FORBIDDEN)
        {
            // The relay denies a revoked device or an account mismatch with 403.
            // Local heartbeats alone cannot change either result.
            while lease
                .borrow()
                .as_ref()
                .is_some_and(|current| current.token == token)
            {
                if lease.changed().await.is_err() {
                    return;
                }
            }
            pending.clear();
            events = EVENTS.subscribe();
            continue;
        }
        if let Ok(Ok((mut ws, _))) = connection {
            let mut tick = tokio::time::interval(Duration::from_secs(5));
            let start = Instant::now();
            let mut renewal = start + RENEW_INTERVAL;
            let mut awaiting_renewal = false;
            let (tx, mut rx) = mpsc::channel::<Value>(64);
            let mut tasks = JoinSet::new();
            let mut opened = HashMap::<String, tokio::task::AbortHandle>::new();
            let mut replay = pending
                .values()
                .filter(|(_, at)| at.elapsed() < Duration::from_secs(900))
                .map(|(v, _)| v.clone())
                .collect::<Vec<_>>();
            while let Some((current, expires)) = credential(&lease) {
                if current != token {
                    break;
                }
                let frame = if let Some(v) = replay.pop() {
                    v
                } else {
                    tokio::select! {
                        _=sleep_until(expires)=>continue,
                        _=sleep_until(renewal)=>{
                            if awaiting_renewal {break}
                            awaiting_renewal = true;
                            renewal = Instant::now() + RENEW_TIMEOUT;
                            json!({"type":"renew","credential":token})
                        },
                        _=tick.tick()=>{pending.retain(|_,(_,at)|at.elapsed()<Duration::from_secs(900));continue},
                        change=lease.changed()=>{if change.is_err(){return}continue},
                        Some(_)=tasks.join_next()=>continue,
                        Some(frame)=rx.recv()=>frame,
                        event=events.recv()=>match event{Ok(e)=>{
                            if pending.len()<1024 {pending.insert(e["event"].to_string(),(e.clone(),Instant::now()));}
                            e
                        },Err(_) =>continue},
                        received=ws.next()=>match received{
                            Some(Ok(Message::Text(raw)))=>{
                                let Ok(msg)=serde_json::from_str::<Value>(&raw)else{break};
                                if msg["type"]=="renewed" && awaiting_renewal {
                                    awaiting_renewal = false;
                                    renewal = Instant::now() + RENEW_INTERVAL;
                                    continue;
                                }
                                if msg["type"]=="queued"{pending.remove(&msg["event"].to_string());continue}
                                let channel = msg["channel"].as_str().unwrap_or_default();
                                if matches!(msg["type"].as_str(), Some("leave" | "list" | "open" | "send")) && let Some(watcher) = opened.remove(channel) {
                                    watcher.abort();
                                }
                                if msg["type"]=="leave"{continue}
                                if tasks.len()>=32{json!({"type":"error","channel":msg["channel"],"request":msg["request"]})}
                                else{
                                    let chat=chat.clone();let tx=tx.clone();
                                    let watch_channel = (msg["type"] == "open").then(|| channel.to_owned());
                                    let task = tasks.spawn(async move {if respond(&chat,&msg,&tx).await.is_err(){
                                        let _=tx.send(json!({"type":"error","channel":msg["channel"],"request":msg["request"]})).await;
                                    }});
                                    if let Some(channel) = watch_channel {opened.insert(channel, task);}
                                    continue
                                }
                            },
                            Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue, _=>break
                        }
                    }
                };
                if !credential(&lease).is_some_and(|(current, _)| current == token)
                    || !matches!(
                        tokio::time::timeout(
                            RENEW_TIMEOUT,
                            ws.send(Message::text(frame.to_string()))
                        )
                        .await,
                        Ok(Ok(()))
                    )
                {
                    break;
                }
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), ws.close(None)).await;
            if start.elapsed() >= STABLE_CONNECTION {
                backoff = Backoff::new();
            }
        }
        let jitter = uuid::Uuid::new_v4().as_u128() as u64;
        retry_at = Instant::now() + backoff.next(jitter);
    }
}

async fn read_json(chat: &Router, path: &str) -> Result<Value, ()> {
    let resp = chat
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).map_err(|_| ())?)
        .await
        .unwrap();
    if !resp.status().is_success() {
        return Err(());
    }
    serde_json::from_slice(
        &to_bytes(resp.into_body(), 8 * 1024 * 1024)
            .await
            .map_err(|_| ())?,
    )
    .map_err(|_| ())
}

fn phone_message(m: &Value, details: bool) -> Value {
    let mut message = json!({"id": m["id"], "role": m["role"], "text": m["markdown"]});
    if let Some(attachments) = m["attachments"].as_array() {
        if details {
            message["attachments"] = m["attachments"].clone();
        }
        if !attachments.is_empty() {
            let images = attachments.iter().filter(|a| a["type"] == "image").count();
            let files = attachments.len() - images;
            message["attachmentCounts"] = json!({"images": images, "files": files});
            if !details {
                message["text"] = phone_text(m, images, files);
            }
        }
    }
    message
}

/// The newest turns (by their last assistant message) that may carry a summary, as (run id, index).
fn newest_turns(row: &Value) -> Vec<(&str, usize)> {
    let mut last = HashMap::<&str, usize>::new();
    for (i, m) in row["messages"].as_array().into_iter().flatten().enumerate() {
        if let (true, Some(run)) = (m["role"] == "assistant", m["runId"].as_str()) {
            last.insert(run, i);
        }
    }
    let mut newest: Vec<_> = last.into_iter().collect();
    newest.sort_by_key(|(_, i)| std::cmp::Reverse(*i));
    newest.truncate(CHANGED_FILES_TURNS);
    newest
}

/// Adds the turn's changed-file summary to the last assistant message of each run that
/// changed files (`checkpointTurns` comes from the desktop chat view). Read-only: paths and
/// line counts only, never file contents.
fn attach_changed_files(row: &Value, messages: &mut [Value]) {
    let turns: HashMap<&str, &Value> = row["checkpointTurns"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["fileCount"].as_u64().is_some_and(|n| n > 0))
        .filter_map(|t| Some((t["runId"].as_str()?, t)))
        .collect();
    if turns.is_empty() {
        return;
    }
    for (run, i) in newest_turns(row) {
        if let (Some(turn), Some(message)) = (turns.get(run), messages.get_mut(i)) {
            let files: Vec<_> = turn["files"]
                .as_array()
                .into_iter()
                .flatten()
                .take(CHANGED_FILES_CAP)
                .cloned()
                .collect();
            message["changedFiles"] = json!({"count": turn["fileCount"], "files": files});
        }
    }
}

/// Adds the tool steps a finished turn ran (`activity` comes from the desktop chat view) to its
/// last assistant message: a type and one clipped line each, never command output. The run still
/// in progress gets none.
fn attach_work_steps(row: &Value, messages: &mut [Value]) {
    let mut by_run = HashMap::<&str, Vec<&Value>>::new();
    for a in row["activity"].as_array().into_iter().flatten() {
        if let Some(run) = a["runId"].as_str() {
            by_run.entry(run).or_default().push(a);
        }
    }
    for (run, i) in newest_turns(row) {
        let (Some(items), Some(message)) = (by_run.get(run), messages.get_mut(i)) else {
            continue;
        };
        if row["activeRunId"] == run {
            continue;
        }
        let steps: Vec<_> = items
            .iter()
            .take(WORK_STEPS_CAP)
            .map(|a| {
                let line = a["detail"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
                json!({"type": a["type"], "detail": line.chars().take(WORK_STEP_CHARS).collect::<String>()})
            })
            .collect();
        message["workSteps"] = json!({"count": items.len(), "steps": steps});
    }
}

/// Older clients summarize attachments in text.
fn phone_text(m: &Value, images: usize, files: usize) -> Value {
    let count = |n: usize, one: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {one}s")),
    };
    let line = [count(images, "image"), count(files, "file")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let text = m["markdown"].as_str().unwrap_or("").trim_end();
    json!(if text.is_empty() {
        format!("📎 {line}")
    } else {
        format!("{text}\n\n📎 {line}")
    })
}

fn approvals(row: &Value) -> Vec<Value> {
    row["pendingApprovals"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn pending(row: &Value) -> Vec<Value> {
    row["pendingQuestions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// One row of the phone thread list. `updatedAt` rides with `details`, like the project fields:
/// older phones ignore unknown keys, and a phone without it keeps the engine order.
fn thread_row(r: &Value, details: bool) -> Value {
    let mut row = json!({"id":r["id"],"title":r["title"].as_str().unwrap_or("Mac chat")});
    if details {
        row["projectId"] = r["projectId"].clone();
        row["projectTitle"] = r["projectTitle"].clone();
        if r["updatedAt"].is_string() {
            row["updatedAt"] = r["updatedAt"].clone();
        }
        cards::card(r, &mut row);
    }
    row
}

/// A request id from the engine (approvals, questions): word characters, colon, dot, dash.
fn request_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.'))
        && !matches!(id, "." | "..")
}

fn hex_thread(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

async fn post_json(chat: &Router, path: &str, body: Value) -> Result<Value, ()> {
    let req = Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .map_err(|_| ())?;
    let res = chat.clone().oneshot(req).await.unwrap();
    if !res.status().is_success() {
        return Err(());
    }
    let bytes = to_bytes(res.into_body(), 8 * 1024 * 1024)
        .await
        .map_err(|_| ())?;
    Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Approvals waiting across the Mac's threads, newest card order, each with the thread it belongs to.
const APPROVAL_THREADS: usize = 12;
async fn all_approvals(chat: &Router) -> Result<Vec<Value>, ()> {
    let rows = read_json(chat, "/v3/chat/threads").await?;
    let rows = rows.as_array().ok_or(())?;
    let mut out = Vec::new();
    for t in cards::order(rows)
        .into_iter()
        .filter(|t| cards::status(t) == Some("approval"))
        .take(APPROVAL_THREADS)
    {
        let Some(id) = t["id"].as_str().filter(|id| hex_thread(id)) else {
            continue;
        };
        let Ok(detail) = read_json(chat, &format!("/v3/chat/threads/{id}")).await else {
            continue;
        };
        for mut a in detail["pendingApprovals"]
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            a["parentId"] = json!(id);
            a["parentTitle"] = t["title"].clone();
            out.push(a);
        }
    }
    Ok(out)
}

async fn respond(chat: &Router, msg: &Value, tx: &mpsc::Sender<Value>) -> Result<(), ()> {
    let frame = |kind: &str, mut body: Value| {
        body["channel"] = msg["channel"].clone();
        body["request"] = msg["request"].clone();
        body["type"] = kind.into();
        body
    };
    if msg["type"] == "librarySync" {
        let path = match msg["collection"].as_str() {
            Some("chats") => "/v3/chats/sync",
            Some("meetings") => "/v3/meetings/sync",
            Some("notes") => "/v3/notes/sync",
            Some("meetingPrivate") => "/v3/meetings/devices/exchange",
            _ => return Err(()),
        };
        let body = msg["body"].as_object().ok_or(())?;
        let mut req = Request::post(path).header("content-type", "application/json");
        if msg["collection"] == "meetingPrivate" {
            let peer: MeetingPeer =
                serde_json::from_value(msg["meetingPeer"].clone()).map_err(|_| ())?;
            req = req.extension(peer);
        }
        let req = req
            .body(Body::from(serde_json::to_vec(body).map_err(|_| ())?))
            .map_err(|_| ())?;
        let response = chat.clone().oneshot(req).await.unwrap();
        if !response.status().is_success() {
            return Err(());
        }
        let bytes = to_bytes(response.into_body(), 255 * 1024)
            .await
            .map_err(|_| ())?;
        let body: Value = serde_json::from_slice(&bytes).map_err(|_| ())?;
        let reply = frame("libraryResult", json!({"body":body}));
        if reply.to_string().len() > 256 * 1024 {
            return Err(());
        }
        return tx.send(reply).await.map_err(|_| ());
    }
    let thread = msg["thread"].as_str().unwrap_or_default();
    if !matches!(msg["type"].as_str(), Some("list" | "create" | "approvals")) && !hex_thread(thread)
    {
        return Err(());
    }
    let path = format!("/v3/chat/threads/{thread}");
    let details = msg["details"] == true;
    let value = match msg["type"].as_str() {
        Some("list") => {
            let rows = read_json(chat, "/v3/chat/threads").await?;
            let rows = rows.as_array().ok_or(())?;
            // Detailed phones get the desktop card order; older phones keep the engine order.
            let threads = if details {
                cards::order(rows)
                    .into_iter()
                    .map(|r| thread_row(r, true))
                    .collect::<Vec<_>>()
            } else {
                rows.iter().map(|r| thread_row(r, false)).collect()
            };
            frame("threads", json!({"threads":threads}))
        }
        Some("create") => {
            let title = msg["title"]
                .as_str()
                .map(|t| t.chars().take(80).collect::<String>());
            let view = post_json(chat, "/v3/chat/threads", json!({"title": title})).await?;
            let id = view["id"].as_str().filter(|id| hex_thread(id)).ok_or(())?;
            frame("created", json!({"threadId":id,"title":view["title"]}))
        }
        Some("approvals") => {
            let mut approvals = all_approvals(chat).await?;
            let mut value = frame("approvals", json!({"approvals":approvals}));
            while value.to_string().len() > 240 * 1024 && approvals.pop().is_some() {
                value = frame("approvals", json!({"approvals":approvals}));
            }
            value
        }
        Some("approve") => {
            let id = msg["approval"]
                .as_str()
                .filter(|id| request_id(id))
                .ok_or(())?;
            let decision = msg["decision"]
                .as_str()
                .filter(|d| {
                    !d.is_empty() && d.len() <= 40 && d.bytes().all(|b| b.is_ascii_alphabetic())
                })
                .ok_or(())?;
            let mut body = json!({"decision": decision});
            if let Some(child) = msg["child"].as_str() {
                if !hex_thread(child) {
                    return Err(());
                }
                body["threadId"] = json!(child);
            }
            post_json(chat, &format!("{path}/approvals/{id}"), body).await?;
            frame("approved", json!({}))
        }
        Some("open") => {
            // Subscribe before reading so a run finishing during the snapshot cannot be missed.
            let mut completions = EVENTS.subscribe();
            let mut changes = QUESTIONS.subscribe();
            let row = read_json(chat, &path).await?;
            let mut running = row["runInProgress"] == true;
            let snapshot = |row: &Value| -> Result<Value, ()> {
                let mut messages: Vec<_> = row["messages"]
                    .as_array()
                    .ok_or(())?
                    .iter()
                    .map(|m| phone_message(m, details))
                    .collect();
                if details {
                    attach_changed_files(row, &mut messages);
                    attach_work_steps(row, &mut messages);
                }
                let mut value = frame("snapshot", json!({"messages":messages}));
                if details {
                    value["pendingQuestions"] = json!(pending(row));
                    value["pendingApprovals"] = json!(approvals(row));
                    value["runInProgress"] = json!(row["runInProgress"] == true);
                }
                Ok(value)
            };
            let mut last = (pending(&row), approvals(&row));
            let mut turns = row["checkpointTurns"].clone();
            let mut settle = details;
            tx.send(snapshot(&row)?).await.map_err(|_| ())?;
            while running || details {
                // Idle open threads wait for local events without polling the engine or relay.
                let finished = tokio::select! {
                    _ = tokio::time::sleep(CHECKPOINT_SETTLE), if settle => {
                        settle = false;
                        false
                    }
                    event = changes.recv(), if details => {
                        if let Ok(id) = event && id != thread { continue; }
                        false
                    }
                    event = completions.recv() => {
                        if let Ok(event) = &event && event["thread"] != thread { continue; }
                        // A new approval only refreshes the cards; a finished run takes a snapshot.
                        event.is_ok_and(|e| e["kind"] == "finished")
                    }
                    _ = tokio::time::sleep(Duration::from_secs(10)), if running => false,
                };
                let row = read_json(chat, &path).await?;
                let questions = (pending(&row), approvals(&row));
                let files_changed = details && row["checkpointTurns"] != turns;
                if row["runInProgress"] != true
                    && (running
                        || finished
                        || !last.0.is_empty()
                        || !last.1.is_empty()
                        || files_changed)
                {
                    settle = details && (running || finished);
                    turns = row["checkpointTurns"].clone();
                    tx.send(snapshot(&row)?).await.map_err(|_| ())?;
                } else if details && questions != last {
                    tx.send(frame(
                        "questions",
                        json!({"pendingQuestions":questions.0,"pendingApprovals":questions.1}),
                    ))
                    .await
                    .map_err(|_| ())?;
                }
                last = questions;
                running = row["runInProgress"] == true;
            }
            return Ok(());
        }
        Some("answer") => {
            let id = msg["question"]
                .as_str()
                .filter(|id| request_id(id))
                .ok_or(())?;
            let req = Request::post(format!("{path}/questions/{id}"))
                .header("content-type", "application/json")
                .body(Body::from(json!({"answers":msg["answers"]}).to_string()))
                .map_err(|_| ())?;
            if !chat
                .clone()
                .oneshot(req)
                .await
                .unwrap()
                .status()
                .is_success()
            {
                return Err(());
            }
            frame("answered", json!({}))
        }
        Some("thumbnail") => {
            let data = thumbnail::fetch(chat, &path, msg["file"].as_str().ok_or(())?).await?;
            let value = frame("thumbnail", json!({"data":data}));
            if value.to_string().len() > thumbnail::FRAME_LIMIT {
                return Err(());
            }
            value
        }
        Some("send") => {
            let mut changes = QUESTIONS.subscribe();
            let mut asks = EVENTS.subscribe();
            let mut body = json!({"text":msg["text"],"messageId":msg["request"],"phoneApproves":msg["approvalCards"] == true});
            // A phone outbox can flush while a run is going: queue behind it instead of failing.
            if msg["approvalCards"] == true
                && read_json(chat, &path).await?["runInProgress"] == true
            {
                body["dispatchMode"] = json!({"type":"queue_after_active"});
            }
            let req = Request::post(format!("{path}/messages"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .map_err(|_| ())?;
            let res = chat.clone().oneshot(req).await.unwrap();
            if !res.status().is_success() {
                return Err(());
            }
            // The Mac has the message: a phone flushing its outbox can let go of it now.
            tx.send(frame("accepted", json!({})))
                .await
                .map_err(|_| ())?;
            // Queued, or already stored by an earlier attempt: no stream of its own. `done` makes
            // the phone reopen the thread and follow the run there.
            if res.status() == StatusCode::ACCEPTED {
                return tx.send(frame("done", json!({}))).await.map_err(|_| ());
            }
            let mut stream = res.into_body().into_data_stream();
            let mut last_questions = (Vec::new(), Vec::new());
            let mut bytes = Vec::new();
            let mut last_reply: Option<(Value, Instant)> = None;
            loop {
                let chunk = tokio::select! {
                    change = async {
                        tokio::select! {
                            id = changes.recv() => id.ok(),
                            // Other threads and finished runs read as "not this thread".
                            e = asks.recv() => Some(e.ok().filter(|e| e["kind"] == "approval").and_then(|e| e["thread"].as_str().map(str::to_owned)).unwrap_or_default()),
                        }
                    }, if details => {
                        if change.as_deref().is_some_and(|id| id != thread) { continue; }
                        let row = read_json(chat, &path).await?;
                        let questions = (pending(&row), approvals(&row));
                        if questions != last_questions {
                            tx.send(frame("questions", json!({"pendingQuestions": questions.0, "pendingApprovals": questions.1}))).await.map_err(|_| ())?;
                            last_questions = questions;
                        }
                        continue;
                    }
                    chunk = stream.next() => chunk,
                };
                let Some(chunk) = chunk else { break };
                bytes.extend_from_slice(&chunk.map_err(|_| ())?);
                if bytes.len() > 1024 * 1024 {
                    return Err(());
                }
                while let Some(end) = bytes.windows(2).position(|b| b == b"\n\n") {
                    let block = bytes.drain(..end + 2).collect::<Vec<_>>();
                    let text = std::str::from_utf8(&block).map_err(|_| ())?;
                    let kind = text
                        .lines()
                        .find_map(|l| l.strip_prefix("event:"))
                        .map(str::trim);
                    let Some(data) = text.lines().find_map(|l| l.strip_prefix("data:")) else {
                        continue;
                    };
                    match kind {
                        Some("done" | "reply") => {
                            let value: Value = serde_json::from_str(data).map_err(|_| ())?;
                            let markdown = &value["markdown"];
                            let done = kind == Some("done");
                            if last_reply.as_ref().is_none_or(|(last, sent)| {
                                markdown != last && (done || sent.elapsed() >= REVISION_INTERVAL)
                            }) && (done
                                || markdown.as_str().is_some_and(|text| !text.is_empty()))
                            {
                                tx.send(frame("reply", json!({"text":markdown})))
                                    .await
                                    .map_err(|_| ())?;
                                last_reply = Some((markdown.clone(), Instant::now()));
                            }
                            if done {
                                tx.send(frame("done", json!({}))).await.map_err(|_| ())?;
                                return Ok(());
                            }
                        }
                        Some("failure") => return Err(()),
                        _ => {}
                    }
                }
            }
            return Err(());
        }
        _ => return Err(()),
    };
    tx.send(value).await.map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::Path, routing::get};

    #[test]
    fn thread_rows_carry_updated_at_only_for_detailed_phones() {
        let r = json!({"id":"t","title":"Chat","projectId":"p","projectTitle":"Project","updatedAt":"2026-12-01T10:00:00.000Z"});
        assert_eq!(thread_row(&r, false), json!({"id":"t","title":"Chat"}));
        assert_eq!(
            thread_row(&r, true),
            json!({"id":"t","title":"Chat","projectId":"p","projectTitle":"Project","updatedAt":"2026-12-01T10:00:00.000Z",
                   "status":null,"tier":3,"pinned":false,"main":false})
        );
        let bare = json!({"id":"t","title":"Chat"});
        assert!(thread_row(&bare, true).get("updatedAt").is_none());
    }

    #[test]
    fn snapshot_messages_keep_legacy_text_and_detailed_attachments() {
        let plain = json!({"markdown":"hi"});
        let empty = json!({"markdown":"hi","attachments":[]});
        let one = json!({"markdown":"","attachments":[{"type":"image"}]});
        let mixed = json!({"markdown":"Look\n","attachments":[{"type":"image"},{"type":"image"},{"type":"file"}]});
        for details in [false, true] {
            let text = phone_message(&plain, details);
            assert_eq!(text["text"], "hi");
            assert!(text.get("attachmentCounts").is_none());
            assert!(text.get("attachments").is_none());
            let empty = phone_message(&empty, details);
            assert!(empty.get("attachmentCounts").is_none());
            assert_eq!(empty.get("attachments").is_some(), details);
            assert_eq!(
                phone_message(&one, details)["attachmentCounts"],
                json!({"images":1,"files":0})
            );
            assert_eq!(
                phone_message(&mixed, details)["attachmentCounts"],
                json!({"images":2,"files":1})
            );
        }
        assert_eq!(phone_message(&one, false)["text"], "📎 1 image");
        let legacy = phone_message(&mixed, false);
        assert_eq!(legacy["text"], "Look\n\n📎 2 images · 1 file");
        assert!(legacy.get("attachments").is_none());
        let detailed = phone_message(&mixed, true);
        assert_eq!(detailed["text"], mixed["markdown"]);
        assert_eq!(detailed["attachments"], mixed["attachments"]);
    }

    #[test]
    fn detailed_snapshots_carry_each_turns_changed_files_on_its_last_assistant_message() {
        let files: Vec<_> = (0..CHANGED_FILES_CAP + 5)
            .map(|i| json!({"path":format!("f{i}.rs"),"additions":i,"deletions":0}))
            .collect();
        let row = json!({
            "messages":[
                {"id":"u1","role":"user","markdown":"edit","runId":"r1"},
                {"id":"a1","role":"assistant","markdown":"working","runId":"r1"},
                {"id":"a2","role":"assistant","markdown":"done","runId":"r1"},
                {"id":"u2","role":"user","markdown":"just chat","runId":"r2"},
                {"id":"a3","role":"assistant","markdown":"hello","runId":"r2"}],
            "checkpointTurns":[
                {"runId":"r1","ordinal":1,"fileCount":CHANGED_FILES_CAP + 5,"files":files},
                {"runId":"r2","ordinal":2,"fileCount":0,"files":[]}]});
        let build = |details| {
            let mut m: Vec<_> = row["messages"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| phone_message(m, details))
                .collect();
            if details {
                attach_changed_files(&row, &mut m);
            }
            m
        };
        let m = build(true);
        assert!(m[0].get("changedFiles").is_none() && m[1].get("changedFiles").is_none());
        assert!(m[3].get("changedFiles").is_none() && m[4].get("changedFiles").is_none());
        assert_eq!(m[2]["changedFiles"]["count"], CHANGED_FILES_CAP + 5);
        assert_eq!(
            m[2]["changedFiles"]["files"].as_array().unwrap().len(),
            CHANGED_FILES_CAP
        );
        assert_eq!(
            m[2]["changedFiles"]["files"][1],
            json!({"path":"f1.rs","additions":1,"deletions":0})
        );
        // Only the newest turns carry a list, keeping snapshots under the relay's frame limit.
        let busy: Vec<_> = (0..CHANGED_FILES_TURNS + 3).map(|i| json!({"id":format!("a{i}"),"role":"assistant","markdown":"x","runId":format!("r{i}")})).collect();
        let turns: Vec<_> = (0..CHANGED_FILES_TURNS + 3).map(|i| json!({"runId":format!("r{i}"),"ordinal":i,"fileCount":1,"files":[{"path":"a","additions":1,"deletions":0}]})).collect();
        let mut out: Vec<_> = busy.iter().map(|m| phone_message(m, true)).collect();
        attach_changed_files(&json!({"messages":busy,"checkpointTurns":turns}), &mut out);
        assert_eq!(
            out.iter()
                .filter(|m| m.get("changedFiles").is_some())
                .count(),
            CHANGED_FILES_TURNS
        );
        assert!(out[2].get("changedFiles").is_none() && out[3].get("changedFiles").is_some());
        // Older clients never see the new field, and projectless chats have no turns at all.
        assert!(build(false).iter().all(|m| m.get("changedFiles").is_none()));
        let mut none = vec![phone_message(&row["messages"][2], true)];
        attach_changed_files(
            &json!({"messages":row["messages"],"checkpointTurns":[]}),
            &mut none,
        );
        assert!(none[0].get("changedFiles").is_none());
    }

    #[test]
    fn detailed_snapshots_list_a_finished_turns_tool_steps_capped_and_clipped() {
        let step = |id: &str, run: &str, kind: &str, detail: &str| json!({"id":id,"runId":run,"type":kind,"detail":detail,"output":"SECRET"});
        let mut activity: Vec<_> = (0..WORK_STEPS_CAP + 4)
            .map(|i| {
                step(
                    &format!("s{i}"),
                    "r1",
                    "command_execution",
                    &format!("pnpm  test\n{i}"),
                )
            })
            .collect();
        activity.push(step("e", "r1", "file_change", &"x".repeat(500)));
        activity.push(step("live", "r3", "file_search", "todo"));
        let row = json!({
            "activeRunId":"r3",
            "messages":[
                {"id":"a1","role":"assistant","markdown":"done","runId":"r1"},
                {"id":"a2","role":"assistant","markdown":"chat only","runId":"r2"},
                {"id":"a3","role":"assistant","markdown":"working","runId":"r3"}],
            "activity":activity});
        let mut m: Vec<_> = row["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| phone_message(m, true))
            .collect();
        attach_work_steps(&row, &mut m);
        let w = &m[0]["workSteps"];
        assert_eq!(w["count"], WORK_STEPS_CAP + 5);
        assert_eq!(w["steps"].as_array().unwrap().len(), WORK_STEPS_CAP);
        assert_eq!(
            w["steps"][2],
            json!({"type":"command_execution","detail":"pnpm test 2"})
        );
        // Output never leaves the Mac; turns with no steps and the running turn carry nothing.
        assert!(!w.to_string().contains("SECRET"));
        assert!(m[1].get("workSteps").is_none() && m[2].get("workSteps").is_none());
        let long = row["activity"]
            .as_array()
            .unwrap()
            .iter()
            .position(|a| a["type"] == "file_change")
            .unwrap();
        let mut tail = vec![phone_message(&row["messages"][0], true)];
        attach_work_steps(
            &json!({"messages":[row["messages"][0]],"activity":[row["activity"][long]]}),
            &mut tail,
        );
        assert_eq!(
            tail[0]["workSteps"]["steps"][0]["detail"]
                .as_str()
                .unwrap()
                .len(),
            WORK_STEP_CHARS
        );
        // Older clients never see the new field.
        assert!(
            phone_message(&row["messages"][0], false)
                .get("workSteps")
                .is_none()
        );
    }

    #[tokio::test]
    async fn open_with_details_reads_checkpoints_that_land_just_after_the_run() {
        let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = reads.clone();
        let chat = Router::new().route("/v3/chat/threads/{id}", get(move || {
            let n = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async move {
                let turns = if n == 0 { json!([]) } else { json!([{"runId":"r1","ordinal":1,"fileCount":1,"files":[{"path":"a.rs","additions":2,"deletions":1}]}]) };
                Json(json!({"messages":[{"id":"a","role":"assistant","markdown":"Done","runId":"r1"}],"checkpointTurns":turns,"runInProgress":false}))
            }
        }));
        let (tx, mut rx) = mpsc::channel(8);
        let id = "b".repeat(64);
        tokio::time::pause();
        let task = tokio::spawn(async move {
            let _ = respond(
                &chat,
                &json!({"type":"open","request":"r","channel":"c","thread":id,"details":true}),
                &tx,
            )
            .await;
        });
        let first = rx.recv().await.unwrap();
        assert!(first["messages"][0].get("changedFiles").is_none());
        let second = rx.recv().await.unwrap();
        assert_eq!(
            second["messages"][0]["changedFiles"],
            json!({"count":1,"files":[{"path":"a.rs","additions":2,"deletions":1}]})
        );
        task.abort();
    }

    #[test]
    fn reconnect_backoff_doubles_with_jitter_and_caps_at_five_minutes() {
        let mut backoff = Backoff::new();
        for seconds in [3, 6, 12, 24, 48, 96, 192, 300, 300] {
            assert_eq!(backoff.next(seconds * 250), Duration::from_secs(seconds));
        }
        assert_eq!(backoff.next(0), Duration::from_secs(225));
        assert_eq!(backoff.next(150_000), MAX_BACKOFF);
        assert_eq!(Backoff::new().next(0), Duration::from_secs(3));
        assert_eq!(Backoff::new().next(1_500), Duration::from_millis(3_750));
    }

    #[tokio::test]
    async fn renews_on_one_socket_until_the_local_lease_expires() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let current = || Lease {
            token: "d1.synthetic.signature".into(),
            account: "synthetic".into(),
            refreshed: Some(Instant::now()),
        };
        let (tx, rx) = watch::channel(Some(current()));
        let host = tokio::spawn(async move {
            run_socket(Router::new(), "synthetic".into(), rx, &url).await;
        });
        let (stream, _) = listener.accept().await.unwrap();
        let mut server = tokio_tungstenite::accept_async(stream).await.unwrap();
        // Wait until the host finished its handshake and reads frames, otherwise the
        // 10 s connect timeout fires once simulated time jumps ahead.
        server.send(Message::Ping("ready".into())).await.unwrap();
        assert_eq!(
            server.next().await.unwrap().unwrap(),
            Message::Pong("ready".into())
        );
        tokio::time::pause();
        tokio::task::yield_now().await;

        for _ in 0..2 {
            for _ in 0..18 {
                tx.send_replace(Some(current()));
                tokio::time::advance(Duration::from_secs(15)).await;
            }
            let frame = server.next().await.unwrap().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),
                json!({"type":"renew","credential":"d1.synthetic.signature"})
            );
            server
                .send(Message::text(r#"{"type":"renewed"}"#))
                .await
                .unwrap();
            // FIFO on the socket. A Pong proves the host processed the preceding
            // renewal acknowledgement before simulated time starts advancing again.
            server.send(Message::Ping("barrier".into())).await.unwrap();
            assert_eq!(
                server.next().await.unwrap().unwrap(),
                Message::Pong("barrier".into())
            );
        }
        tokio::time::advance(LEASE_TTL).await;
        assert!(matches!(server.next().await, Some(Ok(Message::Close(_)))));
        drop(tx);
        host.await.unwrap();
    }

    #[tokio::test]
    async fn translates_engine_routes_and_streams_complete_revisions() {
        let id = "a".repeat(64);
        let thread = id.clone();
        let chat = Router::new()
            .route("/v3/chat/threads", get(move || async move {
                Json(json!([{"id":thread,"title":"Synthetic"}]))
            }))
            .route("/v3/chat/threads/{id}", get(||async {
                Json(json!({"messages":[{"id":"m1","role":"user","markdown":"Hi"}]}))
            }))
            .route("/v3/chat/threads/{id}/messages",post(|Json(body):Json<Value>|async move {
                assert_eq!(body["messageId"],"r");
                assert_eq!(body["text"],"Hi");
                assert_eq!(body["phoneApproves"], false);
                "event: reply\ndata: {\"markdown\":\"O\"}\n\nevent: reply\ndata: {\"markdown\":\"Ol\"}\n\nevent: reply\ndata: {\"markdown\":\"Ola\"}\n\nevent: done\ndata: {\"markdown\":\"OK\"}\n\n"
            }));
        let (tx, mut rx) = mpsc::channel(8);
        for kind in ["list", "open", "send"] {
            respond(
                &chat,
                &json!({"type":kind,"request":"r","channel":"c","thread":id,"text":"Hi"}),
                &tx,
            )
            .await
            .unwrap();
        }
        assert_eq!(rx.recv().await.unwrap()["threads"][0]["id"], id);
        assert_eq!(rx.recv().await.unwrap()["messages"][0]["text"], "Hi");
        assert_eq!(rx.recv().await.unwrap()["type"], "accepted");
        for text in ["O", "OK"] {
            assert_eq!(rx.recv().await.unwrap()["text"], text);
        }
        assert_eq!(rx.recv().await.unwrap()["type"], "done");
    }

    #[tokio::test]
    async fn library_sync_forwards_notes_and_refuses_unknown_collections() {
        let chat = Router::new().route(
            "/v3/notes/sync",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body, json!({"op":"get","id":"n1"}));
                Json(json!({"id":"n1","markdown":"# Hi"}))
            }),
        );
        let (tx, mut rx) = mpsc::channel(2);
        let msg = |collection: &str| {
            json!({"type":"librarySync","request":"r","channel":"c","collection":collection,
                   "body":{"op":"get","id":"n1"}})
        };
        respond(&chat, &msg("notes"), &tx).await.unwrap();
        let reply = rx.recv().await.unwrap();
        assert_eq!(reply["type"], "libraryResult");
        assert_eq!(reply["body"]["markdown"], "# Hi");
        assert!(respond(&chat, &msg("secrets"), &tx).await.is_err());
    }

    #[tokio::test]
    async fn detailed_lists_come_as_cards_and_phones_create_and_approve_on_the_mac() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let c = "c".repeat(64);
        let (ta, tb) = (a.clone(), b.clone());
        let answered = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, Value)>::new()));
        let seen = answered.clone();
        let chat = Router::new()
            .route("/v3/chat/threads", get(move || {
                let (a, b) = (ta.clone(), tb.clone());
                async move { Json(json!([
                    {"id":a,"title":"Old","updatedAt":"2026-11-01T00:00:00Z","provider":"codex"},
                    {"id":b,"title":"Needs you","updatedAt":"2026-11-01T00:00:00Z",
                     "pendingRuntimeRequest":{"kind":"command","createdAt":"2026-12-04T09:00:00Z"},
                     "changes":[{"path":"a.rs","additions":4,"deletions":2}]},
                    {"id":"f".repeat(64),"title":"Gone","archived":true}])) }
            }).post(|Json(body): Json<Value>| async move {
                assert_eq!(body["title"], "From phone");
                Json(json!({"id":"c".repeat(64),"title":"From phone"}))
            }))
            .route("/v3/chat/threads/{id}", get(|Path(id): Path<String>| async move {
                Json(json!({"messages":[],"pendingApprovals":[{"requestId":format!("req-{}", &id[..1]),"prompt":"Run tests?",
                    "options":[{"decision":"accept","label":"Allow"}]}]}))
            }))
            .route("/v3/chat/threads/{id}/approvals/{request}", post(move |Path((id, request)): Path<(String, String)>, Json(body): Json<Value>| {
                let seen = seen.clone();
                async move { seen.lock().unwrap().push((format!("{id}/{request}"), body)); Json(Value::Null) }
            }));
        let (tx, mut rx) = mpsc::channel(8);
        let ask = |v: Value| {
            let mut v = v;
            v["request"] = json!("r");
            v["channel"] = json!("c");
            v
        };
        respond(&chat, &ask(json!({"type":"list","details":true})), &tx)
            .await
            .unwrap();
        let list = rx.recv().await.unwrap();
        let rows = list["threads"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "archived rows never reach the phone");
        assert_eq!(rows[0]["id"], b.as_str());
        assert_eq!(rows[0]["status"], "approval");
        assert_eq!(rows[0]["diff"], json!({"additions":4,"deletions":2}));
        assert_eq!(rows[1]["provider"], "codex");
        respond(&chat, &ask(json!({"type":"list"})), &tx)
            .await
            .unwrap();
        let legacy = rx.recv().await.unwrap();
        assert_eq!(legacy["threads"].as_array().unwrap().len(), 3);
        assert!(legacy["threads"][0].get("status").is_none());

        respond(
            &chat,
            &ask(json!({"type":"create","title":"From phone"})),
            &tx,
        )
        .await
        .unwrap();
        let created = rx.recv().await.unwrap();
        assert_eq!(created["type"], "created");
        assert_eq!(created["threadId"], c.as_str());

        respond(&chat, &ask(json!({"type":"approvals"})), &tx)
            .await
            .unwrap();
        let all = rx.recv().await.unwrap();
        assert_eq!(all["approvals"].as_array().unwrap().len(), 1);
        assert_eq!(all["approvals"][0]["parentId"], b.as_str());
        assert_eq!(all["approvals"][0]["parentTitle"], "Needs you");

        respond(
            &chat,
            &ask(json!({"type":"approve","thread":b,"approval":"req-b","decision":"accept"})),
            &tx,
        )
        .await
        .unwrap();
        assert_eq!(rx.recv().await.unwrap()["type"], "approved");
        respond(&chat, &ask(json!({"type":"approve","thread":b,"approval":"req-b","decision":"accept","child":c})), &tx).await.unwrap();
        assert_eq!(rx.recv().await.unwrap()["type"], "approved");
        let calls = answered.lock().unwrap().clone();
        assert_eq!(
            calls[0],
            (format!("{b}/req-b"), json!({"decision":"accept"}))
        );
        assert_eq!(calls[1].1, json!({"decision":"accept","threadId":c}));
        // Bad decisions, request ids and child threads never reach the Mac.
        for bad in [
            json!({"type":"approve","thread":b,"approval":"req-b","decision":"accept; rm"}),
            json!({"type":"approve","thread":b,"approval":"../x","decision":"accept"}),
            json!({"type":"approve","thread":b,"approval":"req-b","decision":"accept","child":"nope"}),
            json!({"type":"approve","thread":"short","approval":"req-b","decision":"accept"}),
        ] {
            assert!(respond(&chat, &ask(bad), &tx).await.is_err());
        }
        assert_eq!(answered.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn only_phones_with_approval_cards_keep_approvals_pending() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let chat = Router::new()
            .route(
                "/v3/chat/threads/{id}",
                get(|| async { Json(json!({"messages":[],"runInProgress":false})) }),
            )
            .route(
                "/v3/chat/threads/{id}/messages",
                post(move |Json(body): Json<Value>| {
                    let log = log.clone();
                    async move {
                        log.lock().unwrap().push(body["phoneApproves"].clone());
                        "event: done\ndata: {\"markdown\":\"OK\"}\n\n"
                    }
                }),
            );
        let (tx, mut rx) = mpsc::channel(8);
        let id = "e".repeat(64);
        for approvals in [json!(null), json!(true), json!("yes")] {
            respond(&chat, &json!({"type":"send","request":"r","channel":"c","thread":id,"text":"Hi","approvalCards":approvals}), &tx)
                .await
                .unwrap();
            for kind in ["accepted", "reply", "done"] {
                assert_eq!(rx.recv().await.unwrap()["type"], kind);
            }
        }
        assert_eq!(
            *seen.lock().unwrap(),
            vec![json!(false), json!(true), json!(false)]
        );
    }

    #[tokio::test]
    async fn phone_sends_queue_behind_a_running_turn_and_acknowledge_stored_retries() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let chat = Router::new()
            .route(
                "/v3/chat/threads/{id}",
                get(|| async { Json(json!({"messages":[],"runInProgress":true})) }),
            )
            .route(
                "/v3/chat/threads/{id}/messages",
                post(move |Json(body): Json<Value>| {
                    let log = log.clone();
                    async move {
                        log.lock().unwrap().push(body["dispatchMode"].clone());
                        (StatusCode::ACCEPTED, Json(Value::Null))
                    }
                }),
            );
        let (tx, mut rx) = mpsc::channel(8);
        let id = "f".repeat(64);
        respond(&chat, &json!({"type":"send","request":"r","channel":"c","thread":id,"text":"Hi","approvalCards":true}), &tx)
            .await
            .unwrap();
        assert_eq!(rx.recv().await.unwrap()["type"], "accepted");
        assert_eq!(rx.recv().await.unwrap()["type"], "done");
        assert_eq!(
            *seen.lock().unwrap(),
            vec![json!({"type":"queue_after_active"})]
        );
    }

    #[tokio::test]
    async fn open_snapshots_carry_pending_approvals() {
        let chat = Router::new().route("/v3/chat/threads/{id}", get(|| async {
            Json(json!({"messages":[],"runInProgress":false,"pendingApprovals":[{"requestId":"q1","prompt":"Push?"}]}))
        }));
        let (tx, mut rx) = mpsc::channel(4);
        let id = "d".repeat(64);
        let task = tokio::spawn(async move {
            let _ = respond(
                &chat,
                &json!({"type":"open","request":"r","channel":"c","thread":id,"details":true}),
                &tx,
            )
            .await;
        });
        let first = rx.recv().await.unwrap();
        assert_eq!(first["pendingApprovals"][0]["requestId"], "q1");
        task.abort();
    }

    #[test]
    fn only_terminal_runs_and_live_pending_requests_emit_private_events() {
        let mut rx = EVENTS.subscribe();
        for (name, status, kind) in [
            ("run.updated", "completed", "finished"),
            ("runtime-request.created", "pending", "approval"),
        ] {
            observe(
                name,
                "thread",
                &json!({"id":"event","status":status,"responseCapability":{"type":"live"},"text":"private"}),
            );
            assert_eq!(
                rx.try_recv().unwrap(),
                json!({"type":"event","kind":kind,"event":"event","thread":"thread"})
            );
        }
        observe(
            "message.updated",
            "thread",
            &json!({"id":"message","text":"private"}),
        );
        assert!(rx.try_recv().is_err());
    }
}
