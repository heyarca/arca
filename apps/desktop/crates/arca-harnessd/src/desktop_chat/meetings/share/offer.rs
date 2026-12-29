//! The one-click "send these notes?" offer the notch shows when notes are ready.
//!
//! It adds no new way to send. Every send goes through `approve_now`, the card's own recorded and
//! idempotent path, and only with what the popup displayed: the popup posts the fingerprint of
//! what it showed, and a send whose destinations, subject or text changed since is not sent but
//! asked again. Nothing here ever guesses a recipient: only what the card would preselect counts.
use super::*;

/// Notes older than this stop asking (the notch's own window for "approve to send").
const FRESH_FOR: i64 = 12 * 3_600_000;
/// The one-line summary the popup shows.
const LINE: usize = 140;

/// Written when the popup was really shown: once per meeting, also across restarts.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Marker {
    #[serde(default)]
    shown_at: Option<i64>,
}
fn marker_path(s: &Meetings, id: Uuid) -> PathBuf {
    s.folder(id).join("offer.json")
}
/// "Connect Gmail or Slack" is offered once, not under every meeting.
fn connect_path(s: &Meetings) -> PathBuf {
    s.dir.join("share-offer-connect.json")
}

/// The most characters the outgoing text may have. Slack takes 12 000 in a message; the rest is
/// room for the bold subject line above it. Email has no tighter limit (`MAX_SUMMARY` is 200 000).
/// The same number is `SUMMARY_BUDGET` in MeetingShare.tsx.
pub(super) const SUMMARY_BUDGET: usize = 10_000;

/// The text the card sends (`shareSummary` in MeetingShare.tsx), word for word: the one-line
/// summary, then the promises (what people have to do come first), the decisions, and every topic
/// with its lines. If the topics do not fit the budget, whole topics are left out from the first
/// one that does not fit, and the text says so; a topic is never cut in the middle. The second
/// value is how many topics were left out. The two builders are held together by the same
/// fixtures in both test suites.
pub(super) fn summary(notes: &Notes, korean: bool) -> (String, usize) {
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
    let mut parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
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
    let used = |parts: &[String]| parts.iter().map(|p| p.chars().count() + 2).sum::<usize>();
    let mut left_out = 0;
    for (i, topic) in topics.iter().enumerate() {
        let reserve = if i + 1 < topics.len() {
            notice(topics.len()).chars().count() + 2
        } else {
            0
        };
        if used(&parts) + topic.chars().count() + 2 + reserve > SUMMARY_BUDGET + 2 {
            left_out = topics.len() - i;
            break;
        }
        parts.push(topic.clone());
    }
    if left_out > 0 {
        parts.push(notice(left_out));
    }
    (parts.join("\n\n"), left_out)
}

