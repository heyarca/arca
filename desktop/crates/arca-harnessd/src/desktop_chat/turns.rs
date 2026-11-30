use super::*;
use arca_t3::{DispatchMode, ThreadId, ThreadItem, ThreadStream};
use axum::response::sse::{Event, KeepAlive, Sse};
use std::convert::Infallible;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

#[derive(Deserialize)]
pub(super) struct Send {
    text: String,
    #[serde(default, rename = "dispatchMode")]
    dispatch_mode: DispatchMode,
    selection: Option<Selection>,
    #[serde(rename = "messageId")]
    message_id: String,
}
type Frames = mpsc::Sender<std::result::Result<Event, Infallible>>;
async fn emit(tx: &Frames, kind: &str, data: Value) {
    let _ = tx
        .send(Ok(Event::default().event(kind).data(data.to_string())))
        .await;
}

pub(super) async fn send(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Send>,
) -> Result<Response> {
    let turn = s.admit_turn()?;
    s.require_visible(&id)?;
    let follow_up = input.dispatch_mode != DispatchMode::StartImmediately;
    let desktop_alert = !input.selection.as_ref().is_some_and(|s| s.talk_turn);
    let text = input.text.clone();
    let (rpc, mut stream, mid) = dispatch(&s, &id, input).await?;
    let (tx, rx) = mpsc::channel(64);
    let frames = (!follow_up).then_some(tx);
    tokio::spawn(async move {
        let _turn = turn;
        match follow(
            &rpc,
            &mut stream,
            &id,
            &mid,
            frames.as_ref(),
            true,
            desktop_alert,
        )
        .await
        {
            Ok(reply) if reply.is_null() => {} // Steers belong to the already-running turn.
            Ok(reply) => {
                let answer = reply["markdown"].as_str().unwrap_or("").to_owned();
                if let Some(tx) = &frames {
                    emit(tx, "done", reply).await;
                }
                // A queued message can be edited before it starts.
                let text = if follow_up {
                    s.detail(&id).await.ok().and_then(|p| {
                        p["messages"].as_array()?.iter().find(|m| m["id"] == mid)?["text"]
                            .as_str()
                            .map(str::to_owned)
                    })
                } else {
                    Some(text)
                };
                let Some(text) = text else { return };
                super::brain::after_turn(s, id, mid, text, answer);
            }
            Err(e) => {
                if let Some(tx) = &frames {
                    emit(tx, "failure", json!(e.0)).await;
                }
            }
        }
    });
    if follow_up {
        // Queue/steer commands acknowledge storage. The existing turn keeps its own SSE stream.
        return Ok((StatusCode::ACCEPTED, Json(Value::Null)).into_response());
    }
    Ok(Sse::new(ReceiverStream::new(rx))
        .keep_alive(KeepAlive::default())
        .into_response())
}
async fn dispatch(s: &App, id: &str, input: Send) -> Result<(T3Client, ThreadStream, String)> {
    if input.text.trim().is_empty()
        || input.text.len() > 128 * 1024
        || input.message_id.len() != 36
        || !input
            .message_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        return Err(Failure("invalid chat message"));
    }
    let p = s.detail(id).await?;
    let rpc = s.rpc().await?;
    let saved = &p["thread"]["modelSelection"];
    let mut requested = input.selection.unwrap_or_default();
    let original_provider = saved["instanceId"]
        .as_str()
        .ok_or(Failure("missing provider"))?;
    let provider = requested
        .provider
        .get_or_insert_with(|| original_provider.to_owned());
    if provider == original_provider && requested.model.is_none() {
        requested.model = Some(
            saved["model"]
                .as_str()
                .ok_or(Failure("missing model"))?
                .to_owned(),
        );
    }
    if requested.access.is_none() && requested.provider.as_deref() == Some(original_provider) {
        requested.access = p["thread"]["runtimeMode"].as_str().map(str::to_owned);
    }
    let (mut selection, mode) = choose(&rpc, &requested).await?;
    if selection["model"] == saved["model"] && selection["instanceId"] == saved["instanceId"] {
        picker::inherit_options(&mut selection, saved);
    }
    let immediate = input.dispatch_mode == DispatchMode::StartImmediately;
    if immediate && &selection != saved {
        rpc.unary("orchestration.dispatchCommand", &json!({
            "type":"thread.model-selection.set","threadId":id,"commandId":random_id(),"modelSelection":selection
        })).await?;
    }
    if immediate && p["thread"]["runtimeMode"] != mode {
        rpc.unary("orchestration.dispatchCommand", &json!({"type":"thread.runtime-mode.set","commandId":random_id(),"threadId":id,"runtimeMode":mode})).await?;
    }
    let mut stream = rpc.subscribe_thread(ThreadId::new(id), None, true).await?;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(item) = stream.next().await {
            if matches!(item?, ThreadItem::Synchronized) {
                return Ok(());
            }
        }
        Err(Failure("thread subscription ended"))
    })
    .await
    .map_err(|_| Failure("thread subscription timed out"))??;
    let mid = input.message_id;
    rpc.unary("orchestration.dispatchCommand",&json!({"type":"message.dispatch","commandId":format!("send-{mid}"),"messageId":mid,"threadId":id,"text":input.text,"modelSelection":selection,"attachments":[],"dispatchMode":input.dispatch_mode,"createdBy":"user","creationSource":"web"})).await?;
    eprintln!(
        "Arca chat dispatched via {}",
        selection["instanceId"].as_str().unwrap_or("unknown")
    );
    Ok((rpc, stream, mid))
}

