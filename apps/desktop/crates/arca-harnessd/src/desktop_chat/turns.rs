use super::*;
use arca_t3::{ChatAttachment, DispatchMode, ThreadId, ThreadItem, ThreadStream};
use axum::response::sse::{Event, KeepAlive, Sse};
use std::convert::Infallible;
use std::process::Stdio;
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
    /// Arca itself sends this message (an unfinished-ask follow-up), never a client.
    #[serde(skip)]
    from_arca: bool,
    /// A phone that shows approval cards: its runs keep approvals pending for the person.
    #[serde(default, rename = "phoneApproves")]
    phone_approves: bool,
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
    // Only long pasted text carries a source, and only on a file (T3 `PastedTextAttachmentSource`).
    let source = a.source.is_none()
        || (a.r#type == "file" && a.source.as_ref() == Some(&json!({"_tag":"pasted-text"})));
    named && sized && source && !a.mime_type.is_empty() && a.mime_type.len() <= 100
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
    /// Set for long pasted text kept as a file.
    #[serde(default)]
    pasted: Option<String>,
}

/// Stores one picked, pasted or dropped file in the engine (T3's signed upload) and returns the
/// pending attachment the next message carries. The body is the only file content read.
pub(super) async fn upload(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<UploadQuery>,
    body: axum::body::Bytes,
) -> Result<Json<ChatAttachment>> {
    let _turn = s.admit_turn()?;
    let pasted = q.pasted.as_deref() == Some("1") && q.r#type == "file";
    let mut attachment = ChatAttachment {
        r#type: q.r#type,
        id: String::new(),
        name: q.name,
        mime_type: q.mime_type.to_ascii_lowercase(),
        size_bytes: body.len() as u64,
        source: pasted.then(|| json!({"_tag":"pasted-text"})),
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
/// Who hears about one turn of a chat.
pub(super) struct Frames {
    /// The client's stream. A follow-up has none: the turn that was running keeps its own.
    tx: Option<mpsc::Sender<std::result::Result<Event, Infallible>>>,
    /// The main chat has no choice cards, so its replies stream with choices as text.
    main: bool,
}
async fn emit(frames: &Frames, kind: &str, mut data: Value) {
    let Some(tx) = &frames.tx else { return };
    if frames.main
        && let Some(text) = data["markdown"].as_str()
    {
        data["markdown"] = json!(agent_loop::choices_as_text(text));
    }
    let _ = tx
        .send(Ok(Event::default().event(kind).data(data.to_string())))
        .await;
}

pub(super) struct SendSlot {
    send: std::sync::Weak<PendingSend>,
    phase: SendPhase,
}

enum SendPhase {
    Waiting,
    Dispatching,
    StopAfterDispatch,
}

/// Each HTTP attempt owns a slot until claim or the end of its own dispatch. Weak entries also cover
/// a client leaving the FIFO or failing validation before it gets that far.
pub(super) struct PendingSend {
    id: String,
    phone: bool,
    cancelled: tokio::sync::Notify,
}

impl PendingSend {
    pub(super) fn register(s: &App, id: &str, phone: bool) -> Arc<Self> {
        let slot = Arc::new(Self {
            id: id.to_owned(),
            phone,
            cancelled: Default::default(),
        });
        let mut waiting = s.briefing.conversation.waiting.lock().unwrap();
        waiting.retain(|p| p.send.strong_count() != 0);
        waiting.push(SendSlot {
            send: Arc::downgrade(&slot),
            phase: SendPhase::Waiting,
        });
        slot
    }

    fn stop_latest(s: &App, phone: bool) -> Option<(String, bool)> {
        let mut waiting = s.briefing.conversation.waiting.lock().unwrap();
        let last = waiting
            .iter()
            .rev()
            .filter_map(|entry| entry.send.upgrade())
            .find(|p| p.phone == phone)?;
        // Retries of the same message must not send it behind the person's back.
        let mut deferred = false;
        waiting.retain_mut(|entry| {
            let Some(p) = entry.send.upgrade() else {
                return false;
            };
            if p.phone == phone && p.id == last.id {
                if !matches!(entry.phase, SendPhase::Waiting) {
                    entry.phase = SendPhase::StopAfterDispatch;
                    deferred = true;
                    return true;
                }
                p.cancelled.notify_one();
                return false;
            }
            true
        });
        Some((last.id.clone(), deferred))
    }

    // Stop and dispatch compete under the same lock. Even a Stop during the
    // final synchronous checks wins if it removed the slot before this point.
    pub(super) fn claim(&self, s: &App, starts_new_run: bool) -> Result<()> {
        let mut waiting = s.briefing.conversation.waiting.lock().unwrap();
        let index = waiting
            .iter()
            .position(|p| std::ptr::eq(p.send.as_ptr(), self))
            .ok_or(Failure("send cancelled"))?;
        if starts_new_run {
            waiting[index].phase = SendPhase::Dispatching;
        } else {
            // Stop still belongs to the active reply while a follow-up is in flight.
            waiting.remove(index);
        }
        Ok(())
    }

    fn finish(&self, s: &App) -> bool {
        let mut waiting = s.briefing.conversation.waiting.lock().unwrap();
        waiting
            .iter()
            .position(|p| std::ptr::eq(p.send.as_ptr(), self))
            .is_some_and(|index| {
                matches!(waiting.remove(index).phase, SendPhase::StopAfterDispatch)
            })
    }
}

pub(super) async fn send(
    State(s): State<App>,
    Path(id): Path<String>,
    phone: Option<axum::Extension<super::idle::FromPhone>>,
    Json(input): Json<Send>,
) -> Result<Response> {
    // Older phones show questions but not approval cards, so a run they start declines approvals
    // instead of waiting on a Mac nobody may be at. Phones with cards answer them themselves.
    let from_phone = phone.is_some();
    let resume = input.message_id.starts_with("acace001-");
    if from_phone && resume {
        return Err(Failure("only on this Mac"));
    }
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    let turn = s.admit_turn()?;
    s.require_visible(&id)?;
    // From here on the person has the word in the main chat: what Arca was about to say waits.
    let main = agent_loop::is_main(&s.state, &id);
    let person = main.then(|| agent_loop::person_turn(&s.briefing));
    if main {
        let slot = PendingSend::register(&s, &input.message_id, from_phone);
        // Queue in receipt order before handing off to the scheduler. A dropped HTTP
        // response must not cancel either the wait or the subsequent classification.
        let mut lock = Box::pin(s.briefing.conversation.sending.clone().lock_owned());
        let queued = futures_util::poll!(&mut lock);
        return tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = slot.cancelled.notified() => Err(Failure("send cancelled")),
                result = async {
                    let order = match queued {
                        std::task::Poll::Ready(guard) => guard,
                        std::task::Poll::Pending => lock.await,
                    };
                    send_admitted(s, id, input, from_phone, turn, person, Some((order, &slot))).await
                } => result,
            }
        })
        .await
        .map_err(|_| Failure("chat send interrupted"))?;
    }
    send_admitted(s, id, input, from_phone, turn, person, None).await
}

