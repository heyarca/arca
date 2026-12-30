//! The owner's action items of a recording made on the iPhone, in this Mac's promise ledger.
//! The phone's list decides: each item is filed once, follows the phone's later edits, and
//! leaves the open promises when the phone removes it or gives it to someone else. The phone
//! does not say what is done, so an old recording files only what is still ahead.
use super::super::ownership;
use super::*;
use crate::desktop_chat::people_identity::{
    assignment_matches, exact_assignment, full_assignment, given_assignment,
};
use arca_brain::{
    DueSpec, EventChannel, EventTrust, NewEvent, NewPromise, PromiseStatus, SourceSpan,
};
use participants::normalized;
use std::collections::BTreeMap;

pub(in super::super) type Filed = BTreeMap<Uuid, FiledItem>;
#[derive(Clone, Serialize, Deserialize)]
pub(in super::super) struct FiledItem {
    pub(in super::super) receipt: String,
    /// Whose it was then. The owner's own name can change; only the phone gives it away.
    assignee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in super::super) voice_promisor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in super::super) voice_name: Option<String>,
}

fn ledger(_: arca_brain::BrainError) -> Failure {
    Failure("could not save the recording's action items")
}

/// The names this owner goes by. The phone keeps its own name setting, which it takes from
/// the account profile, and signs the owner's lines with it.
fn owner_names(s: &Meetings, wire: &Value) -> Result<Vec<String>> {
    let memory = &s.chat.memory;
    let aliases = memory.store.list_aliases(&memory.owner).map_err(ledger)?;
    let mut names: Vec<String> = aliases
        .into_iter()
        .filter(|alias| alias.kind == arca_brain::AliasKind::Name && alias.valid_to.is_none())
        .map(|alias| alias.lookup_key)
        .chain(s.chat.briefing.display_name())
        .chain(s.prefs()?.owner_name)
        .map(|name| normalized(&name))
        .filter(|name| !name.is_empty())
        .collect();
    // The phone can also name a lone speaker who is someone else, so this only stands in for
    // a name nobody has told this Mac.
    if names.is_empty() {
        names.extend(only_voice(wire));
    }
    Ok(names)
}

/// A microphone that heard one named voice heard the person holding the phone.
fn only_voice(wire: &Value) -> Option<String> {
    let mut found: Option<&str> = None;
    for turn in wire["segments"].as_array()? {
        if turn["channelRaw"] != "microphone" {
            continue;
        }
        let name = turn["speakerName"].as_str().or(turn["speakerKey"].as_str());
        let name = name.map(str::trim).filter(|name| !unnamed(name))?;
        if found.is_some_and(|other| other != name) {
            return None;
        }
        found = Some(name);
    }
    let found = normalized(found?);
    let mut others = wire["participants"].as_array().into_iter().flatten();
    let someone_else = others.any(|p| {
        p["name"]
            .as_str()
            .is_some_and(|n| assignment_matches(&found, n))
    });
    (!someone_else).then_some(found)
}

/// "Speaker 2", "화자 1", "microphone:S1": a label, not a name.
fn unnamed(name: &str) -> bool {
    let name = normalized(name);
    let numbered = ["speaker", "화자", "참석자", "guest"].iter().any(|label| {
        name.strip_prefix(label).is_some_and(|rest| {
            let rest = rest.trim();
            !rest.is_empty() && (rest.len() == 1 || rest.bytes().all(|b| b.is_ascii_digit()))
        })
    });
    let generic = [
        "",
        "me",
        "나",
        "owner",
        "other",
        "others",
        "guest",
        "상대",
        "상대방",
        "unknown",
        "microphone",
        "system",
    ];
    numbered || name.contains(':') || generic.contains(&name.as_str())
}

/// Eligibility for filing is broader than evidence that this is the owner's.
fn is_mine(assignee: Option<&str>, owners: &[String]) -> bool {
    const SELF: [&str; 5] = ["me", "owner", "나", "저", "본인"];
    let whole = normalized(assignee.unwrap_or_default());
    if whole.is_empty() || owners.iter().any(|owner| assignment_matches(&whole, owner)) {
        return true;
    }
    let mut list = whole;
    for separator in [
        " and ", " 및 ", "&", "/", "·", "+", ";", "，", "、", "／", "＆",
    ] {
        list = list.replace(separator, ",");
    }
    list.split(',').map(normalized).any(|name| {
        SELF.contains(&name.as_str())
            || (!name.is_empty() && owners.iter().any(|owner| assignment_matches(&name, owner)))
    })
}

