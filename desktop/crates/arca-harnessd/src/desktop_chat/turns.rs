use super::*;
use arca_t3::{ChatAttachment, DispatchMode, ThreadId, ThreadItem, ThreadStream};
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
    /// Files this desktop uploaded for the message (`POST /v3/chat/attachments`).
    #[serde(default)]
    attachments: Vec<ChatAttachment>,
}

// T3 packages/contracts/src/chatAttachment.ts limits.
const MAX_ATTACHMENTS: usize = 100;
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES: u64 = 80 * 1024 * 1024;
pub(super) const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
const IMAGE_TYPES: [(&str, &str); 4] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
];

fn image_extension(mime: &str) -> Option<&'static str> {
    IMAGE_TYPES
        .iter()
        .find(|(m, _)| *m == mime)
        .map(|(_, e)| *e)
}

/// One attachment's kind, type, name and size, as the engine accepts them.
fn acceptable(a: &ChatAttachment) -> bool {
    let named = !a.name.trim().is_empty() && a.name.chars().count() <= 255;
    let sized = match a.r#type.as_str() {
        "image" => image_extension(&a.mime_type).is_some() && a.size_bytes <= MAX_IMAGE_BYTES,
        "file" => (1..=MAX_FILE_BYTES).contains(&a.size_bytes),
        _ => false,
    };
    named && sized && a.source.is_none() && !a.mime_type.is_empty() && a.mime_type.len() <= 100
}

/// An id the engine issued for a fresh upload. The engine copies only these into the thread at
/// dispatch; a stored id would point at another thread's file.
fn pending_id(id: &str) -> bool {
    let Some((uuid, ext)) = id
        .strip_prefix("pending-")
        .and_then(|rest| rest.split_at_checked(36))
    else {
        return false;
    };
    uuid::Uuid::try_parse(uuid).is_ok()
        && (ext.is_empty()
            || ext.strip_prefix('-').is_some_and(|e| {
                (1..=10).contains(&e.len())
                    && e.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            }))
}

