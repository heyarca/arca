//! The one-click "send these notes?" offer the notch shows when notes are ready.
//!
//! It adds no new way to send. Every send goes through `approve_now`, the card's own recorded and
//! idempotent path, and only with what the popup displayed: the popup posts the fingerprint of
//! what it showed, and a send whose destinations, subject or text changed since is not sent but
//! asked again. Nothing here ever guesses a recipient: only what the card would preselect counts.
use super::*;

/// Notes older than a day are not offered any more.
pub(in super::super) const FRESH_FOR: i64 = 24 * 3_600_000;
/// The one-line summary the popup shows.
const LINE: usize = 140;

/// How long one helper may hold the right to show the popup before it says it is on screen.
/// A helper that dies, or whose answer is lost, gives the right back by itself after this.
const LEASE_MS: i64 = 30_000;

/// Once per meeting, also across restarts: `shown_at` is written only after the popup is on
/// screen. Before that a short lease keeps a second helper from showing it too, and a lost
/// answer or a crash costs nothing: the lease runs out and the offer is still there.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Marker {
    #[serde(default)]
    shown_at: Option<i64>,
    #[serde(default)]
    lease_token: Option<String>,
    #[serde(default)]
    lease_until: Option<i64>,
}
impl Marker {
    fn leased(&self, at: i64) -> bool {
        self.lease_until.is_some_and(|until| until > at)
    }
}
/// The marker files are read and written under this lock, so two helpers cannot both win.
static MARKERS: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn marker_path(s: &Meetings, id: Uuid) -> PathBuf {
    s.folder(id).join("offer.json")
}
/// "Connect Gmail or Slack" is offered once, not under every meeting.
fn connect_path(s: &Meetings) -> PathBuf {
    s.dir.join("share-offer-connect.json")
}

/// The most characters the outgoing text may have, the notice about left-out topics included.
/// Slack takes 12 000 in a message; the rest is room for the bold subject line and the escaping.
/// The Mac card shows this very text (`text` of the share state), so nothing can drift.
pub(super) const SUMMARY_BUDGET: usize = 10_000;

/// The outgoing text: the one-line summary, then the promises (what people have to do come
/// first), the decisions, and every topic with its lines. Promise due dates are kept exactly as
/// recorded, a time of day included. If the topics do not fit the budget, whole topics are left
/// out from the first one that does not fit, and the text says so; a topic is never cut in the
/// middle. `None` when the summary, promises and decisions alone do not fit: nothing short of
/// cutting them would make it fit, so the person gets the card to look at it. Otherwise the text
/// and how many topics were left out. Built from these named parts only, so a field added to the
/// notes later does not leak into a message by default.
pub(super) fn summary(notes: &Notes, korean: bool) -> Option<(String, usize)> {
    let mut parts = vec![notes.tldr.trim().to_owned()];
    if !notes.promises.is_empty() {
        let head = if korean { "약속" } else { "Promises" };
        let lines: Vec<_> = notes
            .promises
            .iter()
            .map(|p| {
                let due = p.due.as_deref().unwrap_or_default();
                let fields = [p.who.as_str(), p.what.as_str(), due];
                format!(
                    "- {}",
                    fields
                        .into_iter()
                        .filter(|f| !f.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ")
                )
            })
            .collect();
        parts.push(format!("## {head}\n{}", lines.join("\n")));
    }
    if !notes.decisions.is_empty() {
        let head = if korean { "결정" } else { "What you agreed" };
        let lines: Vec<_> = notes.decisions.iter().map(|d| format!("- {d}")).collect();
        parts.push(format!("## {head}\n{}", lines.join("\n")));
    }
    let parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    let topics: Vec<String> = notes
        .topics
        .iter()
        .filter_map(|t| {
            let (title, body) = (t.title.trim(), t.body.trim());
            match (title.is_empty(), body.is_empty()) {
                (true, true) => None,
                (true, false) => Some(body.to_owned()),
                (false, true) => Some(format!("## {title}")),
                (false, false) => Some(format!("## {title}\n{body}")),
            }
        })
        .collect();
    // Room for the line that says something was left out, so adding it never breaks the budget.
    let notice = |n: usize| {
        if korean {
            format!("줄였어요: 주제 {n}개는 여기에 담지 못했어요.")
        } else if n == 1 {
            "Shortened: 1 topic is not included here.".to_owned()
        } else {
            format!("Shortened: {n} topics are not included here.")
        }
    };
    // Each part costs its length and the blank line that joins it.
    let used = |parts: &[String]| {
        parts.iter().map(|p| p.chars().count()).sum::<usize>() + 2 * parts.len().saturating_sub(1)
    };
    // The most topics that fit, as a prefix, with the notice counted when some are left out.
    for kept in (0..=topics.len()).rev() {
        let mut candidate = parts.clone();
        candidate.extend(topics[..kept].iter().cloned());
        let left_out = topics.len() - kept;
        if left_out > 0 {
            candidate.push(notice(left_out));
        }
        if used(&candidate) <= SUMMARY_BUDGET {
            return Some((candidate.join("\n\n"), left_out));
        }
    }
    // Not even the summary, promises and decisions fit.
    None
}

pub(super) struct Offer {
    accounts: Accounts,
    version: String,
    pub(super) source: Value,
    item_count: usize,
    id: Uuid,
    title: String,
    line: String,
    /// "send": certain destinations, one click. "choose": connected, but nothing is certain.
    /// "connect": nothing is connected yet. "card": too much for one click (see `why`).
    /// Only "send" ever sends from the popup.
    mode: &'static str,
    /// Why review must continue in the meeting card.
    why: Option<&'static str>,
    subject: String,
    text: String,
    emails: Vec<String>,
    /// The signed-in mailbox, labelled alongside the full address.
    me: Option<String>,
    /// What is not connected, and whether this account can connect it from the card.
    missing: Vec<&'static str>,
    can_connect: bool,
    /// Channel id, its name, and whether it is the person's own DM.
    slack: Option<(String, String, bool)>,
    choices: Option<Value>,
    fingerprint: String,
    /// Topics left out to fit the limit; the popup says so.
    left_out: usize,
    /// People on the calendar event that were not preselected (a late join, or a second event):
    /// they are for the card to add.
    suggested: usize,
}
impl Offer {
    pub(super) fn matches(
        &self,
        fingerprint: &str,
        subject: &str,
        text: &str,
        emails: &[String],
        slack: Option<&str>,
        accounts: &Accounts,
    ) -> bool {
        self.mode == "send"
            && self.fingerprint == fingerprint
            && self.subject == subject
            && self.text == text
            && self.emails == emails
            && self.slack.as_ref().map(|a| a.0.as_str()) == slack
            && &self.accounts == accounts
    }
    pub(super) fn current(&self, made: Option<&(String, usize)>, version: &str) -> bool {
        self.version == version && made.is_some_and(|(text, _)| &self.text == text)
    }
    fn json(&self) -> Value {
        json!({
            "id": self.id, "title": self.title, "summary": self.line, "mode": self.mode,
            "why": self.why,
            "emails": self.emails, "me": self.me, "missing": self.missing,
            "canConnect": self.can_connect,
            "slack": self.slack.as_ref().map(|(id, name, me)| json!({"id":id,"name":name,"me":me})),
            "choices": self.choices, "fingerprint": self.fingerprint, "leftOut": self.left_out,
            "suggested": self.suggested, "showAll": true, "text": self.text, "itemCount": self.item_count,
        })
    }
}
pub(super) enum Built {
    None(&'static str),
    Offer(Box<Offer>),
}

/// What the card would offer for this meeting right now, or why there is nothing to offer.
pub(super) async fn build(s: &MeetingsApp, id: Uuid) -> Result<Built> {
    let m = s.get(id)?;
    if m.is_swift_import() || m.phase != Phase::Complete || m.notes.is_none() {
        return Ok(Built::None("notes"));
    }
    if now() - m.created_at > FRESH_FOR {
        return Ok(Built::None("old"));
    }
    // The card's own read: default recipients, the saved Slack channel, what is connected.
    let state = state_json(s, id).await?;
    if !state["elsewhere"].is_null() {
        return Ok(Built::None("elsewhere"));
    }
    if !state["shared"].is_null() {
        return Ok(Built::None("shared"));
    }
    let Some(notes) = promises::effective_notes(s, &m)? else {
        return Ok(Built::None("notes"));
    };
    let korean = language::spoken_here(&s.prefs().unwrap_or_default()).first() == Some(&"ko");
    // The very text the card shows (`text` in the share state), made by the same function.
    let made = summary(&notes, korean);
    let (text, left_out) = made.clone().unwrap_or_default();
    if made.is_some() && text.trim().is_empty() {
        return Ok(Built::None("empty"));
    }
    let subject = match notes.title.trim() {
        "" if korean => "회의 녹음".to_owned(),
        "" => "Meeting recording".to_owned(),
        title => title.to_owned(),
    };
    // Someone who turned "send when I approve" off asked for two steps: the card has them.
    if state["autoSend"] != true {
        return Ok(Built::None("two-steps"));
    }
    let (gmail, slack_on) = (state["gmail"] == true, state["slack"] == true);
    let emails: Vec<String> = if gmail {
        state["recipients"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_owned))
            .collect()
    } else {
        vec![]
    };
    // A destination Slack no longer confirms is not certain.
    let targets = if slack_on {
        slack_targets(s).await.ok()
    } else {
        None
    };
    let slack = state["slackChannel"].as_str().and_then(|channel| {
        let targets = targets.as_ref().filter(|t| t.allows(channel))?;
        let me = targets.me.as_deref() == Some(channel);
        let name = targets
            .channels
            .iter()
            .find(|(id, _)| id == channel)
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        Some((channel.to_owned(), name, me))
    });
    let choices = targets.as_ref().filter(|_| slack.is_none()).map(|t| {
        let channels: Vec<_> = t
            .channels
            .iter()
            .map(|(id, name)| json!({"id":id,"name":name}))
            .collect();
        json!({"me": t.me, "channels": channels})
    });
    let can_connect = state["canConnect"] == true;
    let suggested = state["suggestion"]["emails"].as_array().map_or(0, Vec::len);
    let mut why = None;
    let mode = if !gmail && !slack_on {
        if !can_connect {
            return Ok(Built::None("nothing"));
        }
        "connect"
    } else if emails.is_empty() && slack.is_none() {
        "choose"
    } else if !valid_subject(&subject) {
        why = Some("title");
        "card"
    } else if made.is_none()
        || (slack.is_some() && slack_text(&subject, &text).chars().count() > SLACK_LIMIT)
    {
        // Even without the topics the notes do not fit one message: the person looks at it.
        why = Some("long");
        "card"
    } else if emails.len() > 4
        || emails.iter().any(|e| e.len() > 40 || !valid_email(e))
        || slack.as_ref().is_some_and(|(_, name, me)| {
            !me && (name.is_empty()
                || name.chars().count() > 24
                || name.chars().any(char::is_control))
        })
    {
        why = Some("many");
        "card"
    } else if suggested > 0 && gmail {
        // A late join or a second event: people the calendar suggests but nobody ticked. One click
        // would leave them out without the person seeing; the card lets them tick.
        why = Some("suggested");
        "card"
    } else {
        "send"
    };
    let missing: Vec<&'static str> = [(!gmail, "gmail"), (!slack_on, "slack")]
        .into_iter()
        .filter_map(|(absent, name)| absent.then_some(name))
        .collect();
    let me = if gmail { s.share.owner(s).await } else { None };
    let accounts = s.share.accounts(s).await;
    if state["accounts"] != json!(accounts)
        || targets
            .as_ref()
            .is_some_and(|t| Some(&t.account) != accounts.1.as_ref())
    {
        return Ok(Built::None("changed"));
    }
    let version = notes_version(&json!(notes));
    let source = state["recipientSource"].clone();
    let item_count = usize::from(!notes.tldr.trim().is_empty())
        + notes.promises.len()
        + notes.decisions.len()
        + notes
            .topics
            .iter()
            .filter(|t| !t.title.trim().is_empty() || !t.body.trim().is_empty())
            .count()
            .saturating_sub(left_out);
    let line = notes
        .tldr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let line = if line.chars().count() > LINE {
        format!(
            "{}…",
            line.chars().take(LINE).collect::<String>().trim_end()
        )
    } else {
        line.to_owned()
    };
    let mut sorted: Vec<_> = emails.iter().map(|e| e.to_lowercase()).collect();
    sorted.sort();
    // Everything a click would act on: the text, who gets it, and the connections it goes through
    // with who "me" is on each of them. Another Gmail or Slack account is another fingerprint.
    let identity = json!([
        id,
        subject,
        text,
        mode,
        sorted,
        slack,
        accounts,
        version,
        source,
        me.as_ref().map(|m| m.to_lowercase()),
    ]);
    let fingerprint = format!("{:x}", Sha256::digest(identity.to_string().as_bytes()));
    Ok(Built::Offer(Box::new(Offer {
        id,
        title: subject.clone(),
        line,
        mode,
        why,
        subject,
        text,
        emails,
        me,
        missing,
        can_connect,
        slack,
        choices,
        fingerprint,
        left_out,
        suggested,
        accounts,
        version,
        source,
        item_count,
    })))
}

fn none(reason: &str) -> Json<Value> {
    Json(json!({"offer": null, "reason": reason}))
}

fn read_marker(s: &Meetings, id: Uuid) -> Marker {
    super::super::read::<Marker>(&marker_path(s, id)).unwrap_or_default()
}

/// `GET /v3/meetings/{id}/offer`: the offer and a short lease on showing it, or null with the
/// reason. A meeting whose popup was already shown, or that anything has been shared for, is
/// never offered again. A lease held by another helper answers `leased`: not for good, ask later.
pub(in super::super) async fn read(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    read_at(&s, id, now()).await
}

pub(in super::super) fn blocked(s: &Meetings, id: Uuid, at: i64) -> Option<&'static str> {
    let marker = read_marker(s, id);
    if marker.shown_at.is_some() {
        Some("offered")
    } else if marker.leased(at) {
        Some("leased")
    } else {
        None
    }
}