fn commit(m: &Meeting, item: Uuid, change: &str) -> arca_brain::Commit {
    notes::commit(&format!("{}/phone/{item}/{change}", m.id), change)
}

pub(in super::super) fn unassigned_voice_segment<'a>(
    m: &'a Meeting,
    receipt: &str,
) -> Option<(usize, Option<&'a str>)> {
    let replica = m.relay.as_ref()?;
    let (id, filed) = replica
        .filed
        .as_ref()?
        .iter()
        .find(|(_, item)| item.receipt == receipt)?;
    let items = actions_wire::decode(&replica.wire[actions_wire::KEY])?;
    let item = items
        .iter()
        .find(|item| actions_wire::id(item) == Some(*id))?;
    Some((actions_wire::cited(m, item)?, filed.assignee.as_deref()))
}

/// Brings the ledger in line with the phone's list. Every write is keyed by the item, so an
/// upload that is sent again after a crash files nothing twice.
pub(in super::super) fn file(s: &Meetings, m: &mut Meeting) -> Result<()> {
    let Some(replica) = m.relay.as_ref().filter(|_| !locally_authored(m)) else {
        return Ok(());
    };
    let owners = owner_names(s, &replica.wire)?;
    // A phone roster can include the recorder by given name. Interpret this
    // locally for filing only, without changing the participant's saved page.
    let mut roster = m.participants.clone().unwrap_or_default();
    let full_in_room = roster
        .iter()
        .any(|p| owners.iter().any(|o| full_assignment(&p.name, o)));
    for p in &mut roster {
        if p.email.is_none()
            && owners.iter().any(|o| {
                exact_assignment(&p.name, o) || (!full_in_room && given_assignment(&p.name, o))
            })
        {
            p.person_id = Some(s.chat.memory.owner.clone());
        }
    }
    let items = actions_wire::decode(&replica.wire[actions_wire::KEY]).unwrap_or_default();
    let before = replica.filed.clone().unwrap_or_default();
    let receipts: Vec<&str> = before.values().map(|item| item.receipt.as_str()).collect();
    let rows = s
        .brain()
        .promise_deadline_heads(&receipts)
        .map_err(ledger)?;
    let known: BTreeMap<String, arca_brain::Promise> =
        rows.into_iter().map(|(p, _)| (p.id.clone(), p)).collect();
    let open =
        |p: &arca_brain::Promise| matches!(p.status, PromiseStatus::Open | PromiseStatus::Snoozed);
    let recent = is_recent(m);
    let evidence = ownership::phone_evidence(&replica.wire, &items, &owners);
    let turns = speakers::ownership_turns(s, m)?;
    let voices = ownership::Voices {
        meeting: m.id,
        segments: &m.segments,
        turns: &turns,
    };
    let ordinals = speakers::ordinals(s, m);
    let mut filed = Filed::new();
    let people = notes::saved_role_names(s)?;
    let known_name = |key: &str| notes::exact_role_name(&roster, &people, key);
    let anonymous = |name: &str| notes::anonymous_with(name, known_name);
    for item in &items {
        let text = item["text"].as_str().unwrap_or_default().trim();
        let assignee = item["assigneeName"].as_str();
        let attendee = notes::assignment(s, &roster, assignee.unwrap_or_default(), &owners)?;
        let mine_now = match &attendee {
            notes::Attendee::Known(person) => person == &s.chat.memory.owner,
            notes::Attendee::Ambiguous => false,
            notes::Attendee::Absent => {
                let name = assignee.unwrap_or_default();
                s.brain()
                    .person_is_owner(name, (&s.chat.memory.owner, false))
                    .map_err(ledger)?
                    .unwrap_or_else(|| is_mine(assignee, &owners))
            }
        };
        let segment = actions_wire::cited(m, item);
        let voice = segment
            .and_then(|index| turns.get(index))
            .and_then(|(id, name)| Some((id.as_str(), name.as_deref()?)));
        let ordinal = segment.and_then(|index| ordinals.get(index).copied().flatten());
        let voice = voice.filter(|(_, name)| name.is_empty() || !anonymous(name));
        let needs_review = assignee.is_some_and(anonymous);
        let named_unassigned =
            assignee.is_none() && voice.is_some_and(|(_, name)| !name.is_empty());
        let Some(id) = actions_wire::id(item).filter(|id| {
            let mine = match before.get(id) {
                Some(filed) => {
                    ((matches!(attendee, notes::Attendee::Absent) || filed.voice_name.is_some())
                        && filed.assignee.as_deref() == assignee)
                        || mine_now
                }
                None => {
                    (recent || is_ahead(m, item)) && (mine_now || needs_review || named_unassigned)
                }
            };
            !text.is_empty() && mine
        }) else {
            continue;
        };
        let current = before.get(&id).and_then(|item| known.get(&item.receipt));
        let decision =
            if assignee.is_none_or(anonymous) || voice.is_some_and(|(_, name)| !name.is_empty()) {
                ownership::Decision::Ask("the phone item names nobody")
            } else {
                evidence.clone()
            };
        // A resolved ownership question records an explicit "Not a to-do".
        // Keep that answer on ordinary resync; a ledger discard has no such answer.
        let keep_discarded = match current {
            Some(p) if p.status == PromiseStatus::Discarded => s
                .brain()
                .ownership_resolved_at(&p.id, p.seq)
                .map_err(ledger)?,
            _ => false,
        };
        let mut promise =
            match current.filter(|p| p.status != PromiseStatus::Discarded || keep_discarded) {
                Some(promise) => promise.clone(),
                None => add(s, m, id, item, text, &decision)?,
            };
        let mut voice_promisor = before.get(&id).and_then(|item| item.voice_promisor.clone());
        let mut voice_name = before.get(&id).and_then(|item| item.voice_name.clone());
        // A later transcript can reveal a second voice. A resolved review is
        // an explicit answer and always wins over that automatic decision.
        if open(&promise)
            && promise.promisor_id == s.chat.memory.owner
            && voice_promisor.is_none()
            && let ownership::Decision::Ask(reason) = decision
            && ownership::ask(s.brain(), &promise.id, reason)?
        {
            let unassigned = ownership::unassigned(s.brain())?;
            promise = s
                .brain()
                .change_promisor(
                    &commit(m, id, &format!("uncertain/{}", promise.id)),
                    &promise.id,
                    &unassigned,
                )
                .map_err(ledger)?
                .value;
        }
        if voice.is_some() || needs_review {
            ownership::reconcile_voice(
                s,
                (
                    &voices,
                    m.participants.as_deref().unwrap_or_default(),
                    &owners,
                ),
                &promise,
                (&mut voice_promisor, &mut voice_name),
                voice,
                (assignee, ordinal),
            )?;
        }
        if promise.action != text && open(&promise) {
            // The wording itself says whether this is done. A commit of its own each time, so that
            // going back to an earlier wording is a change too, and the Wiki reads it.
            let change = format!("text/{}", Uuid::new_v4());
            s.brain()
                .correct_promise_action(&commit(m, id, &change), &promise.id, text)
                .map_err(ledger)?;
        }
        let item = FiledItem {
            receipt: promise.id,
            assignee: assignee.map(str::to_owned),
            voice_promisor,
            voice_name,
        };
        filed.insert(id, item);
    }
    for (id, FiledItem { receipt, .. }) in before.iter().filter(|(id, _)| !filed.contains_key(id)) {
        if let Some(promise) = known.get(receipt).filter(|p| open(p)) {
            s.brain()
                .discard_promise(
                    &commit(m, *id, &format!("dropped/{}", promise.seq)),
                    receipt,
                    promise.seq,
                )
                .map_err(ledger)?;
        }
        s.brain()
            .resolve_review(
                &commit(m, *id, &format!("removed/{receipt}")),
                &format!("review/promise_owner/{receipt}"),
            )
            .map_err(ledger)?;
    }
    if let Some(replica) = &mut m.relay {
        replica.filed = Some(filed);
    }
    Ok(())
}