async fn send_admitted(
    s: App,
    id: String,
    input: Send,
    from_phone: bool,
    turn: idle::Turn,
    person: Option<agent_loop::PersonTurn>,
    order: Option<(tokio::sync::OwnedMutexGuard<()>, &PendingSend)>,
) -> Result<Response> {
    let main = person.is_some();
    let resume = input.message_id.starts_with("acace001-");
    let decline_approvals = from_phone && !input.phone_approves;
    chat_sync::prepare_continuation(&s, &id, input.selection.as_ref()).await?;
    let follow_up = input.dispatch_mode != DispatchMode::StartImmediately;
    // After a lost acknowledgement the same id may arrive from a recovered composer
    // or the phone. Check under the FIFO before classifying or dispatching it again.
    if (main || follow_up || from_phone || resume)
        && stored(&s.detail(&id).await?, &input.message_id)
    {
        return Ok((StatusCode::ACCEPTED, Json(Value::Null)).into_response());
    }
    #[cfg(target_os = "macos")]
    let question = if main
        && !resume
        && !input.from_arca
        && input.attachments.is_empty()
        && input.dispatch_mode == DispatchMode::StartImmediately
    {
        agent_loop::agenda::requested(&s, &id, input.selection.as_ref(), &input.text).await
    } else {
        None
    };
    #[cfg(not(target_os = "macos"))]
    let question = None;
    let protected = matches!(question, Some(Ok(_))) || resume;
    let desktop_alert = !input.selection.as_ref().is_some_and(|s| s.talk_turn);
    let text = input.text.clone();
    let message_id = input.message_id.clone();
    let sent = dispatch(
        &s,
        &id,
        input,
        question,
        order.as_ref().map(|(_, slot)| *slot),
    )
    .await;
    drop(order);
    let (rpc, mut stream, mid) = match (sent, person.is_some()) {
        (Ok(sent), _) => sent,
        (Err(e), false) => return Err(e.failure()),
        (Err(e), true) => {
            // The engine may have the message all the same; its reply can still hand off work.
            let person = person.expect("the main chat's turn");
            tokio::spawn(agent_loop::settle_turn(s, id, message_id, person));
            return Err(e.failure());
        }
    };
    // Every ask in the message is tracked outside the model (asks.rs). Runs started from the phone
    // have nobody at the Mac to see a follow-up, so their messages are never checked.
    let (tx, rx) = mpsc::channel(64);
    let frames = Frames {
        tx: (!follow_up).then_some(tx),
        main,
    };
    // Put a frame on the wire now. The renderer can dispatch follow-ups as
    // soon as the first message is stored, even before any provider output.
    emit(&frames, "accepted", json!(null)).await;
    tokio::spawn(async move {
        let _turn = turn;
        let followed = follow(
            &rpc,
            &mut stream,
            &id,
            &mid,
            Some(&frames),
            true,
            desktop_alert,
            decline_approvals,
        )
        .await;
        match person {
            // A steer belongs to the turn that was running; its reply counts for this message too.
            Some(person) if followed.as_ref().is_ok_and(Value::is_null) => {
                tokio::spawn(agent_loop::settle_turn(
                    s.clone(),
                    id.clone(),
                    mid.clone(),
                    person,
                ));
            }
            // Before the client reads the chat again, so a task's card is there with the reply.
            Some(_person) => agent_loop::turn_ended(&s, &id, &mid).await,
            None => {}
        }
        match followed {
            Ok(reply) if reply.is_null() => {} // Steers belong to the already-running turn.
            Ok(mut reply) => {
                if protected {
                    reply["calendarReply"] = json!(true)
                }
                let answer = reply["markdown"].as_str().unwrap_or("").to_owned();
                emit(&frames, "done", reply.clone()).await;
                if protected {
                    return;
                }
                // A queued message can be edited before it starts.
                let text = if follow_up {
                    s.detail(&id).await.ok().and_then(|p| {
                        p["messages"].as_array()?.iter().find(|m| m["id"] == mid)?["text"]
                            .as_str()
                            .map(|text| shown("user", text))
                    })
                } else {
                    Some(text)
                };
                let capture_text = text.clone();
                let capture_message_id = mid.clone();
                // `arca-note` blocks at the end of the reply go to the threads they name.
                super::captain::from_reply(&s, &id, &answer).await;
                if let Some(text) = text {
                    super::brain::after_turn(s.clone(), id.clone(), mid.clone(), text, answer);
                }
                // Promise extraction uses the engine's subscription-only, toolless path. Start it
                // only after the foreground run has reached a terminal state. The engine shares
                // keep-awake and provider fibers between these calls, so starting extraction
                // while the coding run is still streaming can interrupt that run and leave its
                // projection stuck in `running`.
                if !from_phone {
                    let captured = super::asks::capture(
                        &s,
                        &id,
                        &capture_message_id,
                        &capture_text.unwrap_or_default(),
                    );
                    tokio::spawn(super::asks::after_run(s, id, captured, reply));
                }
            }
            Err(e) => emit(&frames, "failure", json!(e.0)).await,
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

async fn dispatch(
    s: &App,
    id: &str,
    input: Send,
    _question: Option<Result<(i64, i64, String)>>,
    pending: Option<&PendingSend>,
) -> std::result::Result<(T3Client, ThreadStream, String), NoteAttempt> {
    if (input.text.trim().is_empty() && input.attachments.is_empty())
        || input.text.len() > 128 * 1024
        || input.message_id.len() != 36
        || !input
            .message_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        return Err(Failure("invalid chat message").into());
    }
    check_attachments(&input.attachments)?;
    let _admission = checkpoints::admit(s, id)?;
    let snapshot = s.thread_snapshot(id).await.map_err(NoteAttempt::engine)?;
    let p = &snapshot["projection"];
    projects::require_worktree(&s.state, id, &p["thread"])?;
    checkpoints::require_settled(p)?;

    let rpc = s.rpc().await.map_err(NoteAttempt::engine)?;
    let saved = &p["thread"]["modelSelection"];
    let mut requested = input.selection.unwrap_or_default();
    let fresh_context = requested.fresh_context;
    // In the main chat a message that names no model (from the phone) runs on the one the person
    // picked there, and a message that names one is such a pick.
    let main = agent_loop::is_main(&s.state, id);
    let picked = agent_loop::Picked::of(&requested).filter(|_| main);
    if let Some(theirs) = agent_loop::pick_for(&s.state, id, Some(&requested)) {
        theirs.choose(&mut requested);
    }
    requested.allow_metered = requested.permits_metered();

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
    let (mut selection, mode) = choose(&rpc, &requested)
        .await
        .map_err(NoteAttempt::engine)?;
    if let Some(picked) = picked {
        agent_loop::pick(&s.state, picked);
    }
    if selection["model"] == saved["model"] && selection["instanceId"] == saved["instanceId"] {
        picker::inherit_options(&mut selection, saved);
    }
    let immediate = input.dispatch_mode == DispatchMode::StartImmediately;
    if immediate && &selection != saved {
        rpc.unary("orchestration.dispatchCommand", &json!({
            "type":"thread.model-selection.set","threadId":id,"commandId":random_id(),"modelSelection":selection
        })).await.map_err(NoteAttempt::engine)?;
    }
    if immediate && p["thread"]["runtimeMode"] != mode {
        rpc.unary("orchestration.dispatchCommand", &json!({"type":"thread.runtime-mode.set","commandId":random_id(),"threadId":id,"runtimeMode":mode})).await.map_err(NoteAttempt::engine)?;
    }
    if immediate {
        super::threads::set_interaction(&rpc, id, &p["thread"]["interactionMode"], interaction)
            .await
            .map_err(NoteAttempt::engine)?;
    }
    // We already read this snapshot to resolve the saved model and access mode.
    // Resume after it; T3 replays intervening events or sends a fresh snapshot.
    let cursor = snapshot["snapshotSequence"].as_u64();
    let mut stream = rpc
        .subscribe_thread(ThreadId::new(id), cursor, true)
        .await
        .map_err(NoteAttempt::engine)?;

    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(item) = stream.next().await {
            if matches!(item?, ThreadItem::Synchronized) {
                return Ok(());
            }
        }
        Err(Failure("thread subscription ended"))
    })
    .await
    .map_err(|_| NoteAttempt::Model(Failure("thread subscription timed out")))?
    .map_err(NoteAttempt::engine)?;
    let mid = input.message_id;
    let (dispatch_mode, auto) = match input.dispatch_mode {
        DispatchMode::SteerActive { ref target_run_id } => (
            DispatchMode::QueueAfterActive,
            active_run(&s.detail(id).await.map_err(NoteAttempt::engine)?)
                .is_some_and(|run| run["id"] == target_run_id.as_str()),
        ),
        mode => (mode, false),
    };
    // Notes from other threads (and, in the main chat, everything it knows) ride in front of the text.
    let (text, carried) = super::captain::with_context(s, id, &input.text, p).await;
    #[cfg(target_os = "macos")]
    let (text, receipt) = {
        let mut text = text;
        let window = if mid.starts_with("acace001-") {
            if !main
                || !immediate
                || input.from_arca
                || !input.attachments.is_empty()
                || !meetings::calendars::completed(s, &mid)
            {
                return Err(Failure("connection question changed").into());
            }
            Some(
                agent_loop::agenda::original(&s.owner, id, &captain::load(&s.state), p, &mid)
                    .ok_or(Failure("connection question changed"))?,
            )
        } else {
            match _question {
                Some(Ok(w)) => Some(w),
                Some(Err(_)) => {
                    agent_loop::agenda::unchecked(&mut text);
                    None
                }
                None => None,
            }
        };
        let receipt = window.is_some();
        if let Some(w) = window {
            if !main {
                return Err(Failure("connection question changed").into());
            }
            let choices = meetings::calendars::choices(s);
            agent_loop::agenda::attach(s, w.clone(), &mut text).await?;
            if mid.starts_with("acace001-") {
                let latest = s.detail(id).await.map_err(NoteAttempt::engine)?;
                if !meetings::calendars::completed(s, &mid)
                    || agent_loop::agenda::original(
                        &s.owner,
                        id,
                        &captain::load(&s.state),
                        &latest,
                        &mid,
                    ) != Some(w)
                {
                    return Err(Failure("connection question changed").into());
                }
            }
            if choices != meetings::calendars::choices(s) {
                return Err(Failure("disconnected while working").into());
            }
        }
        (text, receipt)
    };
    let mut command = json!({"type":"message.dispatch","commandId":format!("send-{mid}"),"messageId":mid,"threadId":id,"text":text,"modelSelection":selection,"attachments":input.attachments,"dispatchMode":dispatch_mode,"createdBy":"user","creationSource":"web"});
    if input.from_arca {
        command["createdBy"] = json!("system");
        command["creationSource"] = json!("server");
    }
    if auto {
        command["deliveryIntent"] = json!("auto");
    }
    if let Some(plan) = source_plan.filter(|_| immediate) {
        command["sourcePlanRef"] = plan;
    }
    // T3 never steers a fresh-context message, so it only goes with a message that starts its own run.
    if fresh_context && immediate {
        command["freshContext"] = json!(true);
    }
    if let Some(seed) = title_seed(p, &input.text) {
        command["titleSeed"] = json!(seed);
    }
    #[cfg(target_os = "macos")]
    if let Ok(result) = meetings::calendars::INVITATION.try_with(|event| {
        event
            .as_ref()
            .map_or(Ok(()), |e| meetings::calendars::validate(s, e))
    }) {
        result?
    }
    if requested.meeting_notes {
        NoteAttempt::check_running(s)?;
    }
    if let Some(slot) = pending {
        agent_loop::open_turn(s, id, &mid);
        // Older clients can also send StartImmediately while another reply is active.
        slot.claim(s, immediate && active_run(p).is_none())?;
    }
    let dispatched = rpc.unary("orchestration.dispatchCommand", &command).await;
    // Once claimed the RPC cannot be cancelled. Only interrupt this message's own run.
    if pending.is_some_and(|slot| slot.finish(s)) && interrupt(s, id, Some(&mid)).await.is_err() {
        eprintln!("Arca chat could not interrupt the dispatched message");
    }
    dispatched.map_err(NoteAttempt::engine)?;
    #[cfg(target_os = "macos")]
    if receipt {
        captain::edit(&s.state, |book| {
            book.calendar_questions
                .push(agent_loop::agenda::receipt(id, &mid, &text));
            if book.calendar_questions.len() > 256 {
                book.calendar_questions.remove(0);
            }
        });
    }
    super::captain::mark_delivered(s, &carried, &mid);
    eprintln!(
        "Arca chat dispatched via {}",
        selection["instanceId"].as_str().unwrap_or("unknown")
    );
    Ok((rpc, stream, mid))
}

/// The seed that lets T3 name a thread after its first message (T3 `titleSeed`). Sent only while
/// the thread is empty and still carries the title Arca derived from this very message; a title
/// someone chose is never offered for replacement.
fn title_seed(p: &Value, text: &str) -> Option<String> {
    if p["messages"].as_array().is_some_and(|m| !m.is_empty()) {
        return None;
    }
    let derived: String = text.trim().chars().take(80).collect();
    let derived = derived.trim();
    (!derived.is_empty() && p["thread"]["title"].as_str().map(str::trim) == Some(derived))
        .then(|| derived.to_owned())
}

/// A stateless subscription turn for private text. The dedicated RPC cannot
/// downgrade to message.dispatch when a stale or external engine lacks it.
const TOOLLESS_RPC: &str = "orchestration.toollessTurn";

pub(super) fn require_toolless(binary: &std::path::Path) -> Result<()> {
    let version = std::fs::read_to_string(binary.with_file_name("ARCA_TOOLLESS"));
    if version.is_ok_and(|v| matches!(v.trim(), "2" | "3")) {
        Ok(())
    } else {
        Err(Failure(
            "this engine cannot run memory jobs with all tools disabled",
        ))
    }
}

/// A ready subscription provider that can run toolless and is not `avoid`.
fn other_toolless(providers: &Value, avoid: &str) -> Option<String> {
    providers
        .as_array()?
        .iter()
        .find(|p| {
            picker::can_run(p)
                && picker::subscription(p)
                && matches!(p["driver"].as_str(), Some("codex" | "claudeAgent"))
                && p["instanceId"] != avoid
        })
        .and_then(|p| p["instanceId"].as_str().map(str::to_owned))
}

fn toolless_request(model: &Value, text: &str) -> Value {
    json!({"instanceId":model["instanceId"], "model":model["model"], "text":text,
           "toolless":true, "subscriptionOnly":true})
}

pub(super) async fn toolless(s: &App, text: &str) -> Result<String> {
    toolless_avoiding(s, text, None).await
}

/// A toolless turn on another subscription than `avoid` when one is ready (the ask judge checks
/// the agent's work with a different model), else on the default one.
pub(super) async fn toolless_avoiding(s: &App, text: &str, avoid: Option<&str>) -> Result<String> {
    let _turn = s.admit_turn()?;
    require_toolless(&s.binary)?;
    let rpc = s.rpc().await?;
    let mut selection = Selection {
        subscription_only: true,
        toolless: true,
        ..Default::default()
    };
    if let Some(avoid) = avoid {
        let catalog = catalog(&rpc).await?;
        selection.provider = other_toolless(&catalog["providers"], avoid);
    }
    run_toolless(&rpc, text, &selection).await
}

/// A toolless turn on exactly this provider and model, or none at all.
pub(super) async fn toolless_on(
    s: &App,
    text: &str,
    provider: &str,
    model: &str,
) -> Result<String> {
    let _turn = s.admit_turn()?;
    require_toolless(&s.binary)?;
    let selection = Selection {
        subscription_only: true,
        toolless: true,
        provider: Some(provider.to_owned()),
        model: Some(model.to_owned()),
        ..Default::default()
    };
    run_toolless(&s.rpc().await?, text, &selection).await
}

/// A manual meeting summary without usage-billing permission uses only the engine's
/// verified subscription RPC, even when an exact model was set in Settings.
#[cfg(target_os = "macos")]
pub(super) async fn toolless_meeting_subscription(
    s: &App,
    text: &str,
    selection: Option<(&str, &str)>,
) -> Result<String> {
    checked_subscription(s, text, selection, || async { Ok(()) }).await
}

#[cfg(target_os = "macos")]
pub(super) async fn checked_subscription<F: Future<Output = Result<()>> + std::marker::Send>(
    s: &App,
    text: &str,
    selection: Option<(&str, &str)>,
    final_check: impl FnOnce() -> F + std::marker::Send,
) -> Result<String> {
    let _turn = s.admit_turn()?;
    require_toolless(&s.binary)?;
    let rpc = s.rpc().await?;
    let (model, _) = choose(
        &rpc,
        &Selection {
            subscription_only: true,
            toolless: true,
            meeting_notes: true,
            provider: selection.map(|(provider, _)| provider.to_owned()),
            model: selection.map(|(_, model)| model.to_owned()),
            ..Default::default()
        },
    )
    .await?;
    final_check().await?;
    run_toolless_rpc(&rpc, text, &model).await
}

/// Only failures at the model boundary can try another meeting route.
pub(super) enum NoteAttempt {
    Local(Failure),
    Model(Failure),
}

impl From<Failure> for NoteAttempt {
    fn from(error: Failure) -> Self {
        Self::Local(error)
    }
}

impl NoteAttempt {
    pub(super) fn engine(error: impl Into<Failure>) -> Self {
        Self::Model(error.into())
    }

    pub(super) fn check_running(s: &Service) -> Result<()> {
        if s.engine_child.is_closing() {
            return Err(Failure("desktop chat is shutting down"));
        }
        Ok(())
    }

    pub(super) fn failure(self) -> Failure {
        match self {
            Self::Local(error) | Self::Model(error) => error,
        }
    }
}

/// First-note regeneration is still stateless and cannot send text via an agent thread.
#[cfg(target_os = "macos")]
pub(super) async fn toolless_ranked_note(
    s: &App,
    text: &str,
    mut selection: Selection,
) -> std::result::Result<String, NoteAttempt> {
    let _turn = s.admit_turn()?;
    NoteAttempt::check_running(s)?;
    require_toolless(&s.binary)?;
    if selection.reasoning.is_some()
        && !std::fs::read_to_string(s.binary.with_file_name("ARCA_TOOLLESS"))
            .is_ok_and(|v| v.trim() == "3")
    {
        return Err(Failure("this engine cannot apply the meeting model's reasoning level").into());
    }
    selection.toolless = true;
    let rpc = s.rpc().await.map_err(NoteAttempt::engine)?;
    let (model, _) = choose(&rpc, &selection)
        .await
        .map_err(NoteAttempt::engine)?;
    let mut request = toolless_request(&model, text);
    if let Some(effort) = selection.reasoning {
        request["effort"] = json!(effort);
    }
    NoteAttempt::check_running(s)?;
    read_toolless_reply(&rpc, &request)
        .await
        .map_err(NoteAttempt::Model)
}

async fn run_toolless(rpc: &T3Client, text: &str, selection: &Selection) -> Result<String> {
    let (model, _) = choose(rpc, selection).await?;
    if gateway_provider(rpc, &model).await? {
        return gateway_toolless(&model, text).await;
    }
    run_toolless_rpc(rpc, text, &model).await
}

#[cfg(target_os = "macos")]
pub(super) async fn classify_calendar(s: &App, provider: &str, text: &str) -> Result<String> {
    require_toolless(&s.binary)?;
    let rpc = s.rpc().await?;
    let providers = catalog(&rpc).await?;
    let model = agent_loop::agenda::classifier(&providers, provider)
        .ok_or(Failure("no subscription classifier"))?;
    run_toolless_rpc(&rpc, text, &json!({"instanceId":provider,"model":model})).await
}

async fn run_toolless_rpc(rpc: &T3Client, text: &str, model: &Value) -> Result<String> {
    read_toolless_reply(rpc, &toolless_request(model, text)).await
}

async fn read_toolless_reply(rpc: &T3Client, request: &Value) -> Result<String> {
    let reply = rpc.unary(TOOLLESS_RPC, request).await?;
    reply["text"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or(Failure("empty subscription reply"))
}

// The provider catalog proves the owner's selected instance uses the configured gateway
// origin. The request itself goes to the gateway's credential pool, not the chat runner's
// CLI or credentials.
#[cfg(any(test, target_os = "macos"))]
pub(super) const MEETING_GATEWAY_DEFAULT: &str = "http://127.0.0.1:8787";

/// The gateway origin (`scheme://host[:port]`) of an address, or nil when it carries
/// credentials, a query, a fragment or a path other than the OpenAI-style `/v1`.
pub(super) fn meeting_gateway_origin(address: &str) -> Option<String> {
    let url = url::Url::parse(address.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(url.path(), "" | "/" | "/v1" | "/v1/"))
    .then(|| url.origin().ascii_serialization())
}

fn meeting_gateway_openai_model(model: &str) -> bool {
    model.starts_with("gpt-")
        || model.starts_with("codex-")
        || model.starts_with('o') && model.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
}

pub(super) fn meeting_gateway_model(provider: &Value, model: &str, origin: &str) -> bool {
    let named = !model.is_empty()
        && model.len() <= 256
        && model
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'.'));
    // Do not pass family aliases, routed pools such as `tokscale/free`, or provider prefixes.
    // Only model IDs whose wire protocol on this gateway is known are supported.
    let claude = model.starts_with("claude-") && !model.contains('.');
    // The gateway documents Luna as Codex Responses-Lite-only. This client does not
    // send the internal transport header or impersonate the Codex CLI.
    let driver_model = match provider["driver"].as_str() {
        Some("codex") => claude || (meeting_gateway_openai_model(model) && model != "gpt-5.6-luna"),
        Some("claudeAgent") => {
            claude && provider["auth"]["claudeSubscriptionRoute"] == "customServer"
        }
        _ => false,
    };
    named
        && driver_model
        && picker::can_run(provider)
        && provider["status"] == "ready"
        && provider["instanceId"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        && provider["auth"]["endpoint"]
            .as_str()
            .and_then(meeting_gateway_origin)
            .is_some_and(|endpoint| endpoint == origin)
        && provider["models"]
            .as_array()
            .is_some_and(|models| models.iter().any(|entry| entry["slug"] == model))
}

pub(super) fn meeting_gateway_provider(provider: &Value, origin: &str) -> bool {
    provider["models"].as_array().is_some_and(|models| {
        models.iter().any(|entry| {
            entry["slug"]
                .as_str()
                .is_some_and(|model| meeting_gateway_model(provider, model, origin))
        })
    })
}

#[cfg(target_os = "macos")]
const MEETING_GATEWAY_NOT_READY: Failure = Failure(
    "The selected meeting model is not ready on the AI Gateway. Check Settings and try again.",
);
#[cfg(target_os = "macos")]
const MEETING_GATEWAY_FAILED: Failure = Failure(
    "Could not generate notes through the selected AI Gateway. Usage may have been billed.",
);

/// Call only after checking the owner's per-action confirmation and exact meeting selection.
#[cfg(target_os = "macos")]
pub(super) async fn toolless_meeting_gateway(
    s: &App,
    text: &str,
    provider: &str,
    model: &str,
    origin: &str,
    token: Option<&str>,
) -> Result<String> {
    checked_gateway(s, text, provider, model, origin, token, || async { Ok(()) }).await
}

#[cfg(target_os = "macos")]
pub(super) async fn checked_gateway<F: Future<Output = Result<()>> + std::marker::Send>(
    s: &App,
    text: &str,
    provider: &str,
    model: &str,
    origin: &str,
    token: Option<&str>,
    final_check: impl FnOnce() -> F + std::marker::Send,
) -> Result<String> {
    if text.is_empty() || text.len() > 128 * 1024 {
        return Err(Failure("Meeting text exceeds the AI Gateway input limit."));
    }
    let _turn = s.admit_turn()?;
    let rpc = s.rpc().await.map_err(|_| MEETING_GATEWAY_NOT_READY)?;
    let ready = catalog(&rpc).await.map_err(|_| MEETING_GATEWAY_NOT_READY)?["providers"]
        .as_array()
        .is_some_and(|providers| {
            providers
                .iter()
                .any(|p| p["instanceId"] == provider && meeting_gateway_model(p, model, origin))
        });
    if !ready {
        return Err(MEETING_GATEWAY_NOT_READY);
    }
    let client = meeting_gateway_client()?;
    let endpoint = format!("{origin}/v1/chat/completions");
    final_check().await?;
    gateway_completion(
        gateway_request(&client, &endpoint, model, text, token),
        model,
    )
    .await
}

#[cfg(target_os = "macos")]
fn meeting_gateway_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|_| MEETING_GATEWAY_NOT_READY)
}

