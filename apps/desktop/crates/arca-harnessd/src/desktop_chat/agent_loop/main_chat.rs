//! Which T3 thread is the main chat. The daemon owns the answer (`captain.json`), so the window,
//! the phone and the loop agree on it. A window used to keep its own choice; it hands that over once.
use super::super::*;
use super::blocks::{choices_as_text, visible};
use super::models::Pick;
use super::speak::{self, Silent};
use crate::desktop_chat::briefing::events::ArcaMessage;
use crate::desktop_chat::briefing::schedule;
use serde::Serialize;

const TITLE: &str = "Arca";

/// The loop and the window may both need the first main chat at the same moment.
static OPENING: Mutex<()> = Mutex::const_new(());

pub(in crate::desktop_chat) fn is_main(state: &std::path::Path, id: &str) -> bool {
    captain::load(state).main.as_deref() == Some(id)
}

/// The model the main chat runs on, as the sidebar's saved list has it.
pub(in crate::desktop_chat) fn model(s: &Service) -> Option<Pick> {
    let main = captain::load(&s.state).main?;
    let rows = std::fs::read(s.state.join("thread-list.json")).ok()?;
    let rows: Vec<Value> = serde_json::from_slice(&rows).ok()?;
    let row = rows.into_iter().find(|r| r["id"] == main.as_str())?;
    Some(Pick {
        provider: row["provider"].as_str()?.to_owned(),
        model: row["model"].as_str()?.to_owned(),
    })
}

/// The model the person picked for the main chat, as the window sends it and the book keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::desktop_chat) struct Picked {
    provider: String,
    model: String,
    /// They picked it although it bills by use.
    #[serde(default, rename = "allowMetered")]
    pub(super) billed: bool,
}

impl Picked {
    /// What a message of theirs names. One from the phone names nothing.
    pub fn of(sel: &Selection) -> Option<Self> {
        Some(Self {
            provider: sel.provider.clone()?,
            model: sel.model.clone()?,
            billed: sel.permits_metered(),
        })
    }

    pub(super) fn model(&self) -> (&str, &str) {
        (&self.provider, &self.model)
    }

    /// Runs a message that names no model on this one.
    pub fn choose(self, sel: &mut Selection) {
        sel.allow_metered = self.billed;
        (sel.provider, sel.model) = (Some(self.provider), Some(self.model));
    }
}

/// Keeps the person's pick. False when it is the one they had.
pub(in crate::desktop_chat) fn pick(state: &std::path::Path, picked: Picked) -> bool {
    let new = captain::load(state).picked.as_ref() != Some(&picked);
    if new {
        captain::edit(state, |b| b.picked = Some(picked));
    }
    new
}

/// The pick a message in this chat runs on when it names no model itself, as one from the phone.
pub(in crate::desktop_chat) fn pick_for(
    state: &std::path::Path,
    id: &str,
    sel: Option<&Selection>,
) -> Option<Picked> {
    let named =
        sel.is_some_and(|s| s.provider.is_some() || s.model.is_some() || s.subscription_only);
    let book = captain::load(state);
    let main = book.main.as_deref() == Some(id);
    book.picked.filter(|_| main && !named)
}

/// `POST /v3/chat/main/model`: the person picked this model for the main chat. Their next message
/// says so too, but Arca may have something to say before that.
pub(in crate::desktop_chat) async fn pick_model(
    State(s): State<App>,
    Json(picked): Json<Picked>,
) -> Json<Value> {
    if pick(&s.state, picked) {
        s.briefing.notify.notify_one();
    }
    Json(Value::Null)
}

/// What Arca writes on in this main chat: the person's pick, also before a message of theirs went
/// out on it, else what the chat runs on.
pub(super) fn writes_on(picked: Option<&Picked>, thread: &Value) -> Value {
    match picked {
        Some(p) if speak::model_of(thread) != Some(p.model()) => {
            json!({"instanceId":p.provider,"model":p.model})
        }
        _ => thread["modelSelection"].clone(),
    }
}

/// The main chat while the engine still lists it. One that was archived or deleted is put away.
async fn listed(s: &App) -> Result<Option<String>> {
    let Some(id) = captain::load(&s.state).main else {
        return Ok(None);
    };
    // A chat that so far exists only on the phone gets its thread now.
    chat_sync::prepare_continuation(s, &id, None).await?;
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let live = shell["threads"]
        .as_array()
        .ok_or(Failure("invalid thread list"))?
        .iter()
        .any(|t| t["id"] == id.as_str() && t["archivedAt"].is_null());
    Ok(live.then_some(id))
}