/// Files what already synced: recordings from before this Mac did so, or all of them once it
/// learns the owner's name, which the phone writes on their items.
pub(in super::super) fn library(s: &MeetingsApp, all: bool) {
    let app = s.clone();
    tokio::spawn(async move {
        if all {
            let _guard = app.worker.lock().await;
            if let Err(e) = ownership::backfill(&app) {
                eprintln!(
                    "Arca meetings: could not classify promise ownership ({})",
                    e.0
                );
            }
        }
        for id in app.ids().unwrap_or_default() {
            let _guard = app.worker.lock().await;
            let Ok(mut m) = app.get(id) else { continue };
            let from_phone = m.relay.as_ref().filter(|_| !locally_authored(&m));
            if from_phone.is_some_and(|replica| all || replica.filed.is_none())
                && let Err(e) = file(&app, &mut m).and_then(|()| app.save(&m))
            {
                eprintln!("Arca meetings: could not file the items of {id} ({})", e.0);
            }
        }
    });
}

/// Due today or later.
fn is_ahead(m: &Meeting, item: &Value) -> bool {
    match actions_wire::deadline(item) {
        Some(actions_wire::Deadline::Day(day)) => {
            let zone = jiff::tz::TimeZone::get(&actions_wire::timezone(m));
            let today = jiff::Timestamp::now().to_zoned(zone.unwrap_or(jiff::tz::TimeZone::UTC));
            day >= today.date().to_string().as_str()
        }
        Some(actions_wire::Deadline::LegacyInstant(at)) => actions_wire::instant(at) > now(),
        Some(actions_wire::Deadline::Clear) | None => false,
    }
}