#[cfg(target_os = "macos")]
fn gateway_request(
    client: &reqwest::Client,
    endpoint: &str,
    model: &str,
    text: &str,
    token: Option<&str>,
) -> reqwest::RequestBuilder {
    let request = client
        .post(endpoint)
        // This is ai-gateway's documented opt-out of cross-provider and model fallback.
        .header("x-ai-gateway-no-fallback", "1");
    // A gateway outside this Mac requires its access token; never any provider credential.
    match token {
        Some(token) => request.header("x-ai-gateway-token", token),
        None => request,
    }
    .json(&json!({
            "model": model,
            "messages": [{"role": "system", "content": "Return only the requested meeting text. You have no tools or access to external resources."},
                         {"role": "user", "content": text}],
            "tools": [],
            "max_completion_tokens": 4096,
            "stream": false,
            "store": false,
        }))
}

#[cfg(target_os = "macos")]
async fn gateway_completion(request: reqwest::RequestBuilder, model: &str) -> Result<String> {
    const MAX_RESPONSE: usize = 64 * 1024;
    let mut response = request.send().await.map_err(|_| MEETING_GATEWAY_FAILED)?;
    if !response.status().is_success()
        || response.headers().contains_key("x-ai-gateway-fallback")
        || response.headers().contains_key("x-ai-gateway-route")
        || response.headers().contains_key("x-ai-gateway-model")
        || response
            .content_length()
            .is_some_and(|n| n > MAX_RESPONSE as u64)
    {
        return Err(MEETING_GATEWAY_FAILED);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| MEETING_GATEWAY_FAILED)? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(MEETING_GATEWAY_FAILED);
        }
        bytes.extend_from_slice(&chunk);
    }
    let body: Value = serde_json::from_slice(&bytes).map_err(|_| MEETING_GATEWAY_FAILED)?;
    gateway_text(&body, model).ok_or(MEETING_GATEWAY_FAILED)
}