async fn make(s: &App, sel: Selection) -> Result<Value> {
    let view = start_thread(
        s,
        Selection {
            title: Some(TITLE.into()),
            project: None,
            workspace: None,
            ..sel
        },
    )
    .await?;
    let id = view["id"].as_str().map(str::to_owned);
    captain::edit(&s.state, |b| {
        b.main = id;
        b.main_known = true;
    });
    Ok(view)
}

/// Whether the loop knows where to speak: a main chat, or the word of a window that there is none.
pub(super) fn known(state: &std::path::Path) -> bool {
    let book = captain::load(state);
    book.main.is_some() || book.main_known
}

/// The model a new main chat starts on: the one the person picked for it, else a signed-in
/// subscription. One that bills by use is never started on without their pick.
pub(super) fn first_model(
    catalog: &Value,
    picked: Option<&Picked>,
) -> std::result::Result<Selection, Silent> {
    if let Some(pick) = picked {
        speak::way(catalog, Some(pick.model()), picked, false)?;
        let mut sel = Selection::default();
        pick.clone().choose(&mut sel);
        return Ok(sel);
    }
    let rows = catalog["providers"].as_array().into_iter().flatten();
    let ready: Vec<&Value> = rows.filter(|p| picker::can_run(p)).collect();
    if ready.iter().any(|p| p["subscription"] == true) {
        Ok(Selection {
            subscription_only: true,
            ..Default::default()
        })
    } else if ready.is_empty() {
        Err(Silent::SignedOut)
    } else if ready.iter().any(|p| picker::undecided(p)) {
        Err(Silent::Undecided)
    } else {
        Err(Silent::PickModel)
    }
}

/// The main chat to write into, made when there is none. None while a window may still have an
/// earlier choice to hand over, or no model may write.
pub(super) async fn ensure(s: &App) -> Result<Option<String>> {
    let _one = OPENING.lock().await;
    if let Some(id) = listed(s).await? {
        return Ok(Some(id));
    }
    if !captain::load(&s.state).main_known {
        return Ok(None);
    }
    let known = catalog(&s.rpc().await?).await?;
    let picked = captain::load(&s.state).picked;
    match first_model(&known, picked.as_ref()) {
        Ok(model) => {
            let view = make(s, model).await?;
            Ok(view["id"].as_str().map(str::to_owned))
        }
        // What waits is told once there is a model for it.
        Err(why) => {
            s.briefing.conversation.set_mute(Some(why));
            Ok(None)
        }
    }
}

/// "Main chat" in the window: the one there is, else a new one on the model the person picked.
pub(in crate::desktop_chat) async fn open_main(s: &App, sel: Selection) -> Result<Value> {
    let _one = OPENING.lock().await;
    let mut view = match listed(s).await? {
        Some(id) => {
            let p = s.detail(&id).await?;
            thread(&p["thread"], &p)
        }
        None => {
            let picked = Picked::of(&sel);
            let view = make(s, sel).await?;
            if let Some(picked) = picked {
                pick(&s.state, picked);
            }
            view
        }
    };
    view["isMain"] = json!(true);
    Ok(view)
}

#[derive(Deserialize)]
pub(in crate::desktop_chat) struct Claim {
    #[serde(rename = "threadId")]
    thread: Option<String>,
}

/// `POST /v3/chat/main`: a window hands over the main chat it used to remember, or says it had
/// none. Only the first window counts; the answer is always the daemon's own.
pub(in crate::desktop_chat) async fn claim_main(
    State(s): State<App>,
    Json(input): Json<Claim>,
) -> Json<Value> {
    let choice = input
        .thread
        .filter(|id| valid_thread_id(id) && s.require_visible(id).is_ok());
    let main = captain::edit(&s.state, |b| {
        if !b.main_known {
            b.main_known = true;
            b.main = choice.or(b.main.take());
        }
        b.main.clone()
    });
    s.briefing.notify.notify_one();
    Json(json!({"threadId": main}))
}