/// `read` at a given moment, so a test can move the clock past a lease.
async fn read_at(s: &MeetingsApp, id: Uuid, at: i64) -> Result<Json<Value>> {
    if let Some(reason) = blocked(s, id, at) {
        return Ok(none(reason));
    }
    let offer = match build(s, id).await? {
        Built::None(reason) => return Ok(none(reason)),
        Built::Offer(offer) if offer.mode == "connect" && connect_path(s).exists() => {
            return Ok(none("connect-offered"));
        }
        Built::Offer(offer) => offer,
    };
    // The lease is taken under the marker lock, so two helpers cannot both get it.
    let _guard = MARKERS
        .lock()
        .map_err(|_| Failure("offer marker is busy"))?;
    if let Some(reason) = blocked(s, id, at) {
        return Ok(none(reason));
    }
    let token = Uuid::new_v4().to_string();
    write(
        &marker_path(s, id),
        &Marker {
            shown_at: None,
            lease_token: Some(token.clone()),
            lease_until: Some(at + LEASE_MS),
        },
    )?;
    Ok(Json(json!({"offer": offer.json(), "lease": token})))
}

#[derive(Deserialize)]
pub(in super::super) struct Shown {
    #[serde(default)]
    mode: String,
    /// The lease `read` handed out. Only its holder can say the popup is on screen.
    #[serde(default)]
    lease: String,
}
/// `POST /v3/meetings/{id}/offer/shown`: the popup is on screen. Writes the once-only mark, for
/// the holder of the lease only; any other caller is told `ok: false` and takes its card down.
pub(in super::super) async fn shown(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<Shown>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    s.get(id)?;
    let _guard = MARKERS
        .lock()
        .map_err(|_| Failure("offer marker is busy"))?;
    let marker = read_marker(&s, id);
    if marker.lease_token.as_deref() != Some(body.lease.as_str()) || body.lease.is_empty() {
        return Ok(Json(json!({"ok": false})));
    }
    if marker.shown_at.is_none() {
        let at = now();
        if !marker.leased(at) {
            return Ok(Json(json!({"ok": false})));
        }
        write(
            &marker_path(&s, id),
            &Marker {
                shown_at: Some(at),
                lease_token: marker.lease_token,
                lease_until: None,
            },
        )?;
    }
    if body.mode == "connect" && !connect_path(&s).exists() {
        write(
            &connect_path(&s),
            &Marker {
                shown_at: Some(now()),
                ..Default::default()
            },
        )?;
    }
    Ok(Json(json!({"ok": true})))
}

/// `GET /v3/meetings/{id}/offer/status`: how the send went so far. Read only, never sends.
pub(in super::super) async fn status(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    report(&s, id, true).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) struct SendBody {
    fingerprint: String,
    /// Legacy helpers can only open the card for a retry.
    #[serde(default)]
    retry: bool,
}

/// What the card would show after this send: each destination and how it went.
async fn report(s: &MeetingsApp, id: Uuid, already: bool) -> Result<Json<Value>> {
    let shared = load(s, id)?.ok_or(Failure("meeting was not shared"))?;
    let targets = if shared.slack.is_some() {
        slack_targets(s)
            .await
            .ok()
            .filter(|t| shared.accounts.as_ref().and_then(|a| a.1.as_ref()) == Some(&t.account))
    } else {
        None
    };
    let list: Vec<(&str, &Delivery)> = shared
        .emails
        .iter()
        .map(|d| ("email", d))
        .chain(shared.slack.iter().map(|d| ("slack", d)))
        .collect();
    let deliveries: Vec<Value> = list
        .iter()
        .map(|(kind, d)| {
            let state = if d.delivered() {
                "sent"
            } else if d.unknown() {
                "unknown"
            } else if d.in_flight() {
                "sending"
            } else if d.failed() {
                "failed"
            } else {
                "waiting"
            };
            let me = *kind == "slack" && targets.as_ref().is_some_and(|t| t.me.as_deref() == Some(&d.to));
            let name = targets
                .as_ref()
                .and_then(|t| t.channels.iter().find(|(c, _)| *c == d.to))
                .map_or(d.to.clone(), |(_, name)| name.clone());
            json!({"kind":kind,"to":d.to,"label":if *kind == "slack" {name} else {d.to.clone()},"me":me,"state":state})
        })
        .collect();
    // Another window's click is still on its way: the caller asks again in a moment.
    let outcome = if list.iter().any(|(_, d)| d.in_flight()) {
        "sending"
    } else if list.iter().any(|(_, d)| d.unknown()) {
        "unknown"
    } else if !list.is_empty() && list.iter().all(|(_, d)| d.delivered()) {
        "sent"
    } else if list.iter().any(|(_, d)| d.delivered()) {
        "partial"
    } else {
        "failed"
    };
    Ok(Json(json!({
        "outcome":outcome,"already":already,"deliveries":deliveries,
        "reason":list.iter().any(|(_,d)|d.error.as_deref()==Some(ACCOUNT_CHANGED)).then_some("account"),
    })))
}

/// The answer to a click whose view is out of date: the offer as it is now, to ask again, or the
/// card when it is no longer a one-click send.
async fn changed(s: &MeetingsApp, id: Uuid) -> Result<Json<Value>> {
    Ok(Json(match build(s, id).await? {
        Built::Offer(offer) if offer.mode == "send" => {
            json!({"outcome":"changed","offer":offer.json()})
        }
        _ => json!({"outcome":"card","reason":"changed"}),
    }))
}

/// `POST /v3/meetings/{id}/offer/send`: sends what the popup displayed, once.
pub(in super::super) async fn send(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<SendBody>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    if body.retry {
        return Ok(Json(json!({"outcome":"card","reason":"retry"})));
    }
    if let Err(reason) = idle_capture(&s).await {
        return Ok(Json(json!({"outcome":"refused","reason":reason})));
    }
    let offer = match build(&s, id).await? {
        Built::Offer(offer) => offer,
        // Another click, the card or another window got there first.
        Built::None("shared") => return report(&s, id, true).await,
        Built::None(reason) => return Ok(Json(json!({"outcome":"refused","reason":reason}))),
    };
    if offer.mode != "send" {
        return Ok(Json(
            json!({"outcome":"refused","reason":"no certain destination"}),
        ));
    }
    if offer.fingerprint != body.fingerprint {
        return Ok(Json(json!({"outcome":"changed","offer":offer.json()})));
    }
    let approval = Approval {
        accounts: offer.accounts.clone(),
        notes_version: offer.version.clone(),
        subject: offer.subject.clone(),
        summary: offer.text.clone(),
        recipients: offer.emails.clone(),
        slack_channel: offer.slack.as_ref().map(|(id, _, _)| id.clone()),
        send: true,
        resend_unknown: false,
        reapprove_legacy: false,
        attachment: None,
    };
    // Keep the first send on its own task: a window that goes away
    // mid-send must not cut the send off halfway.
    let task = s.clone();
    let fingerprint = body.fingerprint.clone();
    let sent =
        tokio::spawn(
            async move { approve_now(&task, id, approval, Mode::First { fingerprint }).await },
        )
        .await
        .map_err(|_| Failure("the send could not be completed"))?;
    match sent {
        Ok(Sent::Done(_)) => report(&s, id, false).await,
        Ok(Sent::Already) => report(&s, id, true).await,
        Ok(Sent::Changed(reason @ ("recording" | "unavailable"))) => {
            Ok(Json(json!({"outcome":"refused","reason":reason})))
        }
        Ok(Sent::Changed("account")) => Ok(Json(json!({"outcome":"card","reason":"account"}))),
        Ok(Sent::Changed(_)) => changed(&s, id).await,
        // The claim is written before anything leaves, so a record means "look at what it says",
        // and no record means nothing was sent.
        Err(_) if load(&s, id).ok().flatten().is_some() => report(&s, id, false).await,
        Err(_) => Ok(Json(json!({"outcome":"failed","deliveries":[]}))),
    }
}