fn due(m: &Meeting, item: &Value) -> Option<DueSpec> {
    match actions_wire::deadline(item)? {
        actions_wire::Deadline::Day(date) => Some(DueSpec::LocalDate {
            date: date.to_owned(),
            timezone: actions_wire::timezone(m),
        }),
        actions_wire::Deadline::LegacyInstant(at) => Some(actions_wire::instant(at))
            .filter(|at| *at > 0)
            .map(DueSpec::At),
        actions_wire::Deadline::Clear => None,
    }
}

fn add(
    s: &Meetings,
    m: &Meeting,
    id: Uuid,
    item: &Value,
    text: &str,
    decision: &ownership::Decision,
) -> Result<arca_brain::Promise> {
    let brain = s.brain();
    let meeting = m.id.to_string();
    // The phone replaces its transcript when the accurate one is ready. The promise cites
    // the recording itself, which stays the same.
    let event = brain
        .record_event(
            &notes::commit(&format!("{meeting}/phone-source"), &meeting),
            NewEvent {
                channel: EventChannel::Recording,
                source_account: "phone".into(),
                source_object: meeting.clone(),
                source_revision: "recording".into(),
                segment_key: "transcript".into(),
                thread_key: Some(meeting.clone()),
                occurred_at: m.created_at,
                trust: EventTrust::Direct,
                source_ref: json!({"meetingId": meeting}),
                content_hash: hash(meeting.as_bytes()),
            },
        )
        .map_err(ledger)?
        .value;
    let span = match actions_wire::cited(m, item).map(|index| &m.segments[index]) {
        Some(seg) if seg.end_ms > seg.start_ms && seg.start_ms >= 0 => SourceSpan::Audio {
            start_ms: seg.start_ms,
            end_ms: seg.end_ms,
        },
        _ => SourceSpan::Record,
    };
    let due = due(m, item);
    let beneficiary = notes::participants_topic(brain, m.id)?;
    // An item the phone took away and gave back starts over as a new promise.
    let promisor = match decision {
        ownership::Decision::Mine => s.chat.memory.owner.clone(),
        ownership::Decision::Ask(_) => ownership::unassigned(brain)?,
    };
    let mut round = 0;
    loop {
        let input = NewPromise {
            commitment_key: format!("{meeting}/phone/{id}/{round}"),
            promisor_id: promisor.clone(),
            beneficiary_id: beneficiary.clone(),
            action: text.to_owned(),
            source_event_id: event.id.clone(),
            source_span: span.clone(),
            due: due.clone(),
        };
        let promise = brain
            .add_promise(&commit(m, id, &format!("filed/{round}")), input, None)
            .map_err(ledger)?
            .value;
        if promise.status == PromiseStatus::Discarded {
            round += 1;
            continue;
        }
        if let ownership::Decision::Ask(reason) = decision
            && promise.promisor_id == promisor
        {
            ownership::ask(brain, &promise.id, reason)?;
        }
        // A crash can lose the receipt of a promise that was filed. The phone may have moved
        // the deadline since, and this Mac could not tell which promise it meant.
        let same = match &due {
            Some(DueSpec::LocalDate { date, .. }) => promise.due_local_date.as_ref() == Some(date),
            Some(DueSpec::At(at)) => promise.due_at == Some(*at),
            None => promise.due_at.is_none() && promise.due_local_date.is_none(),
        };
        if same || !matches!(promise.status, PromiseStatus::Open | PromiseStatus::Snoozed) {
            return Ok(promise);
        }
        let change = commit(m, id, &format!("due/{}", promise.seq));
        return brain
            .set_promise_due(&change, &promise.id, promise.seq, due)
            .map(|saved| saved.value)
            .map_err(ledger);
    }
}

#[cfg(test)]
mod tests;