struct Offer {
    id: Uuid,
    title: String,
    line: String,
    /// "send": certain destinations, one click. "choose": connected, but nothing is certain.
    /// "connect": nothing is connected yet. Only "send" ever sends from the popup.
    mode: &'static str,
    subject: String,
    text: String,
    emails: Vec<String>,
    /// The signed-in mailbox, so the popup can say "me" instead of an address.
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
}
impl Offer {
    fn json(&self) -> Value {
        json!({
            "id": self.id, "title": self.title, "summary": self.line, "mode": self.mode,
            "emails": self.emails, "me": self.me, "missing": self.missing,
            "canConnect": self.can_connect,
            "slack": self.slack.as_ref().map(|(id, name, me)| json!({"id":id,"name":name,"me":me})),
            "choices": self.choices, "fingerprint": self.fingerprint, "leftOut": self.left_out,
        })
    }
}
enum Built {
    None(&'static str),
    Offer(Box<Offer>),
}

/// What the card would offer for this meeting right now, or why there is nothing to offer.
async fn build(s: &MeetingsApp, id: Uuid) -> Result<Built> {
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
    let (text, left_out) = summary(&notes, korean);
    if text.trim().is_empty() {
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
    // Slack is read again for names. A destination Slack no longer confirms is not certain.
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
    let mode = if !gmail && !slack_on {
        if !can_connect {
            return Ok(Built::None("nothing"));
        }
        "connect"
    } else if emails.is_empty() && slack.is_none() {
        "choose"
    } else {
        "send"
    };
    let missing: Vec<&'static str> = [(!gmail, "gmail"), (!slack_on, "slack")]
        .into_iter()
        .filter_map(|(absent, name)| absent.then_some(name))
        .collect();
    let me = if gmail { s.share.owner(s).await } else { None };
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
    let identity = json!([
        id,
        subject,
        text,
        mode,
        sorted,
        slack.as_ref().map(|s| &s.0)
    ]);
    let fingerprint = format!("{:x}", Sha256::digest(identity.to_string().as_bytes()));
    Ok(Built::Offer(Box::new(Offer {
        id,
        title: subject.clone(),
        line,
        mode,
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
    })))
}

fn none(reason: &str) -> Json<Value> {
    Json(json!({"offer": null, "reason": reason}))
}

/// `GET /v3/meetings/{id}/offer`: the offer, or null with the reason. A meeting whose popup was
/// already shown, or that anything has been shared for, is never offered again.
pub(in super::super) async fn read(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    if read_marker(&s, id).shown_at.is_some() {
        return Ok(none("offered"));
    }
    Ok(match build(&s, id).await? {
        Built::None(reason) => none(reason),
        Built::Offer(offer) if offer.mode == "connect" && connect_path(&s).exists() => {
            none("connect-offered")
        }
        Built::Offer(offer) => Json(json!({"offer": offer.json()})),
    })
}

fn read_marker(s: &Meetings, id: Uuid) -> Marker {
    super::super::read::<Marker>(&marker_path(s, id)).unwrap_or_default()
}

#[derive(Deserialize)]
pub(in super::super) struct Shown {
    #[serde(default)]
    mode: String,
}
/// `POST /v3/meetings/{id}/offer/shown`: the popup is on screen. Idempotent.
pub(in super::super) async fn shown(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<Shown>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    s.get(id)?;
    if read_marker(&s, id).shown_at.is_none() {
        write(
            &marker_path(&s, id),
            &Marker {
                shown_at: Some(now()),
            },
        )?;
    }
    if body.mode == "connect" && !connect_path(&s).exists() {
        write(
            &connect_path(&s),
            &Marker {
                shown_at: Some(now()),
            },
        )?;
    }
    Ok(Json(json!(true)))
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
    /// Send again only what failed (never what may have gone out).
    #[serde(default)]
    retry: bool,
}

/// What the card would show after this send: each destination and how it went.
async fn report(s: &MeetingsApp, id: Uuid, already: bool) -> Result<Json<Value>> {
    let shared = load(s, id)?.ok_or(Failure("meeting was not shared"))?;
    let targets = slack_targets(s).await.ok();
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
            } else if d.error.is_some() {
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
    Ok(Json(
        json!({"outcome":outcome,"already":already,"deliveries":deliveries}),
    ))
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
        return retry(&s, id).await;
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
        subject: offer.subject.clone(),
        summary: offer.text.clone(),
        recipients: offer.emails.clone(),
        slack_channel: offer.slack.as_ref().map(|(id, _, _)| id.clone()),
        send: true,
        resend_unknown: false,
        attachment: None,
    };
    // First send only: under the sending lock, any record at all means someone else was first.
    // On its own task: a window that goes away mid-send must not cut the send off halfway.
    let task = s.clone();
    let sent = tokio::spawn(async move { approve_now(&task, id, approval, true).await })
        .await
        .map_err(|_| Failure("the send could not be completed"))?;
    match sent {
        Ok(first) => report(&s, id, first.is_none()).await,
        // The claim is written before anything leaves, so a record means "look at what it says",
        // and no record means nothing was sent.
        Err(_) if load(&s, id).ok().flatten().is_some() => report(&s, id, false).await,
        Err(_) => Ok(Json(json!({"outcome":"failed","deliveries":[]}))),
    }
}

/// Sends again only the destinations that failed before anything left. A send that may have
/// gone out is never repeated here: it is for the person to check on the card.
async fn retry(s: &MeetingsApp, id: Uuid) -> Result<Json<Value>> {
    let shared = load(s, id)?.ok_or(Failure("meeting was not shared"))?;
    let all: Vec<&Delivery> = shared.emails.iter().chain(shared.slack.as_ref()).collect();
    let again = |d: &&Delivery| !d.delivered() && !d.unknown() && !d.in_flight();
    if all.iter().any(|d| d.unknown()) || !all.iter().any(again) {
        return report(s, id, true).await;
    }
    let approval = Approval {
        subject: shared.subject.clone(),
        summary: shared.summary.clone(),
        recipients: shared
            .emails
            .iter()
            .filter(|d| again(d))
            .map(|d| d.to.clone())
            .collect(),
        slack_channel: shared
            .slack
            .as_ref()
            .filter(|d| again(d))
            .map(|d| d.to.clone()),
        send: true,
        resend_unknown: false,
        attachment: None,
    };
    // An error here is reported by the record itself: what failed stays failed on the receipt.
    let task = s.clone();
    let _ = tokio::spawn(async move { approve_now(&task, id, approval, false).await }).await;
    report(s, id, false).await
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
    let mut settings = load_settings(&s)?;
    settings.slack_channel = Some(body.channel);
    write(&settings_path(&s), &settings)?;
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
            title: "Review".into(),
            tldr: "  Release this week.  ".into(),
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
                },
                Promise {
                    who: "Alex".into(),
                    what: "Book room".into(),
                    beneficiary: None,
                    due: None,
                    due_segment: None,
                    segment: 0,
                    receipt: None,
                },
            ],
        };
        assert_eq!(
            summary(&notes, false),
            (
                "Release this week.\n\n## Promises\n- Mina · Send report · 2026-12-04\n- Alex · Book room\n\n## What you agreed\n- We decided to ship.".to_owned(),
                0
            )
        );
        assert_eq!(
            summary(&notes, true).0,
            "Release this week.\n\n## 약속\n- Mina · Send report · 2026-12-04\n- Alex · Book room\n\n## 결정\n- We decided to ship."
        );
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
            title: "Review".into(),
            tldr: "One sentence.".into(),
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
            }],
        };
        assert_eq!(
            summary(&notes, false),
            (
                "One sentence.\n\n## Promises\n- Mina · Send report\n\n## Pricing\n- Keep the free plan\n- Revisit in March\n\n## Hiring\nTwo roles open.".to_owned(),
                0
            )
        );
    }

    #[test]
    fn long_topics_are_left_out_whole_and_the_text_says_so() {
        let line = "x".repeat(99);
        let long = |n: usize| vec![line.as_str(); n].join("\n"); // 100 chars a line
        // Each topic is about 4 000 characters: two fit in the budget, the third does not.
        let notes = Notes {
            title: "Review".into(),
            tldr: "Short.".into(),
            topics: vec![
                topic("A", &long(40)),
                topic("B", &long(40)),
                topic("C", &long(40)),
                topic("D", "tiny"),
            ],
            decisions: vec![],
            promises: vec![],
        };
        let (text, left_out) = summary(&notes, false);
        assert_eq!(left_out, 2, "C does not fit, so D after it is left out too");
        assert!(text.chars().count() <= SUMMARY_BUDGET);
        assert!(text.contains("## A\n") && text.contains("## B\n"));
        assert!(!text.contains("## C") && !text.contains("tiny"));
        assert!(text.ends_with("Shortened: 2 topics are not included here."));
        // Whole topics only: B's last line is complete.
        assert!(text.contains(&format!("{line}\n\n")));
        assert!(
            summary(&notes, true)
                .0
                .ends_with("줄였어요: 주제 2개는 여기에 담지 못했어요.")
        );
        // Everything fits: nothing is said.
        let few = Notes {
            topics: vec![topic("A", &long(40))],
            ..notes
        };
        assert_eq!(summary(&few, false).1, 0);
        assert!(!summary(&few, false).0.contains("Shortened"));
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
        let other = service_with(other_dir.path(), Share::new(fake.clone()));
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
        let retried = click(&s, m.id, "", true).await;
        assert_eq!(retried["outcome"], "sent");
        assert_eq!(
            &sends(&fake)[before..],
            ["GMAIL_SEND_EMAIL:bad@example.com"],
            "only the failed one"
        );
        // Nothing failed any more: a further retry sends nothing.
        click(&s, m.id, "", true).await;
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
        let again = click(&s, m.id, "", true).await;
        assert_eq!(again["outcome"], "unknown");
        assert_eq!(sends(&fake).len(), 1, "one attempt, never repeated");
        assert_eq!(get(&s, m.id).await.0["reason"], "shared");
    }

    #[tokio::test]
    async fn shown_once_across_restart_and_no_offer_when_old_shared_or_not_ready() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        assert!(!offer_of(get(&s, m.id).await).is_null());
        let mark = || {
            shown(
                State(s.clone()),
                Path(m.id),
                None,
                Json(Shown {
                    mode: "send".into(),
                }),
            )
        };
        let _ = mark().await.unwrap();
        let _ = mark().await.unwrap();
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
                subject: "Review".into(),
                summary: "Ship it.".into(),
                recipients: vec!["owner@example.com".into()],
                slack_channel: None,
                send: true,
                resend_unknown: false,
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
        let offer = offer_of(get(&s, first.id).await);
        assert_eq!(offer["mode"], "connect");
        // The card is where connecting happens: this is not a send.
        let reply = click(&s, first.id, offer["fingerprint"].as_str().unwrap(), false).await;
        assert_eq!(reply["outcome"], "refused");
        let _ = shown(
            State(s.clone()),
            Path(first.id),
            None,
            Json(Shown {
                mode: "connect".into(),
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
            "choose" | "connect" | "mail-many" | "mail-only"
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