/// A stateless subscription turn for private text. The dedicated RPC cannot
/// downgrade to message.dispatch when a stale or external engine lacks it.
const TOOLLESS_RPC: &str = "orchestration.toollessTurn";

fn require_toolless(binary: &std::path::Path) -> Result<()> {
    let version = std::fs::read_to_string(binary.with_file_name("ARCA_TOOLLESS"));
    if version.is_ok_and(|v| v.trim() == "2") {
        Ok(())
    } else {
        Err(Failure(
            "this engine cannot run memory jobs with all tools disabled",
        ))
    }
}

fn toolless_request(model: &Value, text: &str) -> Value {
    json!({"instanceId":model["instanceId"], "model":model["model"], "text":text,
           "toolless":true, "subscriptionOnly":true})
}

pub(super) async fn toolless(s: &App, text: &str) -> Result<String> {
    let _turn = s.admit_turn()?;
    require_toolless(&s.binary)?;
    let rpc = s.rpc().await?;
    let selection = Selection {
        subscription_only: true,
        toolless: true,
        ..Default::default()
    };
    let (model, _) = choose(&rpc, &selection).await?;
    let reply = rpc
        .unary(TOOLLESS_RPC, &toolless_request(&model, text))
        .await?;
    reply["text"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or(Failure("empty subscription reply"))
}

#[cfg(test)]
mod toolless_tests {
    use super::*;

    #[test]
    fn refuses_missing_and_unknown_markers() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("t3");
        let marker = dir.path().join("ARCA_TOOLLESS");
        assert!(require_toolless(&binary).is_err());
        std::fs::write(&marker, "3").unwrap();
        assert!(require_toolless(&binary).is_err());
        std::fs::write(&marker, "1").unwrap();
        assert!(require_toolless(&binary).is_err());
        std::fs::write(&marker, "2\n").unwrap();
        assert!(require_toolless(&binary).is_ok());
    }

    #[test]
    fn private_text_always_uses_a_subscription_without_thread_reuse() {
        let input = toolless_request(
            &json!({"instanceId":"codex","model":"m","options":{"tools":true}}),
            "quoted text",
        );
        assert_eq!(
            input,
            json!({"instanceId":"codex","model":"m","text":"quoted text","subscriptionOnly":true,"toolless":true})
        );
        assert_eq!(TOOLLESS_RPC, "orchestration.toollessTurn");
    }
}

