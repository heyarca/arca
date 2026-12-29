//! The owner's action items of a recording made on the iPhone, in this Mac's promise ledger.
//! The phone's list decides: each item is filed once, follows the phone's later edits, and
//! leaves the open promises when the phone removes it or gives it to someone else. The phone
//! does not say what is done, so an old recording files only what is still ahead.
use super::*;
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
    let someone_else = others.any(|p| p["name"].as_str().is_some_and(|n| normalized(n) == found));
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

/// The phone's rule for whose to-do an item becomes (`MeetingOwner` in ArcaVoiceKit): named
/// after the owner, "me", or nobody in particular.
fn is_mine(assignee: Option<&str>, owners: &[String]) -> bool {
    const SELF: [&str; 5] = ["me", "owner", "나", "저", "본인"];
    let whole = normalized(assignee.unwrap_or_default());
    if whole.is_empty() || owners.contains(&whole) {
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
            || (!name.is_empty() && owners.iter().any(|owner| names_owner(&name, owner)))
    })
}

fn names_owner(name: &str, owner: &str) -> bool {
    const TITLES: [&str; 21] = [
        "님",
        "씨",
        "대표",
        "대표님",
        "팀장",
        "팀장님",
        "매니저",
        "매니저님",
        "이사",
        "이사님",
        "실장",
        "실장님",
        "과장",
        "과장님",
        "부장",
        "부장님",
        "선배",
        "선배님",
        "pm",
        "ceo",
        "cto",
    ];
    if name == owner {
        return true;
    }
    let mut tokens: Vec<&str> = name.split(' ').collect();
    while tokens.len() > 1 && tokens.last().is_some_and(|last| TITLES.contains(last)) {
        tokens.pop();
    }
    if tokens.join(" ") == owner || same_name(&tokens, owner) {
        return true;
    }
    // "민성님", after the name as written, which may end in 님 or 씨 itself.
    match tokens.as_slice() {
        [only] if hangul(only) && only.chars().count() >= 3 => only
            .strip_suffix(['님', '씨'])
            .is_some_and(|name| same_name(&[name], owner)),
        _ => false,
    }
}

fn same_name(tokens: &[&str], owner: &str) -> bool {
    let own: Vec<&str> = owner.split(' ').collect();
    // "Dana Lee" and "Lee Dana".
    let (mut here, mut there) = (tokens.to_vec(), own.clone());
    here.sort_unstable();
    there.sort_unstable();
    if here == there {
        return true;
    }
    match (tokens, own.as_slice()) {
        // 박민성 and 민성, whichever of the two is written out.
        ([a], [b]) if hangul(a) && hangul(b) => given(b) == Some(*a) || given(a) == Some(*b),
        // "Dana" for Dana Lee. An initial or a surname alone is not enough.
        ([a], [first, _, ..]) => first.chars().count() >= 2 && a == first,
        // An owner set up as just "Dana".
        ([_, _], [b]) => b.chars().count() >= 2 && tokens.contains(b),
        _ => false,
    }
}

fn hangul(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| ('가'..='힣').contains(&c))
}

/// 박민성 → 민성, 남궁민수 → 민수. None when the given name cannot be told apart.
fn given(full: &str) -> Option<&str> {
    const COMPOUND: [&str; 8] = [
        "남궁", "제갈", "선우", "황보", "독고", "사공", "서문", "동방",
    ];
    let compound = COMPOUND.iter().any(|surname| full.starts_with(surname));
    match (full.chars().count(), compound) {
        (3, false) => full.char_indices().nth(1).map(|(at, _)| &full[at..]),
        (4, true) => full.char_indices().nth(2).map(|(at, _)| &full[at..]),
        _ => None,
    }
}

fn commit(m: &Meeting, item: Uuid, change: &str) -> arca_brain::Commit {
    notes::commit(&format!("{}/phone/{item}/{change}", m.id), change)
}

/// Brings the ledger in line with the phone's list. Every write is keyed by the item, so an
/// upload that is sent again after a crash files nothing twice.
pub(super) fn file(s: &Meetings, m: &mut Meeting) -> Result<()> {
    let Some(replica) = m.relay.as_ref().filter(|_| !locally_authored(m)) else {
        return Ok(());
    };
    let owners = owner_names(s, &replica.wire)?;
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
    let mut filed = Filed::new();
    for item in &items {
        let text = item["text"].as_str().unwrap_or_default().trim();
        let assignee = item["assigneeName"].as_str();
        let attendee = notes::attendee_id(
            s,
            m.participants.as_deref().unwrap_or_default(),
            assignee.unwrap_or_default(),
        )?;
        let mine_now = match &attendee {
            notes::Attendee::Known(person) => person == &s.chat.memory.owner,
            notes::Attendee::Ambiguous => false,
            notes::Attendee::Absent => {
                let name = assignee.unwrap_or_default();
                let key = normalized(name);
                let exact = owners
                    .iter()
                    .any(|o| crate::desktop_chat::people_identity::full_owner_match(&key, o));
                s.brain()
                    .person_is_owner(name, (&s.chat.memory.owner, exact))
                    .map_err(ledger)?
                    .unwrap_or_else(|| is_mine(assignee, &owners))
            }
        };
        let Some(id) = actions_wire::id(item).filter(|id| {
            let mine = match before.get(id) {
                Some(filed) => {
                    (matches!(attendee, notes::Attendee::Absent)
                        && filed.assignee.as_deref() == assignee)
                        || mine_now
                }
                None => (recent || is_ahead(m, item)) && mine_now,
            };
            !text.is_empty() && mine
        }) else {
            continue;
        };
        let current = before.get(&id).and_then(|item| known.get(&item.receipt));
        let promise = match current.filter(|p| p.status != PromiseStatus::Discarded) {
            Some(promise) => promise.clone(),
            None => add(s, m, id, item, text)?,
        };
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
    let mut round = 0;
    loop {
        let input = NewPromise {
            commitment_key: format!("{meeting}/phone/{id}/{round}"),
            promisor_id: s.chat.memory.owner.clone(),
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