fn check_attachments(list: &[ChatAttachment]) -> Result<()> {
    let images: u64 = list
        .iter()
        .filter(|a| a.r#type == "image")
        .map(|a| a.size_bytes)
        .sum();
    if list.len() > MAX_ATTACHMENTS
        || images > MAX_TOTAL_IMAGE_BYTES
        || !list.iter().all(|a| pending_id(&a.id) && acceptable(a))
    {
        return Err(Failure("invalid attachment"));
    }
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct UploadQuery {
    r#type: String,
    name: String,
    #[serde(rename = "mimeType")]
    mime_type: String,
}

/// Stores one picked, pasted or dropped file in the engine (T3's signed upload) and returns the
/// pending attachment the next message carries. The body is the only file content read.
pub(super) async fn upload(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<UploadQuery>,
    body: axum::body::Bytes,
) -> Result<Json<ChatAttachment>> {
    let _turn = s.admit_turn()?;
    let mut attachment = ChatAttachment {
        r#type: q.r#type,
        id: String::new(),
        name: q.name,
        mime_type: q.mime_type.to_ascii_lowercase(),
        size_bytes: body.len() as u64,
        source: None,
    };
    if !acceptable(&attachment) {
        return Err(Failure("invalid attachment"));
    }
    let signed = s
        .rpc()
        .await?
        .unary(
            "attachments.createUploadUrl",
            &json!({"type":attachment.r#type,"name":attachment.name,"mimeType":attachment.mime_type,"sizeBytes":attachment.size_bytes}),
        )
        .await?;
    let (Some(id), Some(path)) = (
        signed["attachmentId"].as_str().filter(|id| pending_id(id)),
        signed["relativeUrl"]
            .as_str()
            .filter(|p| p.starts_with("/api/attachments/upload/")),
    ) else {
        return Err(Failure("incompatible engine response"));
    };
    attachment.id = id.to_owned();
    let request = s.engine().await?.post(path);
    let stored = request
        .body(body)
        .send()
        .await
        .map_err(|_| Failure("engine upload unavailable"))?;
    if !stored.status().is_success() {
        return Err(Failure("engine refused the upload"));
    }
    Ok(Json(attachment))
}

/// One image sent in this thread, read from the engine's attachment store.
pub(super) async fn attachment(
    State(s): State<App>,
    Path((id, file)): Path<(String, String)>,
) -> Result<Response> {
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    let ext = p["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["attachments"].as_array().into_iter().flatten())
        .find(|a| a["id"] == file.as_str() && a["type"] == "image")
        .and_then(|a| image_extension(a["mimeType"].as_str()?))
        .filter(|_| {
            file.len() <= 128
                && file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .ok_or(Failure("unknown attachment"))?;
    let kind = IMAGE_TYPES.iter().find(|(_, e)| *e == ext).unwrap().0;
    let bytes = std::fs::read(
        s.state
            .join("engine/userdata/attachments")
            .join(format!("{file}.{ext}")),
    )?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, kind),
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox",
            ),
            (axum::http::header::CACHE_CONTROL, "private, max-age=3600"),
        ],
        bytes,
    )
        .into_response())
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
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    let turn = s.admit_turn()?;
    s.require_visible(&id)?;
    let follow_up = input.dispatch_mode != DispatchMode::StartImmediately;
    // A follow-up retried with the id it was first sent under is already queued or steered.
    if follow_up && stored(&s.detail(&id).await?, &input.message_id) {
        return Ok((StatusCode::ACCEPTED, Json(Value::Null)).into_response());
    }
    let desktop_alert = !input.selection.as_ref().is_some_and(|s| s.talk_turn);
    let text = input.text.clone();
    let (rpc, mut stream, mid, model) = dispatch(
        &s,
        &id,
        input,
        if desktop_alert {
            Origin::User
        } else {
            Origin::Background
        },
    )
    .await?;
    let (tx, rx) = mpsc::channel(64);
    let frames = (!follow_up).then_some(tx);
    tokio::spawn(async move {
        let _turn = turn;
        // Flush the response through the Electron proxy before the provider's first token.
        // The composer can now release its original draft and accept a steer immediately.
        if let Some(tx) = &frames {
            emit(tx, "accepted", json!({"messageId":mid})).await;
        }
        let alerts = if desktop_alert {
            Alerts::AfterCoverage
        } else {
            Alerts::Phone
        };
        let initial = follow(&rpc, &mut stream, &id, &mid, frames.as_ref(), alerts);
        let result = if desktop_alert {
            let extraction = asks::extract(&s, &id, &mid, &model);
            let (reply, extracted) = tokio::join!(initial, extraction);
            match (reply, extracted) {
                (Ok(reply), Ok(())) if !reply.is_null() => {
                    covered_reply(&s, &id, &mid, &model, reply, frames.as_ref()).await
                }
                (Err(e), _) | (_, Err(e)) => Err(e),
                (reply, _) => reply.map(|r| (r, String::new())),
            }
        } else {
            initial.await.map(|r| {
                let answer = r["markdown"].as_str().unwrap_or_default().to_owned();
                (r, answer)
            })
        };
        match result {
            Ok((reply, _)) if reply.is_null() => {} // Steers belong to the already-running turn.
            Ok((reply, answer)) => {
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
                if desktop_alert {
                    if let Ok(store) = asks::Store::open(&s.state) {
                        let _ = store.settle(Some(&id), Some(&mid));
                    }
                    refresh(&id, &mid);
                }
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
/// The thread already holds a message under this id (an earlier attempt reached the engine).
fn stored(p: &Value, message_id: &str) -> bool {
    p["messages"]
        .as_array()
        .is_some_and(|m| m.iter().any(|m| m["id"] == message_id))
}

enum Origin<'a> {
    User,
    Background,
    Coverage(&'a str),
}

pub(super) fn refresh(thread: &str, mid: &str) {
    desktop_event("refresh", thread, &json!(mid));
}

async fn covered_reply(
    s: &App,
    id: &str,
    mid: &str,
    model: &Value,
    mut reply: Value,
    tx: Option<&Frames>,
) -> Result<(Value, String)> {
    let original_run = reply["runId"].clone();
    let mut answers = vec![reply["markdown"].as_str().unwrap_or_default().to_owned()];
    let root = asks::Store::open(&s.state)?.root(id, mid)?;
    for attempt in 0..=2 {
        let missing = asks::review(s, id, &root, model, attempt).await?;
        if missing.is_empty() {
            break;
        }
        let store = asks::Store::open(&s.state)?;
        if store.cancelled(id, &root)? {
            store.settle(Some(id), Some(&root))?;
            break;
        }
        let prompt = format!(
            "Continue the original user request. Address these outstanding items in context, observing all later user instructions and existing permissions:\n{}",
            missing
                .iter()
                .map(|t| format!("- {t}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let input = Send {
            text: prompt,
            selection: Some(Selection {
                provider: model["instanceId"].as_str().map(str::to_owned),
                model: model["model"].as_str().map(str::to_owned),
                subscription_only: true,
                ..Default::default()
            }),
            message_id: uuid::Uuid::new_v4().to_string(),
            attachments: vec![],
            dispatch_mode: DispatchMode::QueueAfterActive,
        };
        let (rpc, mut stream, next, _) = dispatch(s, id, input, Origin::Coverage(&root)).await?;
        reply = follow(&rpc, &mut stream, id, &next, tx, Alerts::AfterCoverage).await?;
        answers.push(reply["markdown"].as_str().unwrap_or_default().to_owned());
    }
    let finished = json!({"id":original_run, "status":"completed"});
    arca_relay_link::observe("run.updated", id, &finished);
    report_event("run.updated", id, &finished);
    Ok((reply, answers.join("\n\n")))
}

async fn dispatch(
    s: &App,
    id: &str,
    input: Send,
    origin: Origin<'_>,
) -> Result<(T3Client, ThreadStream, String, Value)> {
    if (input.text.trim().is_empty() && input.attachments.is_empty())
        || input.text.len() > 128 * 1024
        || input.message_id.len() != 36
        || !input
            .message_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        return Err(Failure("invalid chat message"));
    }
    check_attachments(&input.attachments)?;
    let _admission = checkpoints::admit(s, id)?;
    let p = s.detail(id).await?;
    checkpoints::require_settled(&p)?;
    let rpc = s.rpc().await?;
    let saved = &p["thread"]["modelSelection"];
    let mut requested = input.selection.unwrap_or_default();
    let interaction = super::threads::interaction_mode(&requested)?;
    let source_plan = super::threads::plan_ref(id, &requested)?;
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
    if immediate {
        super::threads::set_interaction(&rpc, id, &p["thread"]["interactionMode"], interaction)
            .await?;
    }
    // A replay after a lost HTTP response must never start a second coverage loop.
    // The normal error-recovery path reads the persisted message by its original id.
    if stored(&p, &input.message_id) {
        return Err(Failure("message already stored; refresh the thread"));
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
    let mut command = json!({"type":"message.dispatch","commandId":format!("send-{mid}"),"messageId":mid,"threadId":id,"text":input.text,"modelSelection":selection,"attachments":input.attachments,"dispatchMode":input.dispatch_mode,"createdBy":"user","creationSource":"web"});
    if let Some(plan) = source_plan.filter(|_| immediate) {
        command["sourcePlanRef"] = plan;
    }
    let store = asks::Store::open(&s.state)?;
    let root = match (&origin, &input.dispatch_mode) {
        (Origin::Coverage(root), _) => {
            if store.cancelled(id, root)? || p["thread"]["archivedAt"].is_string() {
                return Err(Failure("ask continuation stopped"));
            }
            command["createdBy"] = json!("system");
            command["creationSource"] = json!("server");
            (*root).to_owned()
        }
        (Origin::User, DispatchMode::SteerActive { target_run_id }) => {
            let parent = p["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| r["id"] == target_run_id.as_str())
                .and_then(|r| r["userMessageId"].as_str())
                .ok_or(Failure("steer target ended"))?;
            store.root(id, parent)?
        }
        _ => mid.clone(),
    };
    let registered = if matches!(origin, Origin::Background) {
        false
    } else {
        store.register(
            id,
            &mid,
            &root,
            if input.text.trim().is_empty() {
                "Review the attached files"
            } else {
                &input.text
            },
            matches!(origin, Origin::Coverage(_)),
        )?
    };
    if let Err(e) = rpc.unary("orchestration.dispatchCommand", &command).await {
        if registered && matches!(e, T3Error::Rejected { .. }) {
            store.remove(id, &mid)?;
        }
        return Err(e.into());
    }
    eprintln!(
        "Arca chat dispatched via {}",
        selection["instanceId"].as_str().unwrap_or("unknown")
    );
    Ok((rpc, stream, mid, selection))
}

/// A stateless subscription turn for private text. The dedicated RPC cannot
/// downgrade to message.dispatch when a stale or external engine lacks it.
pub(super) const TOOLLESS_RPC: &str = "orchestration.toollessTurn";

pub(super) fn require_toolless(binary: &std::path::Path) -> Result<()> {
    let version = std::fs::read_to_string(binary.with_file_name("ARCA_TOOLLESS"));
    if version.is_ok_and(|v| v.trim() == "2") {
        Ok(())
    } else {
        Err(Failure(
            "this engine cannot run memory jobs with all tools disabled",
        ))
    }
}

pub(super) fn toolless_request(model: &Value, text: &str) -> Value {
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
            attachments: Vec::new(),
        },
        Origin::Background,
    )
    .await
    .map(|(rpc, stream, mid, _)| (rpc, stream, mid))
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
    follow(
        &rpc,
        &mut stream,
        id,
        &mid,
        None,
        if visible { Alerts::All } else { Alerts::Silent },
    )
    .await
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Alerts {
    All,
    Silent,
    Phone,
    AfterCoverage,
}

pub(super) async fn follow(
    rpc: &T3Client,
    stream: &mut ThreadStream,
    id: &str,
    mid: &str,
    tx: Option<&Frames>,
    alerts: Alerts,
) -> Result<Value> {
    let notify_phone = alerts != Alerts::Silent;
    let desktop_alert = matches!(alerts, Alerts::All | Alerts::AfterCoverage);
    let notify_run = |kind: &str, run: &Value| {
        if alerts == Alerts::AfterCoverage && run["status"] == "completed" {
            return;
        }
        if notify_phone {
            arca_relay_link::observe(kind, id, run);
        }
        if desktop_alert {
            report_event("run.updated", id, run);
        }
    };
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
            notify_run("run.updated", active);
            if notify_phone {
                if super::questions::pending(projection).any(|q| q["runId"] == run) {
                    arca_relay_link::questions_changed(id);
                }
            }
            if desktop_alert {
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
                notify_run(&event.event_type, &p);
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
                    arca_relay_link::questions_changed(id);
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
                    arca_relay_link::questions_changed(id);
                    if desktop_alert || tx.is_some() {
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

pub(super) async fn stop(State(s): State<App>, Path(id): Path<String>) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    let p = s.detail(&id).await?;
    let stopping = active_run(&p).or_else(|| {
        p["runs"]
            .as_array()?
            .iter()
            .rev()
            .find(|r| r["status"] == "completed")
    });
    if let Some(mid) = stopping.and_then(|r| r["userMessageId"].as_str()) {
        let store = asks::Store::open(&s.state)?;
        store.cancel_pending(&id, &store.root(&id, mid)?)?;
    }
    let rpc = s.rpc().await?;
    if let Some(run) = active_run(&p) {
        rpc.unary(
            "orchestration.dispatchCommand",
            &json!({"type":"run.interrupt","commandId":random_id(),"threadId":id,"runId":run["id"]}),
        )
        .await?;
    }
    Ok(Json(Value::Null).into_response())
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
) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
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
    let edited = command["text"].as_str().map(str::to_owned);
    let projection = s.detail(&id).await?;
    let mid = projection["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["id"] == run)
        .and_then(|r| r["userMessageId"].as_str());
    // The engine checks queue membership atomically with the mutation.
    s.rpc()
        .await?
        .unary("orchestration.dispatchCommand", &command)
        .await?;
    if let Some(mid) = mid {
        let store = asks::Store::open(&s.state)?;
        if let Some(text) = edited {
            store.edit(&id, mid, &text)?;
        } else {
            store.remove(&id, mid)?;
        }
    }
    Ok(Json(Value::Null).into_response())
}

#[cfg(test)]
mod dispatch_mode_tests {
    use super::*;

    #[test]
    fn a_retried_follow_up_is_recognised_by_its_first_id() {
        let p = json!({"messages":[{"id":"11111111-1111-1111-1111-111111111111","role":"user"}]});
        assert!(stored(&p, "11111111-1111-1111-1111-111111111111"));
        assert!(!stored(&p, "22222222-2222-2222-2222-222222222222"));
        assert!(!stored(&json!({}), "11111111-1111-1111-1111-111111111111"));
    }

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
            follow(&rpc, &mut stream, "chat", "later", None, Alerts::Silent),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(reply["markdown"], "second answer");
        drop(stream);
        engine.await.unwrap();
    }

    fn image(id: &str, size: u64) -> ChatAttachment {
        ChatAttachment {
            r#type: "image".into(),
            id: id.into(),
            name: "Screenshot.png".into(),
            mime_type: "image/png".into(),
            size_bytes: size,
            source: None,
        }
    }

    #[test]
    fn only_fresh_uploads_within_t3_limits_are_sent() {
        let id = "pending-0b3e8f0c-6a4f-4f5e-9d61-2f8b1d2c3a4b";
        assert!(check_attachments(&[image(id, 10 * 1024 * 1024)]).is_ok());
        assert!(check_attachments(&[]).is_ok());
        let pdf = ChatAttachment {
            r#type: "file".into(),
            id: format!("{id}-pdf"),
            mime_type: "application/pdf".into(),
            name: "plan.pdf".into(),
            ..image(id, 50 * 1024 * 1024)
        };
        assert!(check_attachments(std::slice::from_ref(&pdf)).is_ok());
        let refused = [
            // A stored id belongs to some thread; only the engine's fresh uploads are claimable.
            image(&"a".repeat(64), 1),
            image("pending-not-a-uuid", 1),
            image(&format!("{id}-PNG"), 1),
            image(&format!("{id}/../x"), 1),
            image(id, 10 * 1024 * 1024 + 1),
            ChatAttachment {
                mime_type: "image/heic".into(),
                ..image(id, 1)
            },
            ChatAttachment {
                name: " ".into(),
                ..image(id, 1)
            },
            ChatAttachment {
                r#type: "video".into(),
                ..image(id, 1)
            },
            ChatAttachment {
                size_bytes: 0,
                ..pdf.clone()
            },
            ChatAttachment {
                size_bytes: 50 * 1024 * 1024 + 1,
                ..pdf.clone()
            },
            ChatAttachment {
                source: Some(json!({"kind":"snap-shot"})),
                ..image(id, 1)
            },
        ];
        for a in refused {
            assert!(
                check_attachments(std::slice::from_ref(&a)).is_err(),
                "{a:?}"
            );
        }
        assert!(check_attachments(&vec![image(id, 1); 101]).is_err());
        assert!(check_attachments(&vec![image(id, 9 * 1024 * 1024); 9]).is_err());
        assert!(check_attachments(&vec![image(id, 1); 100]).is_ok());
    }

    #[test]
    fn a_send_carries_attachments_and_older_bodies_carry_none() {
        let old: Send =
            serde_json::from_value(json!({"text":"hello", "messageId":"unused"})).unwrap();
        assert!(old.attachments.is_empty());
        let id = "pending-0b3e8f0c-6a4f-4f5e-9d61-2f8b1d2c3a4b";
        let new: Send = serde_json::from_value(json!({"text":"", "messageId":"unused",
            "dispatchMode":{"type":"queue_after_active"},
            "attachments":[{"type":"image","id":id,"name":"a.png","mimeType":"image/png","sizeBytes":3}]}))
        .unwrap();
        assert_eq!(
            new.attachments,
            vec![ChatAttachment {
                name: "a.png".into(),
                ..image(id, 3)
            }]
        );
        assert_eq!(json!(new.attachments)[0]["mimeType"], "image/png");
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
pub(super) mod fake_engine;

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