#[derive(Deserialize)]
pub(in super::super) struct Channel {
    channel: String,
}
/// `POST /v3/meetings/{id}/offer/slack`: the one-time choice of a default Slack channel (the
/// existing setting), so later meetings are a single click. Only a destination Slack confirms.
pub(in super::super) async fn slack(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<Channel>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    let allowed = valid_channel(&body.channel)
        && slack_targets(&s)
            .await
            .is_ok_and(|targets| targets.allows(&body.channel));
    if !allowed {
        return Err(Failure("invalid Slack channel"));
    }
    {
        let _worker = s.worker.lock().await;
        let mut settings = load_settings(&s)?;
        settings.slack_channel = Some(body.channel);
        write(&settings_path(&s), &settings)?;
    }
    Ok(match build(&s, id).await? {
        Built::None(reason) => none(reason),
        Built::Offer(offer) => Json(json!({"offer": offer.json()})),
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Fake, complete, event};
    use super::super::{Rule, Settings, settings_path};
    use super::*;
    use crate::desktop_chat::meetings::tests::{service_as, service_with};
    use tempfile::tempdir;

    fn offer_of(reply: Json<Value>) -> Value {
        reply.0["offer"].clone()
    }
    async fn get(s: &MeetingsApp, id: Uuid) -> Json<Value> {
        read(State(s.clone()), Path(id), None).await.unwrap()
    }
    async fn click(s: &MeetingsApp, id: Uuid, fingerprint: &str, retry: bool) -> Value {
        send(
            State(s.clone()),
            Path(id),
            None,
            Json(SendBody {
                fingerprint: fingerprint.into(),
                retry,
            }),
        )
        .await
        .unwrap()
        .0
    }
    // Exercise a legacy payload, including its original list of failed targets.
    async fn click_retry(s: &MeetingsApp, id: Uuid, shown: &Value) -> Value {
        let to: Vec<_> = shown["deliveries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["state"] == "failed")
            .map(|d| &d["to"])
            .collect();
        let payload = json!({"fingerprint":"","retry":true,"to":to,"receipt":shown["receipt"]});
        send(
            State(s.clone()),
            Path(id),
            None,
            Json(serde_json::from_value(payload).unwrap()),
        )
        .await
        .unwrap()
        .0
    }
    /// What the helper does with a lease: say the popup is on screen.
    async fn mark(s: &MeetingsApp, id: Uuid, lease: &str) -> Value {
        shown(
            State(s.clone()),
            Path(id),
            None,
            Json(Shown {
                mode: "send".into(),
                lease: lease.into(),
            }),
        )
        .await
        .unwrap()
        .0
    }
    fn sends(fake: &Fake) -> Vec<String> {
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(slug, args)| {
                format!(
                    "{slug}:{}",
                    args["recipient_email"]
                        .as_str()
                        .or(args["channel"].as_str())
                        .unwrap_or_default()
                )
            })
            .collect()
    }
    fn default_channel(s: &MeetingsApp, channel: &str) {
        write(
            &settings_path(s),
            &Settings {
                auto_send: true,
                recipients: Rule::Attendees,
                slack_channel: Some(channel.into()),
            },
        )
        .unwrap();
    }
    /// A meeting that ended at the one calendar event, so its attendees are preselected.
    fn with_event(s: &MeetingsApp) -> Meeting {
        let mut m = complete(s);
        m.created_at = now();
        m.duration_ms = 3_000_000;
        m.recording_window = Some(arca_audio::RecordingWindow {
            started_at_ms: m.created_at - 3_000_000,
            ended_at_ms: m.created_at,
        });
        s.save(&m).unwrap();
        m
    }
    fn fake_with_guest(guest: &str, m: &Meeting) -> Fake {
        let end = m.created_at;
        Fake {
            events: vec![event(end - 3_000_000, end, &[guest])],
            ..Default::default()
        }
    }

    #[test]
    fn the_text_is_the_one_the_card_builds() {
        // The same notes and the same expected text are in meeting-share.test.tsx.
        let notes = Notes {
            writer_model: None,
            title: "Review".into(),
            tldr: "  Release this week.  ".into(),
            writer_model: None,
            topics: vec![],
            decisions: vec!["We decided to ship.".into()],
            promises: vec![
                Promise {
                    who: "Mina".into(),
                    what: "Send report".into(),
                    beneficiary: None,
                    due: Some("2026-12-04".into()),
                    due_segment: None,
                    segment: 0,
                    receipt: None,
                    proposed_owner: None,
                    voice_promisor: None,
                    voice_name: None,
                },
                Promise {
                    who: "Alex".into(),
                    what: "Book room".into(),
                    beneficiary: None,
                    due: None,
                    due_segment: None,
                    segment: 0,
                    receipt: None,
                    proposed_owner: None,
                    voice_promisor: None,
                    voice_name: None,
                },
            ],
        };
        assert_eq!(
            summary(&notes, false),
            Some((
                "Release this week.\n\n## Promises\n- Mina · Send report · 2026-12-04\n- Alex · Book room\n\n## What you agreed\n- We decided to ship.".to_owned(),
                0
            ))
        );
        assert_eq!(
            summary(&notes, true).unwrap().0,
            "Release this week.\n\n## 약속\n- Mina · Send report · 2026-12-04\n- Alex · Book room\n\n## 결정\n- We decided to ship."
        );
    }

    #[tokio::test]
    async fn outgoing_notes_do_not_name_the_guessed_owner_of_an_open_question() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut m = complete(&s);
        let item = &mut m.notes.as_mut().unwrap().promises[0];
        item.who = "Speaker 1".into();
        item.proposed_owner = Some("Dana Lee".into());
        crate::desktop_chat::meetings::notes::persist(&s, &mut m).unwrap();
        let notes = promises::effective_notes(&s, &m).unwrap().unwrap();
        assert!(notes.promises[0].who.is_empty());
        let outgoing = summary(&notes, false).unwrap().0;
        assert!(outgoing.contains(&notes.promises[0].what));
        assert!(!outgoing.contains("Dana Lee") && !outgoing.contains("Speaker 1"));
    }

    fn topic(title: &str, body: &str) -> Topic {
        Topic {
            title: title.into(),
            body: body.into(),
        }
    }

    #[test]
    fn the_topics_carry_the_substance_when_there_are_no_decisions() {
        // Same notes and same expected text as meeting-share.test.tsx.
        let notes = Notes {
            writer_model: None,
            title: "Review".into(),
            tldr: "One sentence.".into(),
            writer_model: None,
            topics: vec![
                topic("Pricing", "- Keep the free plan\n- Revisit in March"),
                topic("Hiring", "  Two roles open.  "),
            ],
            decisions: vec![],
            promises: vec![Promise {
                who: "Mina".into(),
                what: "Send report".into(),
                beneficiary: None,
                due: None,
                due_segment: None,
                segment: 0,
                receipt: None,
                proposed_owner: None,
                voice_promisor: None,
                voice_name: None,
            }],
        };
        assert_eq!(
            summary(&notes, false),
            Some((
                "One sentence.\n\n## Promises\n- Mina · Send report\n\n## Pricing\n- Keep the free plan\n- Revisit in March\n\n## Hiring\nTwo roles open.".to_owned(),
                0
            ))
        );
    }

    #[test]
    fn long_topics_are_left_out_whole_and_the_text_says_so() {
        let line = "x".repeat(99);
        let long = |n: usize| vec![line.as_str(); n].join("\n"); // 100 chars a line
        // Each topic is about 4 000 characters: two fit in the budget, the third does not.
        let notes = Notes {
            writer_model: None,
            title: "Review".into(),
            tldr: "Short.".into(),
            writer_model: None,
            topics: vec![
                topic("A", &long(40)),
                topic("B", &long(40)),
                topic("C", &long(40)),
                topic("D", "tiny"),
            ],
            decisions: vec![],
            promises: vec![],
        };
        let (text, left_out) = summary(&notes, false).unwrap();
        assert_eq!(left_out, 2, "C does not fit, so D after it is left out too");
        assert!(text.chars().count() <= SUMMARY_BUDGET);
        assert!(text.contains("## A\n") && text.contains("## B\n"));
        assert!(!text.contains("## C") && !text.contains("tiny"));
        assert!(text.ends_with("Shortened: 2 topics are not included here."));
        // Whole topics only: B's last line is complete.
        assert!(text.contains(&format!("{line}\n\n")));
        assert!(
            summary(&notes, true)
                .unwrap()
                .0
                .ends_with("줄였어요: 주제 2개는 여기에 담지 못했어요.")
        );
        // Everything fits: nothing is said.
        let few = Notes {
            topics: vec![topic("A", &long(40))],
            ..notes
        };
        assert_eq!(summary(&few, false).unwrap().1, 0);
        assert!(!summary(&few, false).unwrap().0.contains("Shortened"));
    }

    #[tokio::test]
    async fn idle_status_check_does_not_refuse_a_send_or_skip_a_destination() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        default_channel(&s, "C0TEAM");
        let m = complete(&s);
        let offer = fresh(&s, m.id).await;
        // Queue the actual status read first on the FIFO mutex, then the click, then
        // release. No timing assumption about how long the session scan takes.
        let slot = s.capture.lock().await;
        let (status, result, ()) = tokio::join!(
            biased;
            capture::command(State(s.clone()), Path("status".into()), Json(Choice::default())),
            click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false),
            async { drop(slot) },
        );
        assert_eq!(status.unwrap().0["phase"], "idle");
        assert_eq!(result["outcome"], "sent");
        assert_eq!(
            sends(&fake),
            [
                "GMAIL_SEND_EMAIL:owner@example.com",
                "SLACK_SEND_MESSAGE:C0TEAM"
            ]
        );
    }

    #[tokio::test]
    async fn busy_capture_slot_at_commit_and_dispatch_waits_for_idle() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let offer = fresh(&s, m.id).await;
        let a = card_approval(
            &s,
            m.id,
            offer["text"].as_str().unwrap(),
            &["owner@example.com"],
        );
        let fingerprint = offer["fingerprint"].as_str().unwrap().to_owned();
        let slot = s.capture.lock().await;
        let (sent, ()) = tokio::join!(
            biased;
            approve_now(&s, m.id, a, Mode::First { fingerprint }),
            async { drop(slot) },
        );
        assert!(matches!(sent, Ok(Sent::Done(_))));
        let slot = s.capture.lock().await;
        let (result, ()) = tokio::join!(
            biased;
            fake.execute_for("SLACK-0", "SLACK", "SLACK_SEND_MESSAGE", json!({"channel":"C0TEAM"}), Some(&s)),
            async { drop(slot) },
        );
        result.unwrap();
        assert_eq!(
            sends(&fake),
            [
                "GMAIL_SEND_EMAIL:owner@example.com",
                "SLACK_SEND_MESSAGE:C0TEAM"
            ]
        );
    }

    #[tokio::test]
    async fn recording_that_wins_the_slot_before_dispatch_sends_nothing() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let mut slot = s.capture.lock().await;
        let (result, ()) = tokio::join!(
            biased;
            fake.execute_for("GMAIL-0", "GMAIL", "GMAIL_SEND_EMAIL", json!({}), Some(&s)),
            async move { *slot = Some(capture::Active::occupying(Uuid::new_v4())); },
        );
        assert!(result.is_err());
        assert!(sends(&fake).is_empty());
    }

    #[tokio::test]
    async fn unavailable_capture_slot_cannot_authorize_a_send() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let offer = fresh(&s, m.id).await;
        let _slot = s.capture.lock().await;
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false),
        )
        .await
        .unwrap();
        assert_eq!(result["outcome"], "refused");
        assert_eq!(result["reason"], "unavailable");
        assert!(sends(&fake).is_empty());
        assert!(load(&s, m.id).unwrap().is_none());
    }

    #[tokio::test]
    async fn recording_owns_the_notch_before_the_send_request() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let offer = fresh(&s, m.id).await;
        *s.capture.lock().await = Some(capture::Active::occupying(Uuid::new_v4()));
        let result = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(result["outcome"], "refused");
        assert!(load(&s, m.id).unwrap().is_none());
        assert!(sends(&fake).is_empty());
    }

    #[tokio::test]
    async fn recording_after_the_claim_stops_the_provider_call() {
        let dir = tempdir().unwrap();
        let original = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = complete(&original);
        let fake = Arc::new(Fake {
            dispatch_claim: Some(original.folder(m.id).join("share.json")),
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let app = Arc::downgrade(&s);
        *fake.before_dispatch.lock().unwrap() = Some(Box::new(move || {
            *app.upgrade().unwrap().capture.try_lock().unwrap() =
                Some(capture::Active::occupying(Uuid::new_v4()));
        }));
        let offer = fresh(&s, m.id).await;
        let result = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(result["outcome"], "failed");
        assert!(sends(&fake).is_empty());
    }

    #[tokio::test]
    async fn recording_during_cloud_verification_stops_the_send_post() {
        use super::super::tests::{Calls, cloud_server};
        let dir = tempdir().unwrap();
        let calls = Calls::default();
        let base = cloud_server(calls.clone(), Arc::new(true.into())).await;
        let at_claim = Arc::new(std::sync::OnceLock::<(std::sync::Weak<Meetings>, Uuid)>::new());
        let app = at_claim.clone();
        let cloud = Cloud::new(
            &base,
            "user-a",
            "profile",
            Box::new(move || {
                // The final account verification reads the device sign-in after the claim.
                if let Some((service, id)) = app.get() {
                    let s = service.upgrade().unwrap();
                    if load(&s, *id)
                        .unwrap()
                        .is_some_and(|sh| sh.emails.iter().any(Delivery::in_flight))
                    {
                        *s.capture.try_lock().unwrap() =
                            Some(capture::Active::occupying(Uuid::new_v4()));
                    }
                }
                Some("fixture".into())
            }),
        );
        let s = service_with(dir.path(), Share::new(Arc::new(cloud)));
        *s.share.owner.lock().unwrap() = Some((Some("ca_g".into()), "me@example.org".into()));
        let m = complete(&s);
        at_claim.set((Arc::downgrade(&s), m.id)).unwrap();
        let offer = fresh(&s, m.id).await;
        assert_eq!(offer["mode"], "send");
        let result = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert!(s.capture.try_lock().unwrap().is_some());
        assert!(
            !calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.0 == "tool:GMAIL_SEND_EMAIL")
        );
        assert_eq!(result["outcome"], "failed");
    }

    #[tokio::test]
    async fn expired_shown_is_refused_but_a_confirmed_token_can_be_replayed() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = complete(&s);
        let first = read_at(&s, m.id, now() - LEASE_MS).await.unwrap().0;
        assert_eq!(
            mark(&s, m.id, first["lease"].as_str().unwrap()).await["ok"],
            false
        );
        let second = get(&s, m.id).await.0;
        let lease = second["lease"].as_str().unwrap();
        assert_eq!(mark(&s, m.id, lease).await["ok"], true);
        assert_eq!(mark(&s, m.id, lease).await["ok"], true);
    }

    #[tokio::test]
    async fn escaped_slack_text_including_title_must_fit_before_offering_send() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut m = complete(&s);
        m.notes.as_mut().unwrap().tldr = "&".repeat(2400);
        s.save(&m).unwrap();
        assert_eq!(fresh(&s, m.id).await["mode"], "send", "mail alone fits");
        default_channel(&s, "C0TEAM");
        assert_eq!(fresh(&s, m.id).await["mode"], "card");
    }

    #[tokio::test]
    async fn invalid_subject_goes_to_the_card() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut m = complete(&s);
        for title in ["a\r\nb".to_string(), "x".repeat(301)] {
            m.notes.as_mut().unwrap().title = title;
            s.save(&m).unwrap();
            assert_eq!(fresh(&s, m.id).await["mode"], "card");
        }
    }

    #[tokio::test]
    async fn legacy_reapproval_identifies_the_slack_workspace() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = complete(&s);
        let mut old = legacy_file()["shared"].clone();
        old["slack"] = json!(Delivery::new("C0TEAM".into()));
        write(&s.folder(m.id).join("share.json"), &old).unwrap();
        assert_eq!(state_json(&s, m.id).await.unwrap()["slackTeam"], "Juniper");
    }

    #[tokio::test]
    async fn one_click_sends_once_even_when_clicked_twice() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        default_channel(&s, "C0TEAM");
        let m = complete(&s);
        let offer = offer_of(get(&s, m.id).await);
        assert_eq!(offer["mode"], "send");
        assert_eq!(offer["emails"], json!(["owner@example.com"]));
        assert_eq!(
            offer["slack"],
            json!({"id":"C0TEAM","name":"team","me":false})
        );
        let print = offer["fingerprint"].as_str().unwrap().to_owned();
        // A double click, and a second window clicking at the same moment.
        let (a, b) = tokio::join!(
            click(&s, m.id, &print, false),
            click(&s, m.id, &print, false)
        );
        let mut seen = [a["already"] == true, b["already"] == true];
        seen.sort();
        assert_eq!(seen, [false, true], "one send, one that found it done");
        assert_eq!(a["outcome"], "sent");
        assert_eq!(b["outcome"], "sent");
        assert_eq!(
            sends(&fake),
            [
                "GMAIL_SEND_EMAIL:owner@example.com",
                "SLACK_SEND_MESSAGE:C0TEAM"
            ]
        );
        // Later clicks, a restart and the card's approval do not send it again either.
        click(&s, m.id, &print, false).await;
        let reopened = service_with(dir.path(), Share::new(fake.clone()));
        let again = click(&reopened, m.id, &print, false).await;
        assert_eq!(again["already"], true);
        assert_eq!(sends(&fake).len(), 2);
        // What went out is exactly what the card would have sent.
        let body = fake.calls.lock().unwrap()[1].1["markdown_text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(body.starts_with("**Review**\n\nRelease this week.\n\n## Promises"));
    }

    #[tokio::test]
    async fn calendar_changes_never_add_an_unapproved_address() {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = with_event(&s0);
        let s = service_with(
            dir.path(),
            Share::new(Arc::new(fake_with_guest("old@example.com", &m))),
        );
        let offer = fresh(&s, m.id).await;
        let card = card_approval(
            &s,
            m.id,
            offer["text"].as_str().unwrap(),
            &["old@example.com"],
        );
        let new = Arc::new(fake_with_guest("new@example.com", &m));
        let s = service_with(dir.path(), Share::new(new.clone()));
        let reply = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "changed");
        assert!(sends(&new).is_empty());
        assert!(matches!(
            approve_now(&s, m.id, card, Mode::Card).await,
            Ok(Sent::Done(_))
        ));
        assert_eq!(sends(&new), ["GMAIL_SEND_EMAIL:old@example.com"]);
    }

    #[tokio::test]
    async fn changed_destinations_or_text_ask_again_and_send_nothing() {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = with_event(&s0);
        let fake = Arc::new(fake_with_guest("guest@example.com", &m));
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let shown = offer_of(get(&s, m.id).await);
        assert_eq!(
            shown["emails"],
            json!(["owner@example.com", "guest@example.com"])
        );
        // The person sets "just me" after the popup was drawn.
        write(
            &settings_path(&s),
            &Settings {
                auto_send: true,
                recipients: Rule::Me,
                slack_channel: None,
            },
        )
        .unwrap();
        let reply = click(&s, m.id, shown["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "changed");
        assert_eq!(reply["offer"]["emails"], json!(["owner@example.com"]));
        assert!(sends(&fake).is_empty(), "nothing leaves on a stale view");
        // Clicking what is shown now sends to exactly that.
        click(
            &s,
            m.id,
            reply["offer"]["fingerprint"].as_str().unwrap(),
            false,
        )
        .await;
        assert_eq!(sends(&fake), ["GMAIL_SEND_EMAIL:owner@example.com"]);
        // Edited notes change the text, which is part of what was shown.
        let other_dir = tempdir().unwrap();
        let other = service_with(other_dir.path(), Share::new(Arc::new(Fake::default())));
        let n = complete(&other);
        let first = offer_of(get(&other, n.id).await);
        let mut edited = other.get(n.id).unwrap();
        edited.notes.as_mut().unwrap().tldr = "Something else.".into();
        other.save(&edited).unwrap();
        let changed = click(&other, n.id, first["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(changed["outcome"], "changed");
    }

    #[tokio::test]
    async fn suggested_attendees_are_never_preselected_and_without_a_certain_destination_it_is_no_send()
     {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = with_event(&s0);
        // Two overlapping events: only a suggestion, so only the owner is certain.
        let end = m.created_at;
        let fake = Arc::new(Fake {
            events: vec![
                event(end - 3_000_000, end, &["a@example.com"]),
                event(end - 2_000_000, end + 1_000_000, &["b@example.com"]),
            ],
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(fake.clone()));
        assert_eq!(
            offer_of(get(&s, m.id).await)["emails"],
            json!(["owner@example.com"])
        );
        // Slack only, with no default channel yet: the button is not a send button.
        let slack_only = Arc::new(Fake {
            only: Some(&["SLACK"]),
            ..Default::default()
        });
        let t = tempdir().unwrap();
        let s = service_with(t.path(), Share::new(slack_only.clone()));
        let n = complete(&s);
        let offer = offer_of(get(&s, n.id).await);
        assert_eq!(offer["mode"], "choose");
        assert_eq!(
            offer["choices"]["channels"],
            json!([{"id":"C0TEAM","name":"team"}])
        );
        let refused = click(&s, n.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(refused["outcome"], "refused");
        assert!(sends(&slack_only).is_empty());
        // The one-time channel choice makes it a send, here and for the next meeting.
        let chosen = offer_of(
            slack(
                State(s.clone()),
                Path(n.id),
                None,
                Json(Channel {
                    channel: "C0TEAM".into(),
                }),
            )
            .await
            .unwrap(),
        );
        assert_eq!(chosen["mode"], "send");
        assert_eq!(chosen["slack"]["name"], "team");
        assert_eq!(offer_of(get(&s, complete(&s).id).await)["mode"], "send");
        // A channel Slack does not confirm is refused, not saved.
        for bad in ["C0LEFT", "C0NOFLAG", "x;y"] {
            assert!(
                slack(
                    State(s.clone()),
                    Path(n.id),
                    None,
                    Json(Channel {
                        channel: bad.into()
                    })
                )
                .await
                .is_err()
            );
        }
        // Nothing connected: no popup at all for a local profile; connecting is on the card.
        let none_dir = tempdir().unwrap();
        let s = service_with(
            none_dir.path(),
            Share::new(Arc::new(Fake {
                only: Some(&[]),
                ..Default::default()
            })),
        );
        let k = complete(&s);
        assert_eq!(get(&s, k.id).await.0["reason"], "nothing");
        // "Send when I approve" off means two steps: the popup only leads to the card.
        let plain_dir = tempdir().unwrap();
        let s = service_with(plain_dir.path(), Share::new(Arc::new(Fake::default())));
        write(
            &settings_path(&s),
            &Settings {
                auto_send: false,
                recipients: Rule::Attendees,
                slack_channel: None,
            },
        )
        .unwrap();
        let q = complete(&s);
        assert_eq!(get(&s, q.id).await.0["reason"], "two-steps");
        let reply = click(&s, q.id, "x", false).await;
        assert_eq!(reply["outcome"], "refused");
    }

    #[tokio::test]
    async fn a_partial_failure_retries_only_what_failed_and_an_unknown_one_never() {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = with_event(&s0);
        let fake = Arc::new(fake_with_guest("bad@example.com", &m));
        fake.fail.lock().unwrap().push("bad@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let offer = offer_of(get(&s, m.id).await);
        let reply = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "partial");
        let states: Vec<_> = reply["deliveries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (d["to"].as_str().unwrap(), d["state"].as_str().unwrap()))
            .collect();
        assert_eq!(
            states,
            [("owner@example.com", "sent"), ("bad@example.com", "failed")]
        );
        fake.fail.lock().unwrap().clear();
        let before = sends(&fake).len();
        let retried = click_retry(&s, m.id, &reply).await;
        assert_eq!(retried["outcome"], "card");
        assert_eq!(sends(&fake).len(), before);
        let approval = card_approval(
            &s,
            m.id,
            &load(&s, m.id).unwrap().unwrap().summary,
            &["bad@example.com"],
        );
        let _ = approve(State(s.clone()), Path(m.id), Json(approval))
            .await
            .unwrap();
        assert_eq!(
            &sends(&fake)[before..],
            ["GMAIL_SEND_EMAIL:bad@example.com"]
        );
        click_retry(&s, m.id, &reply).await;
        assert_eq!(sends(&fake).len(), before + 1);

        // Cut off after the request may have left: unknown, never sent again from here.
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        fake.lost.lock().unwrap().push("owner@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let offer = offer_of(get(&s, m.id).await);
        let reply = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "unknown");
        fake.lost.lock().unwrap().clear();
        let again = click_retry(&s, m.id, &reply).await;
        assert_eq!(again["outcome"], "card");
        assert_eq!(sends(&fake).len(), 1, "one attempt, never repeated");
        assert_eq!(fresh(&s, m.id).await["none"], "shared");
    }

    #[tokio::test]
    async fn shown_once_across_restart_and_no_offer_when_old_shared_or_not_ready() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let first = get(&s, m.id).await.0;
        assert!(!first["offer"].is_null());
        let lease = first["lease"].as_str().unwrap().to_owned();
        assert_eq!(mark(&s, m.id, &lease).await["ok"], true);
        assert_eq!(mark(&s, m.id, &lease).await["ok"], true);
        assert_eq!(get(&s, m.id).await.0["reason"], "offered");
        let reopened = service_with(dir.path(), Share::new(fake.clone()));
        assert_eq!(get(&reopened, m.id).await.0["reason"], "offered");
        // Older than the 12 hours, a transcript without notes, an import, and a send from the card.
        let mut old = complete(&s);
        old.created_at = now() - FRESH_FOR - 1;
        s.save(&old).unwrap();
        assert_eq!(get(&s, old.id).await.0["reason"], "old");
        let mut raw = complete(&s);
        raw.phase = Phase::TranscriptReady;
        s.save(&raw).unwrap();
        assert_eq!(get(&s, raw.id).await.0["reason"], "notes");
        let mut failed = complete(&s);
        failed.phase = Phase::Failed;
        failed.notes = None;
        s.save(&failed).unwrap();
        assert_eq!(get(&s, failed.id).await.0["reason"], "notes");
        let carded = complete(&s);
        let _ = approve(
            State(s.clone()),
            Path(carded.id),
            Json(Approval {
                accounts: (Some("GMAIL-0".into()), Some("SLACK-0".into())),
                notes_version: notes_version(&json!(carded.notes)),
                subject: "Review".into(),
                summary: "Ship it.".into(),
                recipients: vec!["owner@example.com".into()],
                slack_channel: None,
                send: true,
                resend_unknown: false,
                reapprove_legacy: false,
                attachment: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(get(&s, carded.id).await.0["reason"], "shared");
        // The popup, clicked after the card sent, finds it done and sends nothing more.
        let before = sends(&fake).len();
        let reply = click(&s, carded.id, "x", false).await;
        assert_eq!(reply["already"], true);
        assert_eq!(sends(&fake).len(), before);
        // A phone request never reaches it.
        assert!(
            read(
                State(s.clone()),
                Path(m.id),
                Some(Extension(super::super::super::super::idle::FromPhone))
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn connecting_is_offered_once_and_only_to_an_account_that_can() {
        let none_connected = || {
            Share::new(Arc::new(Fake {
                only: Some(&[]),
                ..Default::default()
            }))
        };
        let dir = tempdir().unwrap();
        let s = service_as(dir.path(), none_connected(), "account");
        let first = complete(&s);
        let given = get(&s, first.id).await.0;
        let offer = given["offer"].clone();
        assert_eq!(offer["mode"], "connect");
        // The card is where connecting happens: this is not a send.
        let reply = click(&s, first.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "refused");
        let lease = given["lease"].as_str().unwrap().to_owned();
        let _ = shown(
            State(s.clone()),
            Path(first.id),
            None,
            Json(Shown {
                mode: "connect".into(),
                lease,
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            get(&s, complete(&s).id).await.0["reason"],
            "connect-offered"
        );
        // The same after a restart.
        let reopened = service_as(dir.path(), none_connected(), "account");
        assert_eq!(
            get(&reopened, complete(&reopened).id).await.0["reason"],
            "connect-offered"
        );
    }

    fn legacy_file() -> Value {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/meeting-share/legacy.json"
        )))
        .unwrap()
    }

    #[tokio::test]
    async fn legacy_card_requires_fresh_approval_and_skips_already_delivered_mail() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let old = &legacy_file()["shared"];
        write(&s.folder(m.id).join("share.json"), old).unwrap();
        let state = state_json(&s, m.id).await.unwrap();
        let mut args = json!({
            "accounts":state["accounts"],"notesVersion":state["notesVersion"],
            "subject":old["subject"],"summary":old["summary"],"send":true,
            "recipients":["SENT@example.org","retry@example.org","waiting@example.org"]
        });
        let run = |value: Value| {
            approve(
                State(s.clone()),
                Path(m.id),
                Json(serde_json::from_value(value).unwrap()),
            )
        };
        assert!(run(args.clone()).await.is_err());
        assert!(sends(&fake).is_empty());
        args["reapproveLegacy"] = json!(true);
        let mut different = args.clone();
        different["recipients"] = json!(["stranger@example.org"]);
        assert!(run(different).await.is_err());
        let mut changed = args.clone();
        changed["accounts"][0] = json!("gmail-B");
        assert!(run(changed).await.is_err());
        assert!(sends(&fake).is_empty());
        let receipt = run(args.clone()).await.unwrap().0;
        assert_eq!(state["gmailAddress"], "owner@example.com");
        assert_eq!(receipt["accounts"], state["accounts"]);
        assert_eq!(receipt["emails"][0]["sentAt"], 45);
        let reopened = state_json(&s, m.id).await.unwrap();
        assert_eq!(reopened["shared"]["legacyAttachment"], old["attachment"]);
        assert!(reopened["shared"]["emails"][0].get("attachment").is_none());
        assert_eq!(
            reopened["shared"]["emails"][1].get("attachment"),
            Some(&Value::Null)
        );
        assert_eq!(
            sends(&fake),
            [
                "GMAIL_SEND_EMAIL:retry@example.org",
                "GMAIL_SEND_EMAIL:waiting@example.org"
            ]
        );
        assert!(run(args).await.is_err());
        assert_eq!(sends(&fake).len(), 2);
    }

    #[tokio::test]
    async fn legacy_pdf_does_not_invent_a_per_address_choice() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = complete(&s);
        write(&s.folder(m.id).join("share.json"), &legacy_file()["shared"]).unwrap();
        let old = state_json(&s, m.id).await.unwrap();
        assert_eq!(old["shared"]["attachment"]["name"], "old-plan.pdf");
        assert!(old["shared"]["emails"][0].get("attachment").is_none());
    }

    #[tokio::test]
    async fn legacy_dm_is_preserved_but_not_selected_until_slack_confirms_it() {
        let dir = tempdir().unwrap();
        let s = service_with(
            dir.path(),
            Share::new(Arc::new(Fake {
                no_slack_id: true,
                ..Default::default()
            })),
        );
        let m = complete(&s);
        let settings = &legacy_file()["settings"];
        write(&settings_path(&s), settings).unwrap();
        let before = std::fs::read(settings_path(&s)).unwrap();
        assert!(state_json(&s, m.id).await.unwrap()["slackChannel"].is_null());
        assert!(fresh(&s, m.id).await["slack"].is_null());
        assert_eq!(std::fs::read(settings_path(&s)).unwrap(), before);
        let mut next = load_settings(&s).unwrap();
        next.auto_send = false;
        let _ = set_settings(State(s.clone()), Json(next.clone()))
            .await
            .unwrap();
        assert_eq!(
            load_settings(&s).unwrap().slack_channel.as_deref(),
            Some("U0SELF")
        );
        next.slack_channel = Some("U0STRANGER".into());
        assert!(set_settings(State(s.clone()), Json(next)).await.is_err());
        let restored = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        assert_eq!(
            state_json(&restored, m.id).await.unwrap()["slackChannel"],
            "U0SELF"
        );
    }

    #[tokio::test]
    async fn review_preview_matches_the_entire_outgoing_body() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let mut m = complete(&s);
        let notes = m.notes.as_mut().unwrap();
        notes.topics.push(topic("Budget", "Private price"));
        s.save(&m).unwrap();
        let offer = fresh(&s, m.id).await;
        assert_eq!(offer["text"], state_json(&s, m.id).await.unwrap()["text"]);
        assert!(offer["text"].as_str().unwrap().contains("Private price"));
        assert_eq!(offer["itemCount"], 4);
    }

    #[tokio::test]
    async fn review_after_pending_save_a_switched_account_cannot_send() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = complete(&s);
        let fake = Arc::new(Fake {
            switch_after_claim: Some(s.folder(m.id).join("share.json")),
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let offer = fresh(&s, m.id).await;
        let reply = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert!(sends(&fake).is_empty());
        assert_eq!(reply["outcome"], "failed");
        assert_eq!(reply["reason"], "account");
    }

    #[tokio::test]
    async fn review_card_retry_cannot_switch_accounts() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        fake.fail.lock().unwrap().push("guest@example.com".into());
        let approval = || Json(card_approval(&s, m.id, "Body", &["guest@example.com"]));
        let _ = approve(State(s.clone()), Path(m.id), approval())
            .await
            .unwrap();
        fake.switch.store(1, std::sync::atomic::Ordering::SeqCst);
        assert!(
            approve(State(s.clone()), Path(m.id), approval())
                .await
                .is_err()
        );
        assert_eq!(sends(&fake).len(), 1);
    }

    #[tokio::test]
    async fn review_no_slack_identity_never_uses_a_gmail_match() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake {
            no_slack_id: true,
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let offer = fresh(&s, m.id).await;
        assert!(offer["choices"]["me"].is_null());
        let mut a = card_approval(&s, m.id, "Body", &[]);
        a.slack_channel = Some("U0SELF".into());
        let _ = approve(State(s.clone()), Path(m.id), Json(a)).await;
        assert!(sends(&fake).is_empty());
    }

    #[tokio::test]
    async fn review_worker_compares_due_body_and_recipient_settings_at_commit() {
        for edit in ["due", "text", "recipients", "calendar", "recording"] {
            let dir = tempdir().unwrap();
            let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
            let m = with_event(&s0);
            let fake = Arc::new(fake_with_guest("guest@example.com", &m));
            let s = service_with(dir.path(), Share::new(fake.clone()));
            let offer = fresh(&s, m.id).await;
            let a = card_approval(
                &s,
                m.id,
                state_json(&s, m.id).await.unwrap()["text"]
                    .as_str()
                    .unwrap(),
                &["owner@example.com", "guest@example.com"],
            );
            let fingerprint = offer["fingerprint"].as_str().unwrap().to_string();
            let (ready, wait) = tokio::sync::oneshot::channel();
            let (resume, paused) = tokio::sync::oneshot::channel();
            *fake.calendar_gate.lock().unwrap() = Some((ready, paused));
            let task = s.clone();
            let send = tokio::spawn(async move {
                approve_now(&task, m.id, a, Mode::First { fingerprint }).await
            });
            wait.await.unwrap();
            {
                let _worker = s.worker.try_lock().unwrap();
                let mut edited = s.get(m.id).unwrap();
                let notes = edited.notes.as_mut().unwrap();
                match edit {
                    "recording" => {
                        *s.capture.try_lock().unwrap() =
                            Some(capture::Active::occupying(Uuid::new_v4()))
                    }
                    "due" => notes.promises[0].due = Some("2027-01-01".into()),
                    "text" => notes.tldr = "New body".into(),
                    "calendar" => write(
                        &s.chat.state.join("calendar-choices.json"),
                        &json!({"MACCALENDAR":{"id":null,"generation":Uuid::new_v4()}}),
                    )
                    .unwrap(),
                    _ => write(
                        &settings_path(&s),
                        &Settings {
                            recipients: Rule::Me,
                            ..Default::default()
                        },
                    )
                    .unwrap(),
                }
                s.save(&edited).unwrap();
            }
            resume.send(()).unwrap();
            assert!(
                matches!(send.await.unwrap(), Ok(Sent::Changed(_))),
                "{edit}"
            );
            assert!(load(&s, m.id).unwrap().is_none());
            assert!(sends(&fake).is_empty());
        }
    }

    #[tokio::test]
    async fn review_another_windows_failed_record_is_read_only() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let offer = fresh(&s, m.id).await;
        fake.fail.lock().unwrap().push("other@example.com".into());
        let _ = approve(
            State(s.clone()),
            Path(m.id),
            Json(card_approval(&s, m.id, "Private B", &["other@example.com"])),
        )
        .await
        .unwrap();
        let reply = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["already"], true);
        fake.fail.lock().unwrap().clear();
        assert_eq!(click_retry(&s, m.id, &reply).await["outcome"], "card");
        assert_eq!(sends(&fake).len(), 1);
    }

    #[tokio::test]
    async fn review_public_mailboxes_never_hide_a_recipient() {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = with_event(&s0);
        let fake = Fake {
            address: Some("owner@gmail.com"),
            events: vec![event(
                m.created_at - 3_000_000,
                m.created_at,
                &["first@gmail.com", "other@gmail.com"],
            )],
            ..Default::default()
        };
        let s = service_with(dir.path(), Share::new(Arc::new(fake)));
        let offer = fresh(&s, m.id).await;
        assert_eq!(offer["emails"].as_array().unwrap().len(), 3);
        assert_eq!(offer["showAll"], true);
    }

    #[tokio::test]
    async fn review_unshown_candidates_and_large_legacy_requests_use_real_routes() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut old = complete(&s);
        old.created_at -= 120000;
        s.save(&old).unwrap();
        for _ in 0..4 {
            let m = complete(&s);
            write(
                &marker_path(&s, m.id),
                &Marker {
                    shown_at: Some(now()),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        let router = super::super::super::router(s.chat.clone()).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v3/meetings", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = reqwest::Client::new();
        let rows: Vec<Value> = client
            .get(format!("{base}/recent?offers=true"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let to: Vec<_> = (0..25)
            .map(|i| format!("{}{}@example.org", "x".repeat(170), i))
            .collect();
        let answer = client
            .post(format!("{base}/{}/offer/send", old.id))
            .json(&json!({"retry":true,"fingerprint":"","to":to}))
            .send()
            .await
            .unwrap();
        assert_eq!(
            (rows.len(), rows[0]["id"].clone(), answer.status().as_u16()),
            (1, json!(old.id), 200)
        );
        assert_eq!(answer.json::<Value>().await.unwrap()["outcome"], "card");
    }

    // ---- Review round: one test per finding, each written so it fails on b013afaa2. ----

    /// The offer as it is now, without taking the lease (a second `get` would find it leased).
    async fn fresh(s: &MeetingsApp, id: Uuid) -> Value {
        match build(s, id).await.unwrap() {
            Built::Offer(offer) => offer.json(),
            Built::None(reason) => json!({"none": reason}),
        }
    }
    fn card_approval(s: &MeetingsApp, id: Uuid, summary: &str, to: &[&str]) -> Approval {
        Approval {
            accounts: (Some("GMAIL-0".into()), Some("SLACK-0".into())),
            notes_version: notes_version(&json!(
                promises::effective_notes(s, &s.get(id).unwrap()).unwrap()
            )),
            subject: "Review".into(),
            summary: summary.into(),
            recipients: to.iter().map(|t| t.to_string()).collect(),
            slack_channel: None,
            send: true,
            resend_unknown: false,
            reapprove_legacy: false,
            attachment: None,
        }
    }

    // 1. Edited text after something went out is refused, never sent to a new person.
    #[tokio::test]
    async fn edited_text_after_a_send_is_refused_and_never_goes_to_a_new_recipient() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let _ = approve(
            State(s.clone()),
            Path(m.id),
            Json(card_approval(&s, m.id, "Original text", &["a@example.com"])),
        )
        .await
        .unwrap();
        let refused = approve(
            State(s.clone()),
            Path(m.id),
            Json(card_approval(
                &s,
                m.id,
                "Edited text",
                &["a@example.com", "b@example.com"],
            )),
        )
        .await
        .unwrap_err();
        assert_eq!(refused.0, crate::desktop_chat::SHARE_CHANGED);
        assert_eq!(sends(&fake), ["GMAIL_SEND_EMAIL:a@example.com"]);
        let record = load(&s, m.id).unwrap().unwrap();
        assert_eq!(record.summary, "Original text");
        assert_eq!(record.emails.len(), 1, "nobody was added to the record");
        // The same text to a new person is still fine, and goes out as what was already sent.
        let _ = approve(
            State(s.clone()),
            Path(m.id),
            Json(card_approval(
                &s,
                m.id,
                "Original text",
                &["a@example.com", "b@example.com"],
            )),
        )
        .await
        .unwrap();
        assert_eq!(
            sends(&fake),
            [
                "GMAIL_SEND_EMAIL:a@example.com",
                "GMAIL_SEND_EMAIL:b@example.com"
            ]
        );
        assert!(
            fake.calls.lock().unwrap()[1].1["body"]
                .as_str()
                .unwrap()
                .contains("Original text")
        );
    }

    // Legacy retries are refused, even for an exact match.
    #[tokio::test]
    async fn legacy_retry_always_opens_the_card_even_for_the_exact_failure_record() {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = with_event(&s0);
        let fake = Arc::new(fake_with_guest("bad@example.com", &m));
        fake.fail.lock().unwrap().push("bad@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let offer = fresh(&s, m.id).await;
        let shown = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(shown["outcome"], "partial");
        fake.fail.lock().unwrap().clear();
        let before = sends(&fake).len();
        // A version that is not the one on record: nothing goes out.
        let mut stale = shown.clone();
        stale["receipt"] = json!("0000");
        assert_eq!(click_retry(&s, m.id, &stale).await["outcome"], "card");
        // A destination that was delivered, named as if it had failed.
        let mut wrong = shown.clone();
        wrong["deliveries"][0]["state"] = json!("failed");
        assert_eq!(click_retry(&s, m.id, &wrong).await["outcome"], "card");
        assert_eq!(sends(&fake).len(), before);
        // Someone added on the card after the popup displayed its failure, never tried yet: the
        // record is another version, so the old click sends nothing, not even to the failed one.
        let _ = approve(
            State(s.clone()),
            Path(m.id),
            Json(Approval {
                send: false,
                ..card_approval(
                    &s,
                    m.id,
                    &load(&s, m.id).unwrap().unwrap().summary,
                    &["owner@example.com", "bad@example.com", "later@example.com"],
                )
            }),
        )
        .await
        .unwrap();
        assert_eq!(click_retry(&s, m.id, &shown).await["outcome"], "card");
        assert_eq!(sends(&fake).len(), before);
        // On the new version a destination that was never tried is not a failure to retry.
        let now_on_record = status(State(s.clone()), Path(m.id), None).await.unwrap().0;
        let mut greedy = now_on_record.clone();
        greedy["deliveries"] = json!([
            {"to":"bad@example.com","state":"failed"},
            {"to":"later@example.com","state":"failed"}
        ]);
        assert_eq!(click_retry(&s, m.id, &greedy).await["outcome"], "card");
        assert_eq!(sends(&fake).len(), before);
        assert_eq!(
            click_retry(&s, m.id, &now_on_record).await["outcome"],
            "card"
        );
        assert_eq!(sends(&fake).len(), before);
    }

    #[tokio::test]
    async fn a_send_that_had_a_pdf_is_never_retried_from_the_popup() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        fake.fail.lock().unwrap().push("x@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let _ = approve(
            State(s.clone()),
            Path(m.id),
            Json(Approval {
                attachment: Some(AttachmentInput {
                    name: "notes".into(),
                    notes_version: notes_version(&json!(m.notes)),
                    data: STANDARD.encode(b"%PDF-1.4 test"),
                }),
                ..card_approval(&s, m.id, "Text", &["x@example.com"])
            }),
        )
        .await
        .unwrap();
        fake.fail.lock().unwrap().clear();
        let before = sends(&fake).len();
        let shown = status(State(s.clone()), Path(m.id), None).await.unwrap().0;
        let reply = click_retry(&s, m.id, &shown).await;
        assert_eq!(reply["outcome"], "card");
        assert_eq!(reply["reason"], "retry");
        assert_eq!(
            sends(&fake).len(),
            before,
            "the card attaches the PDF again"
        );
    }

    // 3. Another Gmail or Slack account is another offer, and a send never goes through it.
    #[tokio::test]
    async fn switching_the_gmail_account_changes_who_me_is_and_what_a_click_may_do() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let first = fresh(&s, m.id).await;
        assert_eq!(first["me"], "owner@example.com");
        assert_eq!(first["emails"], json!(["owner@example.com"]));
        fake.switch.store(1, std::sync::atomic::Ordering::SeqCst);
        let second = fresh(&s, m.id).await;
        assert_eq!(second["me"], "other@example.com", "not the cached address");
        assert_eq!(second["emails"], json!(["other@example.com"]));
        assert_ne!(first["fingerprint"], second["fingerprint"]);
        // The click on the old view is not sent through the new account.
        let reply = click(&s, m.id, first["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "changed");
        assert!(sends(&fake).is_empty());
    }

    #[tokio::test]
    async fn a_retry_never_goes_through_another_account_than_the_first_send() {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = with_event(&s0);
        let fake = Arc::new(fake_with_guest("bad@example.com", &m));
        fake.fail.lock().unwrap().push("bad@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let offer = fresh(&s, m.id).await;
        let shown = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(shown["outcome"], "partial");
        fake.fail.lock().unwrap().clear();
        fake.switch.store(2, std::sync::atomic::Ordering::SeqCst);
        let before = sends(&fake).len();
        let reply = click_retry(&s, m.id, &shown).await;
        assert_eq!(reply["outcome"], "card");
        assert_eq!(reply["reason"], "retry");
        assert_eq!(sends(&fake).len(), before);
    }

    // 4. Notes edited while the click waits for the sending lock: nothing old goes out.
    #[tokio::test]
    async fn notes_edited_while_the_click_waits_for_the_lock_are_not_sent_as_they_were() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let offer = fresh(&s, m.id).await;
        let print = offer["fingerprint"].as_str().unwrap().to_owned();
        let (ready, wait) = tokio::sync::oneshot::channel();
        let (resume, paused) = tokio::sync::oneshot::channel();
        *fake.calendar_gate.lock().unwrap() = Some((ready, paused));
        let held = s.share.lock.lock().await;
        let click_task = {
            let s = s.clone();
            tokio::spawn(async move { click(&s, m.id, &print, false).await })
        };
        wait.await.unwrap();
        resume.send(()).unwrap();
        let mut edited = s.get(m.id).unwrap();
        edited.notes.as_mut().unwrap().tldr = "Edited while waiting.".into();
        s.save(&edited).unwrap();
        drop(held);
        let reply = click_task.await.unwrap();
        assert_eq!(reply["outcome"], "changed");
        assert!(sends(&fake).is_empty(), "the old text never left");
        assert!(load(&s, m.id).unwrap().is_none(), "no claim was written");
    }

    // 5. A late join only suggests; everyone outside the person's domain is shown before the click.
    #[tokio::test]
    async fn a_late_join_is_a_suggestion_that_opens_the_card_not_a_preselected_guest() {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut m = with_event(&s0);
        let end = m.created_at;
        m.recording_window = Some(arca_audio::RecordingWindow {
            started_at_ms: end - 600_000,
            ended_at_ms: end,
        });
        s0.save(&m).unwrap();
        let fake = Arc::new(Fake {
            events: vec![event(end - 3_000_000, end, &["guest@example.com"])],
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let offer = fresh(&s, m.id).await;
        assert_eq!(offer["emails"], json!(["owner@example.com"]));
        assert_eq!(offer["mode"], "card");
        assert_eq!(offer["why"], "suggested");
        let reply = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "refused");
        assert!(sends(&fake).is_empty());
    }

    #[tokio::test]
    async fn guests_outside_the_own_domain_are_all_shown_and_more_than_25_open_the_card() {
        let dir = tempdir().unwrap();
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = with_event(&s0);
        let end = m.created_at;
        let outside = Arc::new(Fake {
            events: vec![event(end - 3_000_000, end, &["guest@other.example.org"])],
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(outside));
        let offer = fresh(&s, m.id).await;
        assert_eq!(offer["mode"], "send");
        assert_eq!(
            offer["showAll"], true,
            "no hidden +N when someone is outside"
        );
        let inside = Arc::new(fake_with_guest("guest@example.com", &m));
        let s = service_with(dir.path(), Share::new(inside));
        assert_eq!(fresh(&s, m.id).await["showAll"], true);
        let many: Vec<String> = (0..26).map(|i| format!("p{i}@example.com")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let crowd = Arc::new(Fake {
            events: vec![event(end - 3_000_000, end, &refs)],
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(crowd.clone()));
        let offer = fresh(&s, m.id).await;
        assert_eq!(offer["mode"], "card");
        assert_eq!(offer["why"], "many");
        let reply = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "refused");
        assert!(sends(&crowd).is_empty());
    }

    // 8. Showing is leased, and only a helper that really showed it uses the offer up.
    #[tokio::test]
    async fn a_lost_answer_does_not_use_up_the_offer_and_two_helpers_do_not_both_show_it() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = complete(&s);
        let t0 = now();
        let first = read_at(&s, m.id, t0).await.unwrap().0;
        let lease = first["lease"].as_str().unwrap().to_owned();
        assert!(!first["offer"].is_null());
        assert_eq!(
            read_at(&s, m.id, t0 + 1_000).await.unwrap().0["reason"],
            "leased"
        );
        // The answer to the first helper was lost (or it died): the lease runs out by itself.
        let second = read_at(&s, m.id, t0 + LEASE_MS + 1).await.unwrap().0;
        assert!(!second["offer"].is_null(), "not used up");
        let renewed = second["lease"].as_str().unwrap().to_owned();
        assert_ne!(lease, renewed);
        // The first helper, late, cannot say it showed it; the holder can, once.
        assert_eq!(mark(&s, m.id, &lease).await["ok"], false);
        assert_eq!(mark(&s, m.id, &renewed).await["ok"], true);
        assert_eq!(
            read_at(&s, m.id, t0 + 10 * LEASE_MS).await.unwrap().0["reason"],
            "offered"
        );
        // Two helpers asking at the same moment: exactly one gets it.
        let n = complete(&s);
        let (a, b) = tokio::join!(read_at(&s, n.id, t0), read_at(&s, n.id, t0));
        let got = [a.unwrap().0, b.unwrap().0]
            .iter()
            .filter(|r| !r["offer"].is_null())
            .count();
        assert_eq!(got, 1);
    }

    // 9. Only the last day is offered.
    #[tokio::test]
    async fn a_meeting_older_than_a_day_gets_no_offer_and_one_inside_the_day_does() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut day_old = complete(&s);
        day_old.created_at = now() - 23 * 3_600_000;
        s.save(&day_old).unwrap();
        assert!(!fresh(&s, day_old.id).await["id"].is_null());
        let mut older = complete(&s);
        older.created_at = now() - 25 * 3_600_000;
        s.save(&older).unwrap();
        assert_eq!(fresh(&s, older.id).await["none"], "old");
    }

    // 10. One body, built here, hard cap including the notice, timed due dates kept.
    #[tokio::test]
    async fn the_card_and_the_popup_get_the_same_capped_text_and_a_text_that_cannot_fit_opens_the_card()
     {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut m = complete(&s);
        {
            let notes = m.notes.as_mut().unwrap();
            notes.topics = vec![topic("Pricing", "- Keep the free plan")];
            notes.promises[0].due = Some("2026-12-04 15:00".into());
        }
        s.save(&m).unwrap();
        let offer = fresh(&s, m.id).await;
        assert_eq!(offer["mode"], "send");
        let card = state(State(s.clone()), Path(m.id)).await.unwrap().0;
        let text = card["text"].as_str().unwrap();
        assert!(
            text.contains("Mina · Send report · 2026-12-04 15:00"),
            "{text}"
        );
        assert!(text.contains("## Pricing\n- Keep the free plan"));
        // What the popup sends is the card's text, byte for byte.
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
        let sent = fake.calls.lock().unwrap()[0].1["body"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(sent.contains("2026-12-04 15:00"));
        // Promises and decisions alone over the cap: nothing short of cutting them fits.
        let mut huge = complete(&s);
        {
            let notes = huge.notes.as_mut().unwrap();
            notes.decisions = (0..400)
                .map(|i| format!("Decision number {i} {}", "x".repeat(30)))
                .collect();
        }
        s.save(&huge).unwrap();
        let offer = fresh(&s, huge.id).await;
        assert_eq!(offer["mode"], "card");
        assert_eq!(offer["why"], "long");
        let reply = click(&s, huge.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "refused");
        assert!(sends(&fake).len() == 1, "only the first meeting was sent");
        assert!(state(State(s.clone()), Path(huge.id)).await.unwrap().0["text"].is_null());
    }

    #[test]
    fn the_cap_counts_the_notice_and_the_text_is_built_from_named_parts_only() {
        let line = "y".repeat(99);
        let long = vec![line.as_str(); 40].join("\n");
        let notes = Notes {
            writer_model: None,
            title: "T".into(),
            tldr: "S".into(),
            writer_model: None,
            topics: (0..6).map(|i| topic(&format!("T{i}"), &long)).collect(),
            decisions: vec![],
            promises: vec![],
        };
        for korean in [false, true] {
            let (text, left) = summary(&notes, korean).unwrap();
            assert!(left > 0);
            assert!(
                text.chars().count() <= SUMMARY_BUDGET,
                "{}",
                text.chars().count()
            );
        }
    }

    // 13. A 2xx the server did not confirm is unknown, never delivered.
    #[tokio::test]
    async fn an_unreadable_or_unconfirmed_answer_is_unknown_and_never_sent_again() {
        use axum::routing::{get, post};
        let answers = Arc::new(std::sync::Mutex::new(String::from("garbage")));
        let sends_seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let app = {
            let (a, n) = (answers.clone(), sends_seen.clone());
            axum::Router::new()
                .route(
                    "/connected_accounts",
                    get(|| async {
                        Json(json!({"items":[{"id":"ca1","toolkit":{"slug":"gmail"},"status":"ACTIVE"}]}))
                    }),
                )
                .route(
                    "/tools/execute/{slug}",
                    post(move |Path(slug): Path<String>| {
                        let (a, n) = (a.clone(), n.clone());
                        async move {
                            if slug == "GMAIL_GET_PROFILE" {
                                return json!({"successful":true,"data":{"response_data":{"emailAddress":"owner@example.com"}}}).to_string();
                            }
                            n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            a.lock().unwrap().clone()
                        }
                    }),
                )
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        for (body, outcome, sends_expected) in [
            ("garbage", "unknown", 1),
            ("{}", "unknown", 1),
            (
                r#"{"successful":false,"error":"upstream response lost"}"#,
                "unknown",
                1,
            ),
            (r#"{"successful":false}"#, "unknown", 1),
            (r#"{"successful":true,"data":{"id":"m1"}}"#, "sent", 1),
        ] {
            sends_seen.store(0, std::sync::atomic::Ordering::SeqCst);
            *answers.lock().unwrap() = body.into();
            let dir = tempdir().unwrap();
            let cloud = super::super::Cloud::new(
                &base,
                "account",
                &"0".repeat(64),
                Box::new(|| Some("token".into())),
            );
            let s = service_as(dir.path(), Share::new(Arc::new(cloud)), "account");
            write(
                &settings_path(&s),
                &Settings {
                    auto_send: true,
                    recipients: Rule::Me,
                    slack_channel: None,
                },
            )
            .unwrap();
            let m = complete(&s);
            let offer = fresh(&s, m.id).await;
            assert_eq!(offer["mode"], "send", "{body}");
            let reply = click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
            assert_eq!(reply["outcome"], outcome, "{body}");
            // A second click and a retry send nothing more, whatever the first answer was.
            click(&s, m.id, offer["fingerprint"].as_str().unwrap(), false).await;
            assert_eq!(
                sends_seen.load(std::sync::atomic::Ordering::SeqCst),
                sends_expected,
                "{body}"
            );
        }
    }

    // 15. Slack gets note text as plain text: no pings, no hidden links.
    #[test]
    fn slack_text_from_the_notes_cannot_ping_or_hide_a_link() {
        let text = slack_text(
            "Review @here",
            "Ask @channel and <!everyone> and <@U123> or <#C1|general>.\nSee [the plan](http://evil.example) or mail a@b.com & <https://x.example|label>.",
        );
        assert!(!text.contains("<!"), "{text}");
        assert!(!text.contains("<@"), "{text}");
        assert!(!text.contains("<#"), "{text}");
        assert!(!text.contains("<https"), "{text}");
        assert!(
            !text.contains("@channel") && !text.contains("@here"),
            "{text}"
        );
        assert!(
            text.contains("the plan (http://evil.example)"),
            "the address is shown, not hidden"
        );
        assert!(text.contains("a@b.com"), "an address stays an address");
        assert!(text.contains("&amp;"));
        assert!(text.starts_with("**Review @\u{200B}here**"));
    }

    /// The fake connections answer at once; a real send takes a moment. The proof shows "sending".
    async fn slow_send(
        state: State<MeetingsApp>,
        id: Path<Uuid>,
        phone: Option<Extension<super::super::super::super::idle::FromPhone>>,
        body: Json<SendBody>,
    ) -> Result<Json<Value>> {
        tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
        send(state, id, phone, body).await
    }

    /// Not a test: serves the real handlers over HTTP with the fake connections, so the notch
    /// helper can be clicked through on a machine with no accounts. Run by hand:
    /// `ARCA_PROOF_SCENARIO=both ARCA_PROOF_PORT=47123 cargo test -p arca-harnessd proof_server -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn proof_server() {
        use axum::routing::{get, post};
        let scenario = std::env::var("ARCA_PROOF_SCENARIO").unwrap_or_else(|_| "both".into());
        let port: u16 = std::env::var("ARCA_PROOF_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(47123);
        let dir = tempdir().unwrap();
        let guests: Vec<String> = match scenario.as_str() {
            "mail-many" => (1..=6).map(|i| format!("guest{i}@example.com")).collect(),
            "outside" => (1..=9)
                .map(|i| format!("guest{i}@other.example.org"))
                .collect(),
            _ => vec!["guest@example.com".to_owned()],
        };
        let only: Option<&'static [&'static str]> = match scenario.as_str() {
            "slack-only" | "choose" => Some(&["SLACK"]),
            "connect" => Some(&[]),
            _ => None,
        };
        let s0 = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut m = with_event(&s0);
        let refs: Vec<&str> = guests.iter().map(String::as_str).collect();
        let fake = Arc::new(Fake {
            events: vec![event(m.created_at - 3_000_000, m.created_at, &refs)],
            only,
            ..Default::default()
        });
        let owner = if scenario == "connect" {
            "account"
        } else {
            "local"
        };
        let s = service_as(dir.path(), Share::new(fake.clone()), owner);
        match scenario.as_str() {
            "partial" => fake.fail.lock().unwrap().push("guest@example.com".into()),
            "unknown" => fake.lost.lock().unwrap().push("guest@example.com".into()),
            "failed" => fake.fail.lock().unwrap().extend([
                "owner@example.com".to_owned(),
                "guest@example.com".to_owned(),
                "C0TEAM".to_owned(),
            ]),
            _ => {}
        }
        let channel = !matches!(
            scenario.as_str(),
            "choose" | "connect" | "mail-many" | "mail-only" | "outside"
        );
        write(
            &settings_path(&s),
            &Settings {
                auto_send: true,
                recipients: Rule::Attendees,
                slack_channel: channel.then(|| "C0TEAM".to_owned()),
            },
        )
        .unwrap();
        let n = m.notes.as_mut().unwrap();
        n.title = "Weekly planning".into();
        n.tldr = "The team agreed the launch plan and who owns each part.".into();
        n.topics = vec![Topic {
            title: "Launch".into(),
            body: "- Ship on Friday".into(),
        }];
        if scenario == "working" {
            m.phase = Phase::Writing;
            m.notes = None;
        }
        s.save(&m).unwrap();
        let heal = fake.clone();
        let flip = s.clone();
        let app = axum::Router::new()
            .route("/v3/meetings/recent", get(super::super::recent))
            .route(
                "/v3/meetings/capture/status",
                post(|| async { Json(json!({"phase":"idle","elapsedMs":0})) }),
            )
            .route("/v3/chat/threads", get(|| async { Json(json!([])) }))
            .route("/v3/chat/asks", get(|| async { Json(json!([])) }))
            .route("/v3/meetings/{id}/share", get(super::super::share::state))
            .route("/v3/meetings/{id}/offer", get(read))
            .route("/v3/meetings/{id}/offer/shown", post(shown))
            .route("/v3/meetings/{id}/offer/send", post(slow_send))
            .route("/v3/meetings/{id}/offer/status", get(status))
            .route("/v3/meetings/{id}/offer/slack", post(slack))
            .route(
                "/proof/heal",
                post(move || {
                    let heal = heal.clone();
                    async move {
                        heal.fail.lock().unwrap().clear();
                        Json(json!(true))
                    }
                }),
            )
            .route(
                "/proof/just-me",
                post(move || {
                    let flip = flip.clone();
                    async move {
                        write(
                            &settings_path(&flip),
                            &Settings {
                                auto_send: true,
                                recipients: Rule::Me,
                                slack_channel: Some("C0TEAM".into()),
                            },
                        )
                        .unwrap();
                        Json(json!(true))
                    }
                }),
            )
            .route(
                "/proof/state",
                get(move || {
                    let fake = fake.clone();
                    async move {
                        Json(json!(
                            fake.calls
                                .lock()
                                .unwrap()
                                .iter()
                                .map(|(slug, args)| format!(
                                    "{slug}:{}",
                                    args["recipient_email"]
                                        .as_str()
                                        .or(args["channel"].as_str())
                                        .unwrap_or_default()
                                ))
                                .collect::<Vec<_>>()
                        ))
                    }
                }),
            )
            .with_state(s);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .unwrap();
        println!("PROOF-READY {} {}", port, m.id);
        axum::serve(listener, app).await.unwrap();
    }
}