/// A deleted chat takes the messages Arca wrote in it along.
pub(in crate::desktop_chat) fn forget(s: &Service, id: &str) {
    if is_main(&s.state, id) {
        captain::edit(&s.state, |b| {
            b.main = None;
            b.picked = None;
            b.open_turns.retain(|t| t.chat != id);
        });
    }
    if let Ok(mut store) = s.briefing.store.lock() {
        let _ = store.forget_chat(id);
    }
}

// --- How it shows ----------------------------------------------------------------------------

/// The messages Arca started here, oldest first. Unreadable reads as none: the chat still opens.
pub(in crate::desktop_chat) fn messages(s: &Service, id: &str) -> Vec<ArcaMessage> {
    s.briefing
        .store
        .lock()
        .ok()
        .and_then(|store| store.arca_messages(id).ok())
        .unwrap_or_default()
}

/// One of them in the shape of an engine message, for a passage the person marks in it.
pub(in crate::desktop_chat) fn own_message(s: &Service, thread: &str, id: &str) -> Option<Value> {
    let m = messages(s, thread).into_iter().find(|m| m.id == id)?;
    let at = schedule::iso_ms(m.created_at);
    Some(
        json!({"id":id,"threadId":thread,"role":"assistant","text":m.markdown,"createdAt":at,"updatedAt":at}),
    )
}

fn row(m: &ArcaMessage) -> Value {
    let at = schedule::iso_ms(m.created_at);
    json!({"id":m.id,"role":"assistant","markdown":m.markdown,"createdAt":at,"revision":at,"runId":null,
        "reasons":serde_json::from_str::<Vec<super::blocks::Reason>>(&m.reasons).unwrap_or_default()})
}

/// The main chat's view: Arca's own messages in their place, and offers as text instead of buttons.
pub(in crate::desktop_chat) fn show_main(s: &Service, id: &str, view: &mut Value) {
    if !is_main(&s.state, id) {
        return;
    }
    view["isMain"] = json!(true);
    let Some(rows) = view["messages"].as_array_mut() else {
        return;
    };
    for m in rows.iter_mut().filter(|m| m["role"] == "assistant") {
        if let Some(text) = m["markdown"].as_str() {
            m["markdown"] = json!(choices_as_text(text));
        }
    }
    let at = |m: &Value| m["createdAt"].as_str().and_then(schedule::parse_iso);
    for message in messages(s, id) {
        let place = rows
            .iter()
            .position(|m| at(m).is_some_and(|at| at > message.created_at))
            .unwrap_or(rows.len());
        rows.insert(place, row(&message));
    }
}

/// The sidebar row of the main chat. A message Arca started is its newest line, and counts as a
/// finished turn the person has not seen until they open the chat.
pub(in crate::desktop_chat) fn show_row(s: &Service, rows: &mut [Value]) {
    let Some(main) = captain::load(&s.state).main else {
        return;
    };
    let Some(row) = rows.iter_mut().find(|r| r["id"] == main.as_str()) else {
        return;
    };
    row["isMain"] = json!(true);
    let Some(newest) = messages(s, &main).pop() else {
        return;
    };
    let at = |v: &Value| v.as_str().and_then(schedule::parse_iso).unwrap_or(0);
    if turns::in_progress(row) || newest.created_at <= at(&row["latestRun"]["completedAt"]) {
        return;
    }
    let when = json!(schedule::iso_ms(newest.created_at));
    row["lastLine"] = json!(one_line(&newest.markdown, 160));
    // Opening the chat also moves these, so they never go back.
    for key in ["updatedAt", "lastActivity"] {
        if at(&row[key]) < newest.created_at {
            row[key] = when.clone();
        }
    }
    if row["lastVisitedAt"].is_null() {
        row["lastVisitedAt"] = row["createdAt"].clone();
    }
    row["empty"] = json!(false);
    row["latestRun"] = json!({"id":format!("arca:{}", newest.id),"status":"completed",
        "requestedAt":when,"startedAt":when,"completedAt":when});
}

/// A message in one line for a list or the notch: without the blocks it carries for a program, a
/// link as its words, and no marks for bold.
pub(in crate::desktop_chat) fn one_line(text: &str, max: usize) -> String {
    static LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"!?\[([^\]]*)\]\((?:[^()\n]|\([^()\n]*\))*\)")
            .expect("valid link pattern")
    });
    let text = choices_as_text(&visible(text));
    let text = LINK.replace_all(&text, "$1").replace("**", "");
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(max).collect()
}