/// Dispatch one turn without a client stream; `follow` then waits for it.
pub(super) async fn start(
    s: &App,
    id: &str,
    text: String,
    selection: Selection,
) -> Result<(T3Client, ThreadStream, String)> {
    dispatch(
        s,
        id,
        Send {
            text,
            selection: Some(selection),
            dispatch_mode: DispatchMode::StartImmediately,
            message_id: uuid::Uuid::new_v4().to_string(),
        },
    )
    .await
}

/// Run one turn without a client stream and return the final assistant message.
pub(super) async fn background(
    s: &App,
    id: &str,
    text: String,
    selection: Selection,
) -> Result<Value> {
    let (rpc, mut stream, mid) = start(s, id, text, selection).await?;
    let visible = s.memory.memory_thread().as_deref() != Some(id);
    follow(&rpc, &mut stream, id, &mid, None, visible, visible).await
}

pub(super) async fn follow(
    rpc: &T3Client,
    stream: &mut ThreadStream,
    id: &str,
    mid: &str,
    tx: Option<&Frames>,
    notify_phone: bool,
    desktop_alert: bool,
) -> Result<Value> {
    let mut run = String::new();
    let mut last = Value::Null;
    let mut first = true;
    while let Some(item) = stream.next().await {
        let item = item?;
        if let ThreadItem::Snapshot { projection, .. } = &item
            && projection["turnItems"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|i| is_steer(i, mid))
        {
            return Ok(Value::Null);
        }
        if let ThreadItem::Snapshot { projection, .. } = &item
            && let Some(active) = projection["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| r["userMessageId"] == mid)
        {
            run = active["id"]
                .as_str()
                .ok_or(Failure("invalid run identity"))?
                .to_string();
            if let Some(reply) = projection["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .rev()
                .find(|m| m["runId"] == run && m["role"] == "assistant")
            {
                last = reply.clone();
            }
            if notify_phone {
                arca_relay_link::observe("run.updated", id, active);
            }
            if desktop_alert {
                report_event("run.updated", id, active);
                for question in super::questions::pending(projection).filter(|q| q["runId"] == run)
                {
                    desktop_event("question", id, &question["requestId"]);
                }
            }
            match active["status"].as_str() {
                Some("completed") if !last.is_null() => return Ok(message(&last)),
                Some("completed" | "failed" | "cancelled" | "interrupted" | "rolled_back") => {
                    return Err(Failure("run ended without an assistant reply"));
                }
                _ => {}
            }
            for req in projection["runtimeRequests"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| r["runId"] == run)
            {
                handle_request(rpc, id, req).await?;
            }
        }
        let ThreadItem::Event { event, .. } = item else {
            continue;
        };
        if event.thread_id.as_str() != id {
            continue;
        }
        let p = event.payload;

        match event.event_type.as_str() {
            "run.created" | "run.updated" if p["userMessageId"] == mid => {
                run = p["id"]
                    .as_str()
                    .ok_or(Failure("invalid run identity"))?
                    .to_string();
                if notify_phone {
                    arca_relay_link::observe(&event.event_type, id, &p);
                }
                if desktop_alert {
                    report_event("run.updated", id, &p);
                }
                match p["status"].as_str() {
                    Some("completed") => {
                        if last.is_null() {
                            return Err(Failure("run completed without an assistant message"));
                        }
                        eprintln!("Arca chat completed");
                        return Ok(message(&last));
                    }
                    Some("failed" | "cancelled" | "interrupted" | "rolled_back") => {
                        return Err(Failure("provider run ended without completion"));
                    }
                    _ => {}
                }
            }
            "message.created" | "message.updated"
                if !run.is_empty() && p["runId"] == run && p["role"] == "assistant" =>
            {
                if first && p["text"].as_str().is_some_and(|s| !s.is_empty()) {
                    eprintln!("Arca chat first assistant text");
                    first = false
                }
                if let Some(tx) = tx {
                    emit(tx, "reply", message(&p)).await;
                }
                last = p;
            }
            "turn-item.updated" if is_steer(&p, mid) => return Ok(Value::Null),
            "turn-item.updated" if !run.is_empty() && p["runId"] == run => {
                if notify_phone && p["type"] == "user_input_request" {
                    desktop_event("refresh", id, &p["requestId"]);
                }
                if let (Some(tx), Some(row)) = (tx, work_item(&p)) {
                    emit(tx, "activity", row).await;
                }
            }
            "runtime-request.created" | "runtime-request.updated"
                if !run.is_empty()
                    && event.run_id.as_deref().or_else(|| p["runId"].as_str())
                        == Some(run.as_str()) =>
            {
                if notify_phone && p["kind"] == "user_input" {
                    if desktop_alert {
                        report_event("request", id, &p);
                    } else {
                        desktop_event("refresh", id, &p["id"]);
                    }
                }
                if notify_phone {
                    arca_relay_link::observe(&event.event_type, id, &p);
                }
                handle_request(rpc, id, &p).await?
            }
            _ => {}
        }
    }
    Err(Failure(
        "engine stream disconnected; check the thread before retrying",
    ))
}
pub(super) fn is_steer(item: &Value, mid: &str) -> bool {
    item["messageId"] == mid
        && item["type"] == "user_message"
        && matches!(
            item["inputIntent"].as_str(),
            Some("steer" | "promoted_queued_to_steer")
        )
}

// Private stdout pipe to the Electron parent. Only opaque IDs and a fixed event kind cross it.
fn desktop_event(kind: &str, thread: &str, event: &Value) {
    if let Some(id) = event.as_str() {
        println!(
            "chat-event {}",
            json!({"kind":kind, "thread":thread, "id":id})
        );
    }
}
fn report_event(kind: &str, thread: &str, p: &Value) {
    let signal = match (kind, p["status"].as_str()) {
        ("run.updated", Some("completed" | "failed" | "cancelled" | "interrupted")) => "finished",
        ("request", Some("pending")) if p["responseCapability"]["type"] == "live" => "question",
        ("request", _) => "refresh",
        _ => return,
    };
    desktop_event(signal, thread, &p["id"]);
}

async fn handle_request(rpc: &T3Client, id: &str, p: &Value) -> Result<()> {
    if p["kind"] != "user_input"
        && p["status"] == "pending"
        && p["responseCapability"]["type"] == "live"
    {
        let rid = p["id"]
            .as_str()
            .ok_or(Failure("missing approval identity"))?;
        rpc.unary("orchestration.dispatchCommand",&json!({"type":"runtime-request.respond","commandId":format!("decline-{rid}"),"threadId":id,"requestId":rid,"decision":arca_harness_t3::ApprovalPolicy::current_decision_wire()})).await?;
    }
    Ok(())
}
pub(super) fn in_progress(run: &Value) -> bool {
    matches!(
        run["status"].as_str(),
        Some("preparing" | "queued" | "starting" | "running" | "waiting")
    )
}

pub(super) async fn stop(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let p = s.detail(&id).await?;
    let rpc = s.rpc().await?;
    if let Some(run) = active_run(&p) {
        rpc.unary(
            "orchestration.dispatchCommand",
            &json!({"type":"run.interrupt","commandId":random_id(),"threadId":id,"runId":run["id"]}),
        )
        .await?;
    }
    Ok(Json(Value::Null))
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum QueueAction {
    Edit { text: String },
    Cancel,
}

pub(super) async fn update_queued(
    State(s): State<App>,
    Path((id, run)): Path<(String, String)>,
    Json(action): Json<QueueAction>,
) -> Result<Json<Value>> {
    let _turn = s.admit_turn()?;
    s.require_visible(&id)?;
    let mut command = json!({"commandId":random_id(), "threadId":id, "runId":run});
    match action {
        QueueAction::Edit { text } => {
            if text.trim().is_empty() || text.len() > 128 * 1024 {
                return Err(Failure("invalid chat message"));
            }
            command["type"] = json!("queued-run.edit");
            command["text"] = json!(text);
        }
        QueueAction::Cancel => command["type"] = json!("queued-run.cancel"),
    }
    // The engine checks queue membership atomically with the mutation.
    s.rpc()
        .await?
        .unary("orchestration.dispatchCommand", &command)
        .await?;
    Ok(Json(Value::Null))
}

#[cfg(test)]
mod dispatch_mode_tests {
    use super::*;

    #[tokio::test]
    async fn queued_follower_ignores_the_active_reply_and_settles_on_its_own_run() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let engine = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            let request: Value =
                serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
            assert_eq!(request["tag"], "orchestration.subscribeThread");
            let updates = [
                (
                    "run.created",
                    json!({"id":"q","status":"queued","userMessageId":"later"}),
                ),
                (
                    "message.updated",
                    json!({"runId":"first","role":"assistant","text":"first answer"}),
                ),
                (
                    "run.updated",
                    json!({"id":"first","status":"completed","userMessageId":"initial"}),
                ),
                (
                    "run.updated",
                    json!({"id":"q","status":"running","userMessageId":"later"}),
                ),
                (
                    "message.updated",
                    json!({"runId":"q","role":"assistant","text":"second answer"}),
                ),
                (
                    "run.updated",
                    json!({"id":"q","status":"completed","userMessageId":"later"}),
                ),
            ];
            let values: Vec<_> = updates.into_iter().enumerate().map(|(i, (kind, payload))| json!({
                "kind":"event","sequence":i+1,"event":{"id":format!("e{i}"),"threadId":"chat",
                "occurredAt":"2026-11-30T12:00:00Z","type":kind,"payload":payload}
            })).collect();
            ws.send(Message::Text(
                json!({"_tag":"Chunk","requestId":request["id"],"values":values})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            // Keep the WebSocket alive while the client consumes the frames.
            let _ = ws.next().await;
        });
        let rpc = T3Client::connect(
            url.parse().unwrap(),
            arca_t3::T3Auth::Bearer("fixture".into()),
        )
        .await
        .unwrap();
        let mut stream = rpc
            .subscribe_thread(ThreadId::new("chat"), None, true)
            .await
            .unwrap();
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            follow(&rpc, &mut stream, "chat", "later", None, false, false),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(reply["markdown"], "second answer");
        drop(stream);
        engine.await.unwrap();
    }

    #[test]
    fn old_clients_start_immediately_and_only_composer_modes_deserialize() {
        let mut request = json!({"text":"hello", "messageId":"unused"});
        assert_eq!(
            serde_json::from_value::<Send>(request.clone())
                .unwrap()
                .dispatch_mode,
            DispatchMode::StartImmediately
        );
        for mode in [
            json!({"type":"steer_active"}),
            json!({"type":"restart_active","targetRunId":"active"}),
            json!("queue_after_active"),
        ] {
            request["dispatchMode"] = mode;
            assert!(serde_json::from_value::<Send>(request.clone()).is_err());
        }
        let mode = json!({"type":"steer_active","targetRunId":"active"});
        request["dispatchMode"] = mode.clone();
        assert_eq!(
            json!(
                serde_json::from_value::<Send>(request)
                    .unwrap()
                    .dispatch_mode
            ),
            mode
        );
    }
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../tests/support/mod.rs"]
mod fake_engine;

#[cfg(test)]
mod question_tests {
    use super::*;
    use arca_t3::T3Auth;

    #[tokio::test]
    async fn waiting_for_user_input() {
        let server = super::fake_engine::start_fake_server().await;
        let rpc = T3Client::connect(
            server.url.parse().unwrap(),
            T3Auth::Bearer("fixture".into()),
        )
        .await
        .unwrap();
        let conn = server.next_connection().await;
        let task = tokio::spawn(async move {
            let request = json!({"kind":"user_input","id":"r1","status":"pending","responseCapability":{"type":"live"}});
            handle_request(&rpc, "thread", &request).await.unwrap();
        });
        let wire = conn.next_request_within(Duration::from_secs(2)).await;
        assert!(
            wire.is_none(),
            "unsolicited response: {:?}",
            wire.map(|r| r["payload"].clone())
        );
        task.await.unwrap();
    }
}