#[cfg(target_os = "macos")]
fn gateway_text(body: &Value, model: &str) -> Option<String> {
    let reported = body["model"].as_str()?;
    // Providers can resolve a public name to a dated snapshot of that same model.
    let dated_snapshot = reported
        .strip_prefix(model)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|date| {
            if model.starts_with("claude-")
                && date.len() == 8
                && date.bytes().all(|b| b.is_ascii_digit())
            {
                time::Date::parse(
                    date,
                    time::macros::format_description!("[year][month][day]"),
                )
                .is_ok()
            } else if meeting_gateway_openai_model(model)
                && date.len() == 10
                && date.bytes().enumerate().all(|(i, b)| {
                    if matches!(i, 4 | 7) {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
            {
                time::Date::parse(
                    date,
                    time::macros::format_description!("[year]-[month]-[day]"),
                )
                .is_ok()
            } else {
                false
            }
        });
    let [choice] = body["choices"].as_array()?.as_slice() else {
        return None;
    };
    let message = &choice["message"];
    if (reported != model && !dated_snapshot)
        || choice["finish_reason"] != "stop"
        || message["role"] != "assistant"
        || !message["function_call"].is_null()
        || !message["refusal"].is_null()
        || !(message["tool_calls"].is_null()
            || message["tool_calls"].as_array().is_some_and(Vec::is_empty))
    {
        return None;
    }
    let text = message["content"].as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The bundled engine's toolless precondition only recognizes Claude's native subscription
/// route. A loopback custom server explicitly marked subscription-only is the same trusted route
/// for Arca, so run the provider's own no-tools CLI path when the engine still has the older check.
async fn gateway_provider(rpc: &T3Client, model: &Value) -> Result<bool> {
    let catalog = catalog(rpc).await?;
    Ok(catalog["providers"].as_array().is_some_and(|providers| {
        providers.iter().any(|p| {
            p["instanceId"] == model["instanceId"]
                && p["driver"] == "claudeAgent"
                && p["auth"]["claudeSubscriptionRoute"] == "customServer"
                && picker::subscription(p)
        })
    }))
}

async fn gateway_toolless(model: &Value, text: &str) -> Result<String> {
    let binary = std::env::var_os("ARCA_CLAUDE_BINARY")
        .or_else(|| Some(std::ffi::OsString::from("claude")))
        .ok_or(Failure("Claude CLI unavailable"))?;
    let model_name = model["model"]
        .as_str()
        .ok_or(Failure("missing Claude model"))?;
    let mut command = tokio::process::Command::new(binary);
    command
        .args([
            "--print",
            "--output-format",
            "text",
            "--tools=",
            "--disallowedTools=*",
            "--permission-mode=dontAsk",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--no-session-persistence",
            "--model",
            model_name,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|_| Failure("Claude CLI unavailable"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        stdin
            .write_all(text.as_bytes())
            .await
            .map_err(|_| Failure("Claude CLI input failed"))?;
    }
    let output = tokio::time::timeout(Duration::from_secs(180), child.wait_with_output())
        .await
        .map_err(|_| Failure("Claude toolless turn timed out"))?
        .map_err(|_| Failure("Claude toolless turn failed"))?;
    if !output.status.success() {
        return Err(Failure("Claude toolless turn failed"));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| Failure("invalid Claude toolless reply"))
        .and_then(|reply| {
            let reply = reply.trim().to_owned();
            (!reply.is_empty())
                .then_some(reply)
                .ok_or(Failure("empty subscription reply"))
        })
}

#[cfg(test)]
mod toolless_tests {
    use super::*;

    fn gateway_row(driver: &str, endpoint: Value) -> Value {
        json!({"instanceId":"owner-gateway", "driver":driver, "enabled":true, "installed":true,
            "status":"ready", "auth":{"status":"authenticated", "claudeSubscriptionRoute":"customServer",
            "endpoint":endpoint}, "models":[{"slug":"gpt-6-astra"},{"slug":"gpt-5.6-luna"},
            {"slug":"claude-opus-5-5"},{"slug":"default"},{"slug":"tokscale/free"},{"slug":"claude-opus-5.5"}]})
    }

    #[test]
    fn meeting_gateway_requires_an_exact_ready_route_and_supported_exact_catalog_id() {
        const LOCAL: &str = MEETING_GATEWAY_DEFAULT;
        for endpoint in [LOCAL, "http://127.0.0.1:8787/v1"] {
            let codex = gateway_row("codex", json!(endpoint));
            assert!(meeting_gateway_provider(&codex, LOCAL));
            assert!(meeting_gateway_model(&codex, "gpt-6-astra", LOCAL));
            assert!(meeting_gateway_model(&codex, "claude-opus-5-5", LOCAL));
            for slug in [
                "default",
                "tokscale/free",
                "claude-opus-5.5",
                "gpt-6.2-sol",
                "gpt-5.6-luna",
            ] {
                assert!(!meeting_gateway_model(&codex, slug, LOCAL), "{slug}");
            }
            let claude = gateway_row("claudeAgent", json!(endpoint));
            assert!(meeting_gateway_model(&claude, "claude-opus-5-5", LOCAL));
            assert!(!meeting_gateway_model(&claude, "gpt-6-astra", LOCAL));
        }
        for endpoint in [
            Value::Null,
            json!("http://127.0.0.1:8788"),
            json!("http://127.0.0.1:8787@elsewhere.invalid"),
            json!("http://127.0.0.1:8787/other"),
            json!("http://127.0.0.1:8787/v1?key=fixture"),
            json!("http://localhost:8787"),
            json!("https://gateway.invalid"),
        ] {
            assert!(!meeting_gateway_provider(
                &gateway_row("codex", endpoint),
                LOCAL
            ));
        }
        let mut disabled = gateway_row("codex", json!(LOCAL));
        disabled["enabled"] = json!(false);
        assert!(!meeting_gateway_provider(&disabled, LOCAL));
        let mut unready = gateway_row("codex", json!(LOCAL));
        unready["status"] = json!("warning");
        assert!(!meeting_gateway_provider(&unready, LOCAL));
        let mut custom = gateway_row("claudeAgent", json!(LOCAL));
        custom["auth"]["claudeSubscriptionRoute"] = json!("subscription");
        assert!(!meeting_gateway_provider(&custom, LOCAL));
        assert!(!meeting_gateway_provider(
            &gateway_row("unknown", json!(LOCAL)),
            LOCAL
        ));
    }

    #[test]
    fn a_configured_gateway_on_another_computer_replaces_this_macs() {
        let remote = "http://studio.tailnet.example:8787";
        let row = gateway_row("codex", json!("http://studio.tailnet.example:8787/v1"));
        assert!(meeting_gateway_provider(&row, remote));
        assert!(meeting_gateway_model(&row, "gpt-6-astra", remote));
        // The chat connection must use the same gateway the meeting setting names.
        assert!(!meeting_gateway_provider(&row, MEETING_GATEWAY_DEFAULT));
        assert!(!meeting_gateway_provider(
            &gateway_row("codex", json!(MEETING_GATEWAY_DEFAULT)),
            remote
        ));
        assert!(!meeting_gateway_provider(
            &gateway_row("codex", json!("https://studio.tailnet.example:8787")),
            remote
        ));
    }

    #[test]
    fn a_gateway_address_is_an_origin_without_credentials_or_extra_path() {
        for (address, origin) in [
            ("http://127.0.0.1:8787", "http://127.0.0.1:8787"),
            ("http://127.0.0.1:8787/", "http://127.0.0.1:8787"),
            ("http://127.0.0.1:8787/v1", "http://127.0.0.1:8787"),
            (" https://Gateway.Example/v1/ ", "https://gateway.example"),
            ("http://100.64.0.7:9000", "http://100.64.0.7:9000"),
            ("http://[fd7a:115c::5]:8787", "http://[fd7a:115c::5]:8787"),
        ] {
            assert_eq!(
                meeting_gateway_origin(address).as_deref(),
                Some(origin),
                "{address}"
            );
        }
        for address in [
            "",
            "gateway.example:8787",
            "ftp://gateway.example",
            "http://user:pass@gateway.example",
            "http://gateway.example/other",
            "http://gateway.example/v1/chat/completions",
            "http://gateway.example?token=fixture",
            "http://gateway.example#v1",
            "file:///tmp/gateway",
        ] {
            assert!(meeting_gateway_origin(address).is_none(), "{address}");
        }
    }

    #[cfg(target_os = "macos")]
    fn gateway_response(model: &str, text: &str) -> Value {
        json!({"model":model, "choices":[{"finish_reason":"stop", "message":{
            "role":"assistant", "content":text}}]})
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn meeting_gateway_response_never_accepts_tools_or_a_different_model() {
        for (requested, reported, matches) in [
            ("gpt-4.1", "gpt-4.1", true),
            ("gpt-4.1", "gpt-4.1-2025-04-14", true),
            ("gpt-4.1", "gpt-4.1-2024-02-29", true),
            ("gpt-4.1", "gpt-4.1-2025-02-29", false),
            ("gpt-4.1", "gpt-4.1-20250414", false),
            ("gpt-4.1", "gpt-4.1-mini-2025-04-14", false),
            ("gpt-4.1", "gpt-4.1-2025-04-14-extra", false),
            ("claude-opus-5-5", "claude-opus-5-5-20260230", false),
            ("claude-opus-5-5", "claude-opus-5-5-2026-12-01", false),
        ] {
            let response = gateway_response(reported, "Summary.");
            assert_eq!(
                gateway_text(&response, requested).is_some(),
                matches,
                "{requested} / {reported}"
            );
        }
        let model = "claude-opus-5-5";
        let mut response = gateway_response("claude-opus-5-5-20261201", "Summary.");
        assert_eq!(gateway_text(&response, model).as_deref(), Some("Summary."));
        assert!(gateway_text(&response, "claude-opus-5-6").is_none());
        response["choices"][0]["message"]["tool_calls"] = json!([{"id":"tool-fixture"}]);
        assert!(gateway_text(&response, model).is_none());
        response["choices"][0]["message"]["tool_calls"] = json!([]);
        response["choices"][0]["message"]["function_call"] = json!({"name":"fixture"});
        assert!(gateway_text(&response, model).is_none());
        response["choices"][0]["message"]["function_call"] = Value::Null;
        response["choices"][0]["finish_reason"] = json!("length");
        assert!(gateway_text(&response, model).is_none());
        assert!(gateway_text(&gateway_response(model, "  "), model).is_none());
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn meeting_gateway_request_is_stateless_and_never_follows_redirects() {
        let client = meeting_gateway_client().unwrap();
        let model = "gpt-6.2-astra";
        let text = "synthetic meeting text";
        let production = gateway_request(
            &client,
            &format!("{MEETING_GATEWAY_DEFAULT}/v1/chat/completions"),
            model,
            text,
            None,
        )
        .build()
        .unwrap();
        assert_eq!(
            production.url().as_str(),
            "http://127.0.0.1:8787/v1/chat/completions"
        );
        assert_eq!(production.headers()["x-ai-gateway-no-fallback"], "1");
        for forbidden in [
            "authorization",
            "cookie",
            "x-api-key",
            "x-ai-gateway-token",
            "x-ai-gateway-subscription-only",
            "originator",
            "x-openai-internal-codex-responses-lite",
        ] {
            assert!(!production.headers().contains_key(forbidden));
        }
        let wire: Value =
            serde_json::from_slice(production.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(
            wire,
            json!({
                "model":model,
                "messages":[{"role":"system","content":"Return only the requested meeting text. You have no tools or access to external resources."},
                            {"role":"user","content":text}],
                "tools":[],"max_completion_tokens":4096,"stream":false,"store":false
            })
        );

        // Only synthetic loopback sockets on ephemeral ports ever receive test traffic.
        use axum::routing::post;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let fixture = Router::new()
            .route(
                "/v1/chat/completions",
                post(
                    move |headers: axum::http::HeaderMap, Json(input): Json<Value>| async move {
                        assert_eq!(headers["x-ai-gateway-no-fallback"], "1");
                        assert_eq!(input, wire);
                        Json(gateway_response(model, "Fixture answer"))
                    },
                ),
            )
            .route(
                "/redirect",
                post(|| async { axum::response::Redirect::temporary("/never-send") }),
            )
            .route(
                "/never-send",
                post(move || async move {
                    seen.fetch_add(1, Ordering::SeqCst);
                    Json(gateway_response(model, "Redirected"))
                }),
            )
            .route(
                "/fallback",
                post(move || async move {
                    (
                        [("x-ai-gateway-fallback", "another-provider")],
                        Json(gateway_response(model, "Fallback")),
                    )
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, fixture).await.unwrap() });
        let complete =
            |path| gateway_request(&client, &format!("{origin}{path}"), model, text, None);
        assert_eq!(
            gateway_completion(complete("/v1/chat/completions"), model)
                .await
                .unwrap(),
            "Fixture answer"
        );
        assert!(
            gateway_completion(complete("/redirect"), model)
                .await
                .is_err()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(
            gateway_completion(complete("/fallback"), model)
                .await
                .is_err()
        );
        server.abort();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_gateway_access_token_goes_only_in_its_own_header() {
        let client = meeting_gateway_client().unwrap();
        let request = gateway_request(
            &client,
            "http://studio.tailnet.example:8787/v1/chat/completions",
            "gpt-6.2-astra",
            "synthetic meeting text",
            Some("fixture-gateway-token"),
        )
        .build()
        .unwrap();
        assert_eq!(
            request.headers()["x-ai-gateway-token"],
            "fixture-gateway-token"
        );
        for forbidden in ["authorization", "cookie", "x-api-key"] {
            assert!(!request.headers().contains_key(forbidden));
        }
        let body = std::str::from_utf8(request.body().unwrap().as_bytes().unwrap()).unwrap();
        assert!(!body.contains("fixture-gateway-token"));
    }

    #[test]
    fn refuses_missing_and_unknown_markers() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("t3");
        let marker = dir.path().join("ARCA_TOOLLESS");
        assert!(require_toolless(&binary).is_err());
        std::fs::write(&marker, "4").unwrap();
        assert!(require_toolless(&binary).is_err());
        std::fs::write(&marker, "3").unwrap();
        assert!(require_toolless(&binary).is_ok());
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

    #[test]
    fn the_judge_prefers_another_ready_subscription() {
        let ready = |id: &str, driver: &str| {
            json!({"instanceId":id,"driver":driver,"enabled":true,"installed":true,
            "status":"ready","auth":{"status":"authenticated","type":"chatgpt","subscriptionSharing":true}})
        };
        let mut claude = ready("claude", "claudeAgent");
        claude["auth"]["type"] = json!("max");
        let both = json!([ready("codex", "codex"), claude.clone()]);
        assert_eq!(other_toolless(&both, "codex").as_deref(), Some("claude"));
        assert_eq!(other_toolless(&both, "claude").as_deref(), Some("codex"));
        assert_eq!(
            other_toolless(&json!([ready("codex", "codex")]), "codex"),
            None
        );
        assert_eq!(
            other_toolless(&json!([ready("x", "opencode")]), "codex"),
            None
        );
    }
}

/// Dispatch one turn without a client stream; `follow` then waits for it.
async fn start(
    s: &App,
    id: &str,
    text: String,
    selection: Selection,
) -> std::result::Result<(T3Client, ThreadStream, String), NoteAttempt> {
    dispatch(
        s,
        id,
        Send {
            text,
            selection: Some(selection),
            dispatch_mode: DispatchMode::StartImmediately,
            message_id: uuid::Uuid::new_v4().to_string(),
            attachments: Vec::new(),
            from_arca: false,
            phone_approves: false,
        },
        None,
        None,
    )
    .await
}

/// Sends a worker thread its instructions. The message id was saved before, so sending again after
/// a crash is the same message to the engine.
pub(super) async fn hand_off(
    s: &App,
    id: &str,
    text: &str,
    message_id: &str,
    selection: Selection,
    busy: bool,
) -> Result<(T3Client, ThreadStream, String)> {
    let dispatch_mode = if busy {
        DispatchMode::QueueAfterActive
    } else {
        DispatchMode::StartImmediately
    };
    dispatch(
        s,
        id,
        Send {
            text: text.to_owned(),
            selection: Some(selection),
            dispatch_mode,
            message_id: message_id.to_owned(),
            attachments: Vec::new(),
            from_arca: false,
            phone_approves: false,
        },
        None,
        None,
    )
    .await
    .map_err(NoteAttempt::failure)
}

/// Sends a message Arca writes itself into a visible chat, under the thread's own model and
/// access. The engine records it as a system message, so it never reads as the user's words.
pub(super) async fn start_from_arca(
    s: &App,
    id: &str,
    text: String,
    message_id: String,
) -> Result<(T3Client, ThreadStream, String)> {
    dispatch(
        s,
        id,
        Send {
            text,
            selection: None,
            dispatch_mode: DispatchMode::StartImmediately,
            message_id,
            attachments: Vec::new(),
            from_arca: true,
            phone_approves: false,
        },
        None,
        None,
    )
    .await
    .map_err(NoteAttempt::failure)
}

/// Run one turn without a client stream and return the final assistant message.
pub(super) async fn background(
    s: &App,
    id: &str,
    text: String,
    selection: Selection,
) -> std::result::Result<Value, NoteAttempt> {
    let (rpc, mut stream, mid) = start(s, id, text, selection).await?;
    let visible = s.memory.memory_thread().as_deref() != Some(id);
    let watch = Watch {
        tx: None,
        notify_phone: visible,
        desktop_alert: visible,
        tells_end: true,
        decline_approvals: true,
        only_writes: false,
        redact_errors: true,
    };
    follow_with(&rpc, &mut stream, id, &mid, watch)
        .await
        .map_err(NoteAttempt::engine)
}

/// Follows one turn to its end. `decline_approvals` is for runs nobody watches (memory and meeting
/// jobs): a tool request there is declined at once. A chat the user can see leaves it to the card.
// Keep the existing call interface while the turn followers share these independent options.
#[allow(clippy::too_many_arguments)]
pub(super) async fn follow(
    rpc: &T3Client,
    stream: &mut ThreadStream,
    id: &str,
    mid: &str,
    tx: Option<&Frames>,
    notify_phone: bool,
    desktop_alert: bool,
    decline_approvals: bool,
) -> Result<Value> {
    let watch = Watch {
        tx,
        notify_phone,
        desktop_alert,
        tells_end: true,
        decline_approvals,
        only_writes: false,
        redact_errors: false,
    };
    follow_with(rpc, stream, id, mid, watch).await
}

async fn follow_with(
    rpc: &T3Client,
    stream: &mut ThreadStream,
    id: &str,
    mid: &str,
    watch: Watch<'_>,
) -> Result<Value> {
    match watch_turn(rpc, stream, id, mid, watch).await? {
        Watched::Ended(reply) => Ok(if reply.is_null() {
            reply
        } else {
            message(&reply)
        }),
        Watched::Lost(run) => finish_disconnected(rpc, id, &run).await,
    }
}

/// Follows a worker's turn while the connection lasts and raises its questions and approvals.
/// Losing sight of it never stops it: the engine's own record says how it ended. `rings` is for a
/// result Arca cannot tell in the main chat, so the thread's own alert has to.
pub(super) async fn follow_worker(
    rpc: &T3Client,
    stream: &mut ThreadStream,
    id: &str,
    mid: &str,
    rings: bool,
) {
    let watch = Watch {
        tx: None,
        notify_phone: true,
        desktop_alert: true,
        tells_end: rings,
        decline_approvals: false,
        only_writes: false,
        redact_errors: false,
    };
    let _ = watch_turn(rpc, stream, id, mid, watch).await;
}

const WRITING: Duration = Duration::from_secs(180);
const ACTED: Failure = Failure("it used a tool instead of only writing");
const ASKED: Failure = Failure("it asked a question instead of writing");

/// Runs one turn that may only write, in a thread nobody sees, and returns the reply as the model
/// wrote it. Every approval is declined. The engine's own tools run without asking in every access
/// mode, so the first sign of one ends the turn and its reply is thrown away.
pub(super) async fn only_write(
    s: &App,
    id: &str,
    text: String,
    selection: Selection,
) -> Result<String> {
    let _turn = s.admit_turn()?;
    let writing = async {
        let (rpc, mut stream, mid) = start(s, id, text, selection)
            .await
            .map_err(NoteAttempt::failure)?;
        let watch = Watch {
            tx: None,
            notify_phone: false,
            desktop_alert: false,
            tells_end: false,
            decline_approvals: true,
            only_writes: true,
            redact_errors: false,
        };
        match watch_turn(&rpc, &mut stream, id, &mid, watch).await? {
            Watched::Ended(reply) => Ok(reply["text"].as_str().unwrap_or_default().to_owned()),
            Watched::Lost(_) => Err(Failure("the engine stream ended before this was written")),
        }
    };
    tokio::time::timeout(WRITING, writing)
        .await
        .map_err(|_| Failure("writing took too long"))?
}

/// A tool that went ahead. Subagents, web searches and the engine's own tools never ask, so their
/// first sign counts. Everything else asks and is declined, unless the person allowed it in the
/// CLI's own settings; then it counts once it ran. Reading on this Mac changes nothing.
fn acted(item: &Value) -> bool {
    const READS: [&str; 7] = [
        "Read",
        "Grep",
        "Glob",
        "LS",
        "NotebookRead",
        "TodoWrite",
        "ToolSearch",
    ];
    let tool = item["toolName"].as_str().unwrap_or_default();
    let source = item["toolSource"]["key"].as_str().unwrap_or_default();
    let own = [tool, source]
        .iter()
        .any(|name| name.contains("t3-code") || name.contains("t3_code"));
    let ran = item["status"] == "completed";
    match item["type"].as_str() {
        Some("subagent" | "web_search") => true,
        Some("dynamic_tool") => own || ran && !READS.contains(&tool),
        Some("command_execution" | "file_change") => ran,
        _ => false,
    }
}

struct Watch<'a> {
    tx: Option<&'a Frames>,
    notify_phone: bool,
    desktop_alert: bool,
    /// The end of the run is an alert too, not only what waits for the person.
    tells_end: bool,
    decline_approvals: bool,
    /// The turn ends when it acts or asks a question.
    only_writes: bool,
    redact_errors: bool,
}

enum Watched {
    /// The reply as the engine has it, or null when the message steered a turn that was already
    /// running.
    Ended(Value),
    /// The stream broke while this run (empty: none yet) was going.
    Lost(String),
}

async fn watch_turn(
    rpc: &T3Client,
    stream: &mut ThreadStream,
    id: &str,
    mid: &str,
    watch: Watch<'_>,
) -> Result<Watched> {
    let Watch {
        tx,
        notify_phone,
        desktop_alert,
        tells_end,
        decline_approvals,
        only_writes,
        redact_errors,
    } = watch;
    let main = tx.is_some_and(|frames| frames.main);
    let mut run = String::new();
    let mut last = Value::Null;
    let mut first = true;
    loop {
        let Some(item) = stream.next().await else {
            return Ok(Watched::Lost(run));
        };
        let item = match item {
            Ok(item) => item,
            Err(error) => {
                if !redact_errors {
                    eprintln!("Arca chat stream interrupted for {id}: {error}");
                }
                return Ok(Watched::Lost(run));
            }
        };
        if let ThreadItem::Snapshot { projection, .. } = &item
            && projection["turnItems"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|i| is_steer(i, mid))
        {
            return Ok(Watched::Ended(Value::Null));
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
            if only_writes {
                let mut items = projection["turnItems"].as_array().into_iter().flatten();
                if items.any(|i| i["runId"] == run && acted(i)) {
                    return Err(ACTED);
                }
                if super::questions::pending(projection).any(|q| q["runId"] == run) {
                    return Err(ASKED);
                }
            }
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
                if tells_end {
                    phone_end(main, id, active, &last);
                }
                if super::questions::pending(projection).any(|q| q["runId"] == run) {
                    arca_relay_link::questions_changed(id);
                }
            }
            if desktop_alert {
                if tells_end {
                    report_end(main, id, active);
                }
                for question in super::questions::pending(projection).filter(|q| q["runId"] == run)
                {
                    desktop_event("question", id, &question["requestId"]);
                }
            }
            match active["status"].as_str() {
                Some("completed") if !last.is_null() => return Ok(Watched::Ended(last)),
                Some("completed" | "failed" | "cancelled" | "interrupted" | "rolled_back") => {
                    return Err(Failure("run ended without an assistant reply"));
                }
                _ => {}
            }
            if decline_approvals {
                for req in projection["runtimeRequests"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| r["runId"] == run)
                {
                    decline_request(rpc, id, req).await?;
                }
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
                if notify_phone && tells_end {
                    phone_end(main, id, &p, &last);
                }
                if desktop_alert && tells_end {
                    report_end(main, id, &p);
                }
                match p["status"].as_str() {
                    Some("completed") => {
                        if last.is_null() {
                            return Err(Failure("run completed without an assistant message"));
                        }
                        eprintln!("Arca chat completed");
                        return Ok(Watched::Ended(last));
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
            "turn-item.updated" if is_steer(&p, mid) => return Ok(Watched::Ended(Value::Null)),
            "turn-item.updated" if !run.is_empty() && p["runId"] == run => {
                if only_writes && acted(&p) {
                    return Err(ACTED);
                }
                if notify_phone && p["type"] == "user_input_request" {
                    arca_relay_link::questions_changed(id);
                    desktop_event("refresh", id, &p["requestId"]);
                }
                // A secret card the agent opened must show up without a reload.
                if notify_phone && p["type"] == "secret_request" {
                    desktop_event("refresh", id, &p["id"]);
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
                if only_writes && p["kind"] == "user_input" && p["status"] == "pending" {
                    return Err(ASKED);
                }
                if notify_phone && p["kind"] == "user_input" {
                    arca_relay_link::questions_changed(id);
                    if desktop_alert {
                        report_event("request", id, &p);
                    } else {
                        desktop_event("refresh", id, &p["id"]);
                    }
                }
                // An approval is raised to the person the same way a question is.
                if desktop_alert && approval_pending(&p) {
                    desktop_event("approval", id, &p["id"]);
                }
                if notify_phone {
                    arca_relay_link::observe(&event.event_type, id, &p);
                }
                // A visible chat leaves an approval to the user's card; an unwatched job declines it.
                if decline_approvals {
                    decline_request(rpc, id, &p).await?;
                } else if desktop_alert && p["kind"] != "user_input" {
                    report_event("request", id, &p);
                }
            }
            _ => {}
        }
    }
}

/// A stream can be interrupted after the engine has accepted a run. Do not leave the daemon's
/// caller staring at a live run forever. Ask the engine to close that run, then surface the
/// failure through the SSE stream so the UI can render a terminal error.
async fn finish_disconnected(rpc: &T3Client, thread: &str, run: &str) -> Result<Value> {
    if !run.is_empty() {
        let _ = rpc
            .unary(
                "orchestration.forceStopThread",
                &json!({"threadId":thread,"runId":run}),
            )
            .await;
    }
    Err(Failure(
        "the engine stream ended before this run finished; the run was stopped",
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
pub(super) fn desktop_event(kind: &str, thread: &str, event: &Value) {
    if let Some(id) = event.as_str() {
        println!(
            "chat-event {}",
            json!({"kind":kind, "thread":thread, "id":id})
        );
    }
}
/// The alert a run or request update raises on the desktop, if any.
fn event_signal(kind: &str, p: &Value) -> Option<&'static str> {
    Some(match (kind, p["status"].as_str()) {
        ("run.updated", Some("failed")) => "failed",
        ("run.updated", Some("completed" | "cancelled" | "interrupted")) => "finished",
        ("request", Some("pending")) if p["responseCapability"]["type"] == "live" => "question",
        ("request", _) => "refresh",
        _ => return None,
    })
}
/// A live approval waits for the person: anything pending that is not a question.
fn approval_pending(p: &Value) -> bool {
    super::approvals::needs_approval(p)
}
fn report_event(kind: &str, thread: &str, p: &Value) {
    if let Some(signal) = event_signal(kind, p) {
        desktop_event(signal, thread, &p["id"]);
    }
}

/// The alert for the end of a run. In the main chat a reply is a message from Arca: work it hands off
/// only starts then, so nothing may say that it has finished.
fn end_signal(main: bool, run: &Value) -> Option<&'static str> {
    match event_signal("run.updated", run) {
        Some("finished") if main && run["status"] == "completed" => Some("arca"),
        signal => signal,
    }
}
fn report_end(main: bool, thread: &str, run: &Value) {
    if let Some(signal) = end_signal(main, run) {
        desktop_event(signal, thread, &run["id"]);
    }
}

/// The phone hears of the end of a run as finished work. A reply that hands work off is not that: an
/// open view reads the chat again, and the push comes with the result.
fn phone_end(main: bool, thread: &str, run: &Value, reply: &Value) {
    if main && hands_off(run, reply) {
        arca_relay_link::questions_changed(thread);
    } else {
        arca_relay_link::observe("run.updated", thread, run);
    }
}
fn hands_off(run: &Value, reply: &Value) -> bool {
    let text = reply["text"].as_str().unwrap_or_default();
    run["status"] == "completed" && !agent_loop::task_blocks(text).is_empty()
}

async fn decline_request(rpc: &T3Client, id: &str, p: &Value) -> Result<()> {
    if super::approvals::needs_approval(p) {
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

pub(super) async fn stop_from(
    state: State<App>,
    path: Path<String>,
    phone: Option<axum::Extension<idle::FromPhone>>,
) -> Result<Response> {
    if phone.is_some() {
        stop_device(state.0, path.0, true).await
    } else {
        stop(state, path).await
    }
}

pub(super) async fn stop(State(s): State<App>, Path(id): Path<String>) -> Result<Response> {
    stop_device(s, id, false).await
}

async fn stop_device(s: App, id: String, phone: bool) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    let cancelled = agent_loop::is_main(&s.state, &id)
        .then(|| PendingSend::stop_latest(&s, phone))
        .flatten();
    match cancelled {
        Some((_, true)) => {}
        Some((mid, false)) => interrupt(&s, &id, Some(&mid)).await?,
        None => interrupt(&s, &id, None).await?,
    }
    Ok(Json(Value::Null).into_response())
}

async fn interrupt(s: &App, id: &str, mid: Option<&str>) -> Result<()> {
    // A local or deferred Stop is already acknowledged. Only check for a running copy of its ID.
    let p = if mid.is_some() {
        let Ok(Ok(p)) = tokio::time::timeout(Duration::from_secs(2), s.detail(id)).await else {
            return Ok(());
        };
        p
    } else {
        s.detail(id).await?
    };
    if let Some(run) = active_run(&p).filter(|run| mid.is_none_or(|id| run["userMessageId"] == id))
    {
        s.rpc().await?.unary(
            "orchestration.dispatchCommand",
            &json!({"type":"run.interrupt","commandId":random_id(),"threadId":id,"runId":run["id"]}),
        )
        .await?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum QueueAction {
    Edit {
        text: String,
    },
    Cancel,
    /// Steer the running turn with this message, or start it now when nothing runs.
    SendNow,
    /// Move this message before another queued one; no `before` moves it to the end.
    Reorder {
        before: Option<String>,
    },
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
    if !super::runs::plain_id(&run) {
        return Err(Failure("invalid queued message"));
    }
    let mut command = json!({"commandId":random_id(), "threadId":id, "runId":run});
    match action {
        QueueAction::SendNow => {
            let p = s.detail(&id).await?;
            command = super::runs::send_now_command(&id, &run, active_run(&p));
        }
        QueueAction::Reorder { before } => {
            command = super::runs::reorder_command(&id, &run, before.as_deref())?;
        }
        QueueAction::Edit { text } => {
            if text.trim().is_empty() || text.len() > 128 * 1024 {
                return Err(Failure("invalid chat message"));
            }
            // The client edits the person's words. What Arca put before them stays with the message.
            let p = s.detail(&id).await?;
            let rows = |key: &str| p[key].as_array().into_iter().flatten();
            let before = rows("runs")
                .find(|r| r["id"] == run.as_str())
                .and_then(|r| rows("messages").find(|m| m["id"] == r["userMessageId"]))
                .and_then(|m| m["text"].as_str())
                .map_or("", super::captain::context_of);
            command["type"] = json!("queued-run.edit");
            command["text"] = json!(format!("{before}{text}"));
        }
        QueueAction::Cancel => command["type"] = json!("queued-run.cancel"),
    }
    // The engine checks queue membership atomically with the mutation.
    s.rpc()
        .await?
        .unary("orchestration.dispatchCommand", &command)
        .await?;
    Ok(Json(Value::Null).into_response())
}

#[cfg(test)]
mod dispatch_mode_tests {
    use super::*;

    #[test]
    fn only_a_first_message_title_is_offered_to_t3_for_renaming() {
        let empty = |title: &str| json!({"thread":{"title":title},"messages":[]});
        let long = "x".repeat(120);
        assert_eq!(
            title_seed(&empty("Fix the build"), "  Fix the build \n"),
            Some("Fix the build".into())
        );
        assert_eq!(
            title_seed(&empty(&"x".repeat(80)), &long),
            Some("x".repeat(80))
        );
        // A name someone chose, a thread that already talked, and an empty message get no seed.
        assert_eq!(title_seed(&empty("Release notes"), "Fix the build"), None);
        assert_eq!(
            title_seed(
                &json!({"thread":{"title":"Fix"},"messages":[{"id":"m"}]}),
                "Fix"
            ),
            None
        );
        assert_eq!(title_seed(&empty("Arca chat"), "   "), None);
    }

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
            follow(
                &rpc,
                &mut stream,
                "chat",
                "later",
                None,
                false,
                false,
                false,
            ),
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
            // Pasted text is a file thing: an image cannot claim it, and the tag is exact.
            ChatAttachment {
                source: Some(json!({"_tag":"pasted-text"})),
                ..image(id, 1)
            },
            ChatAttachment {
                source: Some(json!({"_tag":"pasted-text","path":"/etc/passwd"})),
                ..pdf.clone()
            },
        ];
        let pasted = ChatAttachment {
            source: Some(json!({"_tag":"pasted-text"})),
            ..pdf.clone()
        };
        assert!(check_attachments(std::slice::from_ref(&pasted)).is_ok());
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
mod approval_tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    /// A tool approval waits for the user's card. Nothing the daemon sends may answer it: the old
    /// code declined it at once and the agent never got to ask again.
    #[tokio::test]
    async fn a_pending_approval_is_never_answered_by_the_daemon() {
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
            let event = |i: usize, kind: &str, payload: Value| {
                json!({
                "kind":"event","sequence":i,"event":{"id":format!("e{i}"),"threadId":"chat",
                "occurredAt":"2026-12-03T12:00:00Z","type":kind,"payload":payload}})
            };
            let values = vec![
                event(
                    1,
                    "run.created",
                    json!({"id":"r","status":"running","userMessageId":"m"}),
                ),
                event(
                    2,
                    "runtime-request.created",
                    json!({"id":"approve-me","kind":"command","status":"pending","runId":"r","responseCapability":{"type":"live"}}),
                ),
                event(
                    3,
                    "message.updated",
                    json!({"runId":"r","role":"assistant","text":"done"}),
                ),
                event(
                    4,
                    "run.updated",
                    json!({"id":"r","status":"completed","userMessageId":"m"}),
                ),
            ];
            ws.send(Message::Text(
                json!({"_tag":"Chunk","requestId":request["id"],"values":values})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            // Anything the daemon writes after the subscription is an answer to the approval.
            let deadline = tokio::time::Instant::now() + Duration::from_millis(400);
            while let Ok(Some(Ok(frame))) = tokio::time::timeout_at(deadline, ws.next()).await {
                let frame: Value =
                    serde_json::from_slice(&frame.into_data()).unwrap_or(Value::Null);
                assert_ne!(
                    frame["_tag"], "Request",
                    "daemon answered an approval: {frame}"
                );
            }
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
        let reply = follow(&rpc, &mut stream, "chat", "m", None, false, false, false)
            .await
            .unwrap();
        assert_eq!(reply["markdown"], "done");
        engine.await.unwrap();
    }

    /// A memory or meeting job has nobody to ask, so its tool request is declined at once.
    #[tokio::test]
    async fn an_unwatched_job_still_declines_a_tool_request() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let engine = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            let request: Value =
                serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
            let event = |i: usize, kind: &str, payload: Value| {
                json!({
                "kind":"event","sequence":i,"event":{"id":format!("e{i}"),"threadId":"chat",
                "occurredAt":"2026-12-03T12:00:00Z","type":kind,"payload":payload}})
            };
            let values = vec![
                event(
                    1,
                    "run.created",
                    json!({"id":"r","status":"running","userMessageId":"m"}),
                ),
                event(
                    2,
                    "runtime-request.created",
                    json!({"id":"ask","kind":"command","status":"pending","runId":"r","responseCapability":{"type":"live"}}),
                ),
            ];
            ws.send(Message::Text(
                json!({"_tag":"Chunk","requestId":request["id"],"values":values})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            while let Some(Ok(frame)) = ws.next().await {
                let frame: Value =
                    serde_json::from_slice(&frame.into_data()).unwrap_or(Value::Null);
                if frame["_tag"] == "Request" {
                    assert_eq!(frame["payload"]["type"], "runtime-request.respond");
                    assert_eq!(frame["payload"]["requestId"], "ask");
                    assert_eq!(frame["payload"]["decision"], "decline");
                    return;
                }
            }
            panic!("the unwatched job never declined the request");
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
        let waiting = tokio::spawn(async move {
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                follow(&rpc, &mut stream, "chat", "m", None, false, false, true),
            )
            .await;
        });
        engine.await.unwrap();
        waiting.abort();
    }

    #[tokio::test]
    async fn an_interrupted_stream_force_stops_the_accepted_run() {
        let server = fake_engine::start_fake_server().await;
        let rpc = T3Client::connect(
            server.url.parse().unwrap(),
            arca_t3::T3Auth::Bearer("fixture".into()),
        )
        .await
        .unwrap();
        let connection = server.next_connection().await;
        let task = tokio::spawn(async move { finish_disconnected(&rpc, "chat", "run-1").await });
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.forceStopThread");
        assert_eq!(
            request["payload"],
            json!({"threadId":"chat","runId":"run-1"})
        );
        connection
            .send_exit(request["id"].as_str().unwrap(), Value::Null)
            .await;
        assert_eq!(
            task.await.unwrap().unwrap_err().0,
            "the engine stream ended before this run finished; the run was stopped"
        );
    }
}

#[cfg(test)]
mod alert_tests {
    use super::*;

    #[test]
    fn a_failed_run_alerts_as_failed_and_other_endings_as_finished() {
        let run = |status: &str| json!({"id":"r","status":status});
        assert_eq!(event_signal("run.updated", &run("failed")), Some("failed"));
        for ended in ["completed", "cancelled", "interrupted"] {
            assert_eq!(event_signal("run.updated", &run(ended)), Some("finished"));
        }
        assert_eq!(event_signal("run.updated", &run("running")), None);
    }

    #[test]
    fn a_reply_in_the_main_chat_alerts_as_a_message_and_not_as_finished_work() {
        let run = |status: &str| json!({"id":"r","status":status});
        assert_eq!(end_signal(true, &run("completed")), Some("arca"));
        assert_eq!(end_signal(false, &run("completed")), Some("finished"));
        assert_eq!(end_signal(true, &run("failed")), Some("failed"));
        assert_eq!(end_signal(true, &run("running")), None);
    }

    #[test]
    fn a_reply_that_hands_work_off_is_not_pushed_as_finished_work() {
        let run = |status: &str| json!({"id":"r","status":status});
        let block = "```arca-task\n{\"title\":\"Plans\",\"task\":\"Compare\"}\n```";
        let reply = json!({"text":format!("On it.\n\n{block}")});
        assert!(hands_off(&run("completed"), &reply));
        assert!(!hands_off(&run("failed"), &reply));
        assert!(!hands_off(
            &run("completed"),
            &json!({"text":"B is cheaper."})
        ));
        assert!(!hands_off(&run("completed"), &Value::Null));
    }

    #[test]
    fn a_live_pending_approval_is_not_a_question_and_a_question_is_not_an_approval() {
        let live = |kind: &str, status: &str| json!({"id":"q","kind":kind,"status":status,"responseCapability":{"type":"live"}});
        assert!(approval_pending(&live("command_approval", "pending")));
        assert!(!approval_pending(&live("user_input", "pending")));
        assert!(!approval_pending(&live("command_approval", "resolved")));
        assert!(!approval_pending(
            &json!({"kind":"command_approval","status":"pending","responseCapability":{"type":"async"}})
        ));
        assert_eq!(
            event_signal("request", &live("user_input", "pending")),
            Some("question")
        );
        assert_eq!(
            event_signal("request", &live("user_input", "resolved")),
            Some("refresh")
        );
    }
}
