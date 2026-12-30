//! Conservative ownership decisions for meeting promises.

use super::super::idle::FromPhone;
use super::{Meetings, Segment, notes};
use crate::desktop_chat::briefing::records;
use arca_brain::{BrainStore, EntityKind, PromiseStatus, SourceSpan};
use axum::{
    Extension, Json,
    extract::{Path, State},
};
use serde::{Deserialize, Serialize};

pub(in crate::desktop_chat) const KIND: &str = "promise_owner";

/// Review ids are separate from promise ids so a stale page cannot silently
/// accept new questions added to a recording while it was open.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AnswerRequest {
    receipt_ids: Vec<String>,
    #[serde(flatten)]
    answer: Answer,
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "answer",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Answer {
    Mine,
    Person { person_id: String },
    Named { person_name: String },
    NotTodo,
}

#[derive(Deserialize, Serialize)]
struct PendingAnswer {
    payload: String,
    person: Option<String>,
    ids: Vec<String>,
    voice: Option<String>,
    previous_voice: Option<String>,
}

pub(super) async fn answer(
    State(s): State<super::MeetingsApp>,
    Path(id): Path<super::Uuid>,
    phone: Option<Extension<FromPhone>>,
    Json(mut input): Json<AnswerRequest>,
) -> super::Result<Json<bool>> {
    super::actions::local_only(phone)?;
    let _guard = s.worker.lock().await;
    let mut m = s.get(id)?;
    if m.id != id {
        return Err(super::Failure("wrong recording"));
    }
    input.receipt_ids.sort();
    let foreign = super::Failure("choose open questions from this recording");
    if input.receipt_ids.is_empty() || input.receipt_ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(foreign);
    }
    let ids: Vec<_> = input
        .receipt_ids
        .iter()
        .map(|review| {
            let (promise, _) = review
                .strip_prefix("review/promise_owner/")
                .and_then(|value| value.rsplit_once('/'))
                .ok_or(super::Failure("invalid ownership question"))?;
            if !super::promises::receipts(&m).any(|p| p == promise) {
                return Err(super::Failure("question belongs to another recording"));
            }
            Ok(promise.to_owned())
        })
        .collect::<super::Result<_>>()?;
    let payload =
        serde_json::to_string(&input).map_err(|_| super::Failure("invalid ownership answer"))?;
    let brain = s.brain();
    let command = notes::commit(
        &format!("{id}/ownership/{}", input.receipt_ids.join(",")),
        &payload,
    );
    let pending_path = s.folder(id).join("pending-ownership-answer.json");
    let replayed = brain
        .review_answer_replayed(&command)
        .map_err(notes::brain_error)?;
    if replayed {
        if pending_path.try_exists()? {
            let pending: PendingAnswer = super::read(&pending_path)?;
            if pending.payload == payload {
                finish_answer(&s, &mut m, &ids, &pending)?;
                std::fs::remove_file(&pending_path)?;
            }
        }
        return Ok(Json(true));
    }
    if pending_path.try_exists()? {
        let pending: PendingAnswer = super::read(&pending_path)?;
        if pending.payload != payload {
            let prior: AnswerRequest = serde_json::from_str(&pending.payload)
                .map_err(|_| super::Failure("invalid pending ownership answer"))?;
            let prior_command = notes::commit(
                &format!("{id}/ownership/{}", prior.receipt_ids.join(",")),
                &pending.payload,
            );
            if brain
                .review_answer_replayed(&prior_command)
                .map_err(notes::brain_error)?
            {
                finish_answer(&s, &mut m, &pending.ids, &pending)?;
            }
            std::fs::remove_file(&pending_path)?;
        }
    }
    let rounds = brain
        .promise_owner_review_rounds(&ids)
        .map_err(notes::brain_error)?;
    if ids
        .iter()
        .zip(rounds)
        .zip(&input.receipt_ids)
        .any(|((id, seq), receipt)| format!("review/promise_owner/{id}/{seq}") != *receipt)
    {
        return Err(foreign);
    }
    let owners = names(&s);
    let attendees = m.participants.as_deref().unwrap_or_default();
    let people = notes::saved_role_names(&s)?;
    let known = |key: &str| notes::exact_role_name(attendees, &people, key);
    let turns = super::speakers::ownership_turns(&s, &m)?;
    let ordinals = super::speakers::ordinals(&s, &m);
    let group = |id: &str| question_group(&m, id, &turns, &ordinals, &owners, known);
    let voice = ids
        .first()
        .and_then(|id| group(id))
        .filter(|group| group.proposal == Proposal::Voice)
        .filter(|first| ids.iter().all(|id| group(id).as_ref() == Some(first)))
        .map(|group| group.voice);
    let person_id = match input.answer {
        Answer::Mine => Some(s.chat.memory.owner.clone()),
        Answer::NotTodo => None,
        Answer::Person { person_id } => {
            let entity = brain.get_entity(&person_id).map_err(notes::brain_error)?;
            if entity.kind != EntityKind::Person
                || person_id == s.chat.memory.owner
                || person_id == s.chat.memory.arca
            {
                return Err(super::Failure("choose another person"));
            }
            Some(person_id)
        }
        Answer::Named { person_name } => {
            let name = person_name.trim();
            if name.is_empty()
                || name.chars().count() > 160
                || name.contains(char::is_control)
                || notes::anonymous_with(name, known)
            {
                return Err(super::Failure("enter another person's name"));
            }
            // Reject stale requests before creating a person page.
            let heads = super::promises::heads(&s, &m)?;
            let open = brain
                .list_open_reviews(Some(KIND))
                .map_err(notes::brain_error)?;
            if ids.iter().any(|id| {
                !open.iter().any(|r| r.target_id == *id)
                    || !heads
                        .get(id)
                        .is_some_and(|head| matches!(head.status.as_str(), "open" | "snoozed"))
            }) {
                return Err(super::Failure("ownership question is closed"));
            }
            Some(
                notes::voice_person(
                    &s,
                    m.participants.as_deref().unwrap_or_default(),
                    name,
                    &owners,
                )?
                .ok_or(super::Failure("choose a person from this meeting"))?,
            )
        }
    };
    // The note may have the two sides the wrong way round. Whoever owes it cannot also be the one
    // it is owed to, and then nobody knows who that was.
    let swapped = match &person_id {
        Some(person) => brain
            .list_promises(Some(person))
            .map_err(notes::brain_error)?
            .iter()
            .any(|p| p.beneficiary_id == *person && ids.contains(&p.id)),
        None => false,
    };
    let nobody = swapped
        .then(|| notes::participants_topic(brain, id))
        .transpose()?;
    let pending = PendingAnswer {
        payload,
        person: person_id,
        ids: ids.clone(),
        voice: voice.map(str::to_owned),
        previous_voice: voice
            .and_then(|voice| turns.iter().find(|turn| turn.0 == voice))
            .and_then(|turn| turn.1.clone()),
    };
    super::write(&pending_path, &pending)?;
    brain
        .answer_promise_reviews(&command, &ids, pending.person.as_deref(), nobody.as_deref())
        .map_err(notes::brain_error)?;
    finish_answer(&s, &mut m, &ids, &pending)?;
    std::fs::remove_file(&pending_path)?;
    Ok(Json(true))
}

fn finish_answer(
    s: &Meetings,
    m: &mut super::Meeting,
    ids: &[String],
    pending: &PendingAnswer,
) -> super::Result<()> {
    let id = m.id;
    let brain = s.brain();
    let person_id = &pending.person;
    if let Some(person) = person_id
        .as_deref()
        .filter(|person| *person != s.chat.memory.owner)
    {
        let rows = brain
            .promise_deadline_heads(&ids.iter().map(String::as_str).collect::<Vec<_>>())
            .map_err(notes::brain_error)?;
        for (row, _) in rows {
            notes::link(s, id, &row.source_event_id, person)?;
        }
    }
    let voice_answer = match pending.voice.as_deref().zip(person_id.as_deref()) {
        Some((voice, person)) => {
            let name = if person == s.chat.memory.owner {
                "Me".to_owned()
            } else {
                brain
                    .get_entity(person)
                    .map_err(notes::brain_error)?
                    .display_name
            };
            let turns = super::speakers::ownership_turns(s, m)?;
            let Some((_, current)) = turns.iter().find(|turn| turn.0 == voice) else {
                return Ok(());
            };
            if current.as_deref() != Some(name.as_str()) && current != &pending.previous_voice {
                return Ok(());
            }
            super::speakers::name_voice(s, id, voice, &name)?;
            Some((person, name))
        }
        None => None,
    };
    let promisor = voice_answer
        .as_ref()
        .map(|(person, _)| (*person).to_owned());
    let voice_name = voice_answer.map(|(_, name)| name);
    if let Some(note) = &mut m.notes {
        for item in &mut note.promises {
            if item.receipt.as_ref().is_some_and(|id| ids.contains(id)) {
                item.voice_promisor = promisor.clone();
                item.voice_name = voice_name.clone();
            }
        }
    }
    if let Some(filed) = m.relay.as_mut().and_then(|replica| replica.filed.as_mut()) {
        for item in filed
            .values_mut()
            .filter(|item| ids.contains(&item.receipt))
        {
            item.voice_promisor = promisor.clone();
            item.voice_name = voice_name.clone();
        }
    }
    s.save(m)
}

/// Whose a noted item is by the ledger. The name in the note is only what the model guessed.
enum Whose {
    Mine,
    Person(String),
    Unclear,
}

struct Answers<'a> {
    s: &'a Meetings,
    heads: &'a super::promises::Heads,
    /// None when the list cannot be read: then nothing is known to be answered.
    open: Option<std::collections::HashSet<String>>,
}

impl<'a> Answers<'a> {
    fn read(s: &'a Meetings, heads: &'a super::promises::Heads) -> Self {
        let open = s.chat.memory.review_ids();
        Self { s, heads, open }
    }

    fn whose(&self, receipt: &str) -> Whose {
        let asked = |ids: &std::collections::HashSet<String>| ids.contains(receipt);
        let (Some(head), Some(false)) = (self.heads.get(receipt), self.open.as_ref().map(asked))
        else {
            return Whose::Unclear;
        };
        if head.promisor == self.s.chat.memory.owner {
            return Whose::Mine;
        }
        match self.s.brain().get_entity(&head.promisor) {
            Ok(e) if e.kind == EntityKind::Person => Whose::Person(e.display_name),
            _ => Whose::Unclear,
        }
    }
}

/// The names a copied, printed, shared or questioned note carries: the person's answer, or
/// nobody while it is unclear.
pub(super) fn name_answers(
    s: &Meetings,
    heads: &super::promises::Heads,
    promises: &mut [super::Promise],
) {
    let answers = Answers::read(s, heads);
    let own = names(s).into_iter().next();
    for p in promises {
        let Some(receipt) = &p.receipt else { continue };
        match answers.whose(receipt) {
            Whose::Mine => p.who = own.clone().unwrap_or_else(|| "Me".into()),
            Whose::Person(name) => p.who = name,
            Whose::Unclear => p.who.clear(),
        }
    }
}

/// How a prompt names whoever owes an item.
pub(super) fn named(who: &str) -> &str {
    if who.trim().is_empty() {
        "unclear whose"
    } else {
        who
    }
}

#[derive(Eq, Hash, PartialEq)]
enum Proposal {
    Voice,
    Owner,
    Number(usize),
    Person(String),
}

#[derive(Eq, Hash, PartialEq)]
struct QuestionGroup<'a> {
    voice: &'a str,
    proposal: Proposal,
}

fn question_evidence<'a>(m: &'a super::Meeting, receipt: &str) -> Option<(usize, Option<&'a str>)> {
    if let Some(note) = m
        .notes
        .iter()
        .flat_map(|note| &note.promises)
        .find(|item| item.receipt.as_deref() == Some(receipt))
    {
        return Some((
            note.segment,
            note.proposed_owner
                .as_deref()
                .or_else(|| (!notes::anonymous(&note.who)).then_some(note.who.as_str())),
        ));
    }
    super::sync::filing::unassigned_voice_segment(m, receipt)
}

fn question_group<'a>(
    m: &super::Meeting,
    receipt: &str,
    turns: &'a [(String, Option<String>)],
    ordinals: &[Option<usize>],
    owners: &[String],
    known: impl Fn(&str) -> bool,
) -> Option<QuestionGroup<'a>> {
    let (segment, proposal) = question_evidence(m, receipt)?;
    let voice = turns.get(segment)?.0.as_str();
    if voice.starts_with("source:") {
        return None;
    }
    let proposal = match proposal {
        None => Proposal::Voice,
        Some(name) if proposes_me(name, owners) => Proposal::Owner,
        Some(name) => match voice_number(name) {
            Some(number) if ordinals.get(segment) == Some(&Some(number)) => Proposal::Voice,
            Some(number) => Proposal::Number(number),
            None if notes::anonymous_with(name, known) => Proposal::Voice,
            None => Proposal::Person(super::participants::normalized(name)),
        },
    };
    Some(QuestionGroup { voice, proposal })
}

fn suggest_me(m: &super::Meeting, index: usize, turns: &[(String, Option<String>)]) -> bool {
    let Some((voice, _)) = turns.get(index) else {
        return false;
    };
    let lines: Vec<_> = m.segments.iter().map(Line::from).collect();
    let mut all = 0;
    let mut matching = 0;
    for (line, (id, _)) in lines.iter().zip(turns) {
        if line.channel == Channel::Microphone
            && !line.text.trim().is_empty()
            && !id.starts_with("source:")
        {
            all += 1;
            matching += usize::from(id == voice);
        }
    }
    all > 0
        && matching * 5 >= all * 4
        && decide("Me", &[], lines.get(index).copied(), &lines, None) == Decision::Mine
}

/// Marks each item of the shown note with the ledger's answer and returns the open questions,
/// with the words they are about. The saved note and the phone's document stay as they are.
pub(super) fn project(
    s: &Meetings,
    heads: &super::promises::Heads,
    m: &super::Meeting,
    meeting: &mut serde_json::Value,
) -> serde_json::Value {
    use serde_json::json;
    let answers = Answers::read(s, heads);
    let reviews = s.brain().list_open_reviews(Some(KIND)).unwrap_or_default();
    let turns = super::speakers::ownership_turns(s, m).unwrap_or_default();
    let owners = names(s);
    let people = notes::saved_role_names(s).unwrap_or_default();
    let attendees = m.participants.as_deref().unwrap_or_default();
    let known = |key: &str| notes::exact_role_name(attendees, &people, key);
    let ordinals = super::speakers::ordinals(s, m);
    let mut groups = std::collections::HashMap::new();
    let mut questions: Vec<(serde_json::Value, SourceSpan)> = vec![];
    for action in meeting["notes"]["promises"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        let Some(id) = action["receipt"].as_str().map(str::to_owned) else {
            action["ownerConfirmed"] = json!(false);
            continue;
        };
        let whose = answers.whose(&id);
        action["unclearWhose"] = json!(matches!(whose, Whose::Unclear));
        action["ownerConfirmed"] = json!(matches!(whose, Whose::Mine));
        if let Some(r) = reviews.iter().find(|r| r.target_id == id)
            && let Some(head) = heads.get(&id)
            && matches!(head.status.as_str(), "open" | "snoozed")
        {
            let review_id = format!("{}/{}", r.id, r.created_seq);
            let group = question_group(m, &id, &turns, &ordinals, &owners, known);
            let voice = group
                .as_ref()
                .is_some_and(|group| group.proposal == Proposal::Voice);
            let proposed_number = group.as_ref().and_then(|group| match group.proposal {
                Proposal::Number(number) => Some(number),
                _ => None,
            });
            let index = group.map(|group| *groups.entry(group).or_insert(questions.len()));
            if let Some((question, _)) = index.and_then(|index| questions.get_mut(index)) {
                if let Some(ids) = question["receiptIds"].as_array_mut() {
                    ids.push(json!(review_id));
                }
                if let Some(actions) = question["actions"].as_array_mut() {
                    actions.push(action["what"].clone());
                }
                continue;
            }
            let evidence = question_evidence(m, &id);
            let proposal = evidence.and_then(|(_, proposal)| proposal);
            let suggested = proposal.filter(|name| {
                !notes::placeholder_with(name, known) && !proposes_me(name, &owners)
            });
            let me_first = if let Some(number) = proposed_number {
                ordinals.iter().zip(&turns).any(|(ordinal, (id, label))| {
                    *ordinal == Some(number)
                        && !id.starts_with("source:")
                        && label
                            .as_deref()
                            .is_some_and(|name| owner_voice_name(name, &owners))
                })
            } else {
                proposal.is_some_and(|name| proposes_me(name, &owners))
                    || evidence.is_some_and(|(segment, _)| {
                        turns
                            .get(segment)
                            .and_then(|turn| turn.1.as_deref())
                            .is_some_and(|name| proposes_me(name, &owners))
                            || voice && suggest_me(m, segment, &turns)
                    })
            };
            let question = json!({
                "id":review_id,"receiptIds":[review_id],"promiseId":id,"reason":r.reason,
                "action":action["what"],"actions":[action["what"]],
                "voice":voice,"suggestedName":suggested,"meFirst":me_first,
            });
            questions.push((question, head.span.clone()));
        }
    }
    let lines = meeting["segments"].as_array();
    let questions = questions.into_iter().map(|(mut question, span)| {
        // Without the words nobody can say who said them. A phone item often has none.
        if let SourceSpan::Audio { start_ms, end_ms } = span
            && let Some((index, line)) = lines.into_iter().flatten().enumerate().find(|(_, l)| {
                l["startMs"].as_i64() == Some(start_ms) && l["endMs"].as_i64() == Some(end_ms)
            })
        {
            question["segment"] = json!(index);
            question["quote"] = line["text"].clone();
        }
        question
    });
    questions.collect()
}

pub(super) fn names(s: &Meetings) -> Vec<String> {
    let settings = s
        .chat
        .briefing
        .settings()
        .map(|(_, settings)| settings)
        .unwrap_or_default();
    records::owner_names(&s.chat.state, &s.chat.memory, &settings)
}

pub(super) fn candidate(who: &str, names: &[String]) -> bool {
    records::mine(who, names) == Some(true)
}

pub(super) fn unassigned(brain: &BrainStore) -> super::Result<String> {
    brain
        .create_entity(
            &notes::commit("ownership/unassigned", "Unassigned"),
            EntityKind::Topic,
            "Unassigned",
        )
        .map(|row| row.value.id)
        .map_err(notes::brain_error)
}

pub(super) fn ask(brain: &BrainStore, promise: &str, reason: &str) -> super::Result<bool> {
    brain
        .open_review(
            &notes::commit(&format!("ownership/{promise}/ask"), reason),
            KIND,
            promise,
            reason,
        )
        .map(|row| !row.value.resolved)
        .map_err(notes::brain_error)
}

pub(super) const UNCLEAR: &str = "the recording does not establish the owner";

fn voice_number(name: &str) -> Option<usize> {
    let name = super::participants::normalized(name);
    let number = ["speaker", "화자", "발화자", "참석자"]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(&name);
    number.trim().parse().ok()
}

fn proposes_me(name: &str, owners: &[String]) -> bool {
    !name.trim().is_empty() && (candidate(name, owners) || self_word(name))
}

fn self_word(name: &str) -> bool {
    matches!(
        super::participants::normalized(name).as_str(),
        "me" | "i" | "myself" | "owner" | "나" | "저" | "본인" | "제가" | "저는" | "제"
    )
}

fn owner_voice_name(name: &str, owners: &[String]) -> bool {
    self_word(name)
        || owners
            .iter()
            .any(|owner| super::super::people_identity::full_assignment(name, owner))
}

fn existing_person(
    s: &Meetings,
    roster: &[super::Participant],
    owners: &[String],
    name: &str,
) -> super::Result<arca_brain::PersonLookup> {
    use arca_brain::PersonLookup;
    let owner = &s.chat.memory.owner;
    if self_word(name) {
        return Ok(PersonLookup::Known(owner.clone()));
    }
    match notes::assignment(s, roster, name, owners)? {
        notes::Attendee::Known(id) => Ok(PersonLookup::Known(id)),
        notes::Attendee::Ambiguous => Ok(PersonLookup::Ambiguous),
        notes::Attendee::Absent => s
            .brain()
            .person_by_name(name, (owner, candidate(name, owners)))
            .map_err(notes::brain_error),
    }
}

fn shares_voice_name(name: &str, other: &str) -> bool {
    use super::super::people_identity::{exact_assignment, given_assignment};
    exact_assignment(name, other) || given_assignment(name, other)
}

fn is_owner_given(name: &str, owners: &[String]) -> bool {
    use super::super::people_identity::{full_assignment, given_assignment};
    owners.iter().any(|owner| given_assignment(name, owner))
        && !owners.iter().any(|owner| full_assignment(name, owner))
}

pub(super) struct Voices<'a> {
    pub meeting: super::Uuid,
    pub turns: &'a [(String, Option<String>)],
    pub segments: &'a [Segment],
}

impl Voices<'_> {
    fn has_namesake(&self, name: &str, owners: &[String], except: Option<&str>) -> bool {
        let mut found = except;
        for (id, label) in self.turns {
            if id.starts_with("source:")
                || !label.as_deref().is_some_and(|label| {
                    shares_voice_name(name, label) || owner_voice_name(label, owners)
                })
            {
                continue;
            }
            if found.is_some_and(|voice| voice != id.as_str()) {
                return true;
            }
            found = Some(id.as_str());
        }
        false
    }

    fn has_system_only_name(&self, name: &str) -> bool {
        self.turns.iter().any(|(id, label)| {
            !id.starts_with("source:")
                && label
                    .as_deref()
                    .is_some_and(|label| shares_voice_name(name, label))
                && self.system_only(id)
        })
    }

    fn system_only(&self, id: &str) -> bool {
        let mut lines = self
            .segments
            .iter()
            .zip(self.turns)
            .filter(|(_, turn)| turn.0 == id)
            .map(|(segment, _)| Line::from(segment).channel);
        lines.next() == Some(Channel::System) && lines.all(|channel| channel == Channel::System)
    }
}

fn competing_person(
    s: &Meetings,
    roster: &[super::Participant],
    owners: &[String],
    name: &str,
) -> super::Result<bool> {
    use super::super::people_identity::{exact_assignment, full_assignment, given_assignment};
    let owner = &s.chat.memory.owner;
    let shares_name = |other: &str| shares_voice_name(name, other);
    for person in roster.iter().filter(|p| shares_name(&p.name)) {
        if let Some(id) = &person.person_id
            && s.brain().canonical_id(id).map_err(notes::brain_error)? == *owner
        {
            continue;
        }
        if person.email.is_some()
            || person.confirmed
            || !(person.transcript_only() && exact_assignment(name, &person.name)
                || person.person_id.is_none()
                    && owners.iter().any(|o| full_assignment(&person.name, o)))
        {
            return Ok(true);
        }
    }
    s.brain()
        .other_person_matches_name(
            owner,
            shares_name,
            |label, device, command, event, meeting| {
                use super::super::brain::{DEVICE, person_commit};
                if device != DEVICE
                    || !exact_assignment(name, label)
                    || given_assignment(name, label)
                {
                    return false;
                }
                let Ok(id) = super::Uuid::parse_str(meeting) else {
                    return false;
                };
                let row = super::participants::name_row_id(id, label);
                if person_commit(label, None, &format!("{event}/{row}")).command_id != command {
                    return false;
                }
                // Older releases used the same creation key for all roster sources.
                // Keep surviving calendar and manual evidence from that recording.
                !s.get(id)
                    .ok()
                    .and_then(|m| m.participants)
                    .into_iter()
                    .flatten()
                    .any(|p| exact_assignment(label, &p.name) && !p.transcript_only())
            },
        )
        .map_err(notes::brain_error)
}

pub(super) fn discard_owner_rows(
    s: &Meetings,
    m: &mut super::Meeting,
    owners: &[String],
    turns: &[(String, Option<String>)],
) -> super::Result<()> {
    let Some(roster) = &mut m.participants else {
        return Ok(());
    };
    let voices = Voices {
        meeting: m.id,
        segments: &m.segments,
        turns,
    };
    let mut keep = Vec::with_capacity(roster.len());
    for row in roster.iter() {
        let remove = row.transcript_only()
            && is_owner_given(&row.name, owners)
            && !voices.has_namesake(&row.name, owners, None)
            && !voices.has_system_only_name(&row.name)
            && !competing_person(s, roster, owners, &row.name)?;
        keep.push(!remove);
    }
    let mut keep = keep.into_iter();
    roster.retain(|_| keep.next().unwrap_or(true));
    Ok(())
}

fn voice_person_lookup(
    s: &Meetings,
    roster: &[super::Participant],
    owners: &[String],
    voices: &Voices<'_>,
    id: &str,
    name: &str,
) -> super::Result<arca_brain::PersonLookup> {
    use arca_brain::PersonLookup;
    if is_owner_given(name, owners) {
        if voices.system_only(id)
            || voices.has_namesake(name, owners, Some(id))
            || competing_person(s, roster, owners, name)?
        {
            return Ok(PersonLookup::Ambiguous);
        }
        return Ok(PersonLookup::Known(s.chat.memory.owner.clone()));
    }
    existing_person(s, roster, owners, name)
}

fn agrees(
    s: &Meetings,
    roster: &[super::Participant],
    owners: &[String],
    voice: (&str, &arca_brain::PersonLookup),
    proposal: Option<&str>,
    ordinal: Option<usize>,
) -> super::Result<bool> {
    use arca_brain::PersonLookup;
    let Some(proposal) = proposal else {
        return Ok(true);
    };
    if let Some(number) = voice_number(proposal) {
        return Ok(ordinal == Some(number));
    }
    if notes::anonymous_name(s, roster, proposal)? {
        return Ok(true);
    }
    if matches!(voice.1, PersonLookup::Known(id) if id == &s.chat.memory.owner)
        && (super::super::people_identity::exact_assignment(voice.0, proposal)
            || voice.0 == "Me" && is_owner_given(proposal, owners))
    {
        return Ok(true);
    }
    let proposed = existing_person(s, roster, owners, proposal)?;
    match (voice.1, proposed) {
        (PersonLookup::Known(voice), PersonLookup::Known(proposed)) => {
            let canonical = |id: &str| s.brain().canonical_id(id).map_err(notes::brain_error);
            Ok(canonical(voice)? == canonical(&proposed)?)
        }
        (PersonLookup::Absent, PersonLookup::Absent) => Ok(
            super::super::people_identity::exact_assignment(voice.0, proposal),
        ),
        _ => Ok(false),
    }
}

pub(super) fn named_person(
    s: &Meetings,
    roster: &[super::Participant],
    owners: &[String],
    voices: &Voices<'_>,
    voice: Option<(&str, &str)>,
    proposal: (Option<&str>, Option<usize>),
) -> super::Result<Option<String>> {
    use arca_brain::PersonLookup;
    let Some((id, name)) = voice.filter(|(_, name)| !name.trim().is_empty()) else {
        return Ok(None);
    };
    if notes::anonymous_name(s, roster, name)? {
        return Ok(None);
    }
    let person = voice_person_lookup(s, roster, owners, voices, id, name)?;
    if person == PersonLookup::Ambiguous
        || !agrees(s, roster, owners, (name, &person), proposal.0, proposal.1)?
    {
        return Ok(None);
    }
    match person {
        PersonLookup::Known(id) => Ok(Some(id)),
        PersonLookup::Absent => notes::voice_person(s, roster, name, owners),
        PersonLookup::Ambiguous => Ok(None),
    }
}

pub(super) fn reconcile_voice(
    s: &Meetings,
    meeting: (&Voices<'_>, &[super::Participant], &[String]),
    row: &arca_brain::Promise,
    state: (&mut Option<String>, &mut Option<String>),
    voice: Option<(&str, &str)>,
    proposal: (Option<&str>, Option<usize>),
) -> super::Result<String> {
    let (voices, roster, owners) = meeting;
    let name = voice.map(|(_, name)| name);
    let (voice_promisor, voice_name) = state;
    let brain = s.brain();
    let current = &row.promisor_id;
    if !matches!(row.status, PromiseStatus::Open | PromiseStatus::Snoozed) {
        return Ok(current.clone());
    }
    let entity = brain.get_entity(current).map_err(notes::brain_error)?;
    let unassigned = entity.kind == EntityKind::Topic && entity.display_name == "Unassigned";
    if voice.is_none() || (voice_name.is_some() && voice_name.as_deref() == name) {
        if unassigned && voice_name.is_none() {
            ask(brain, &row.id, UNCLEAR)?;
        }
        return Ok(current.clone());
    }
    let canonical = |id: &str| brain.canonical_id(id).map_err(notes::brain_error);
    let followed = if let (Some(person), Some(_)) = (voice_promisor.as_deref(), voice_name.as_ref())
    {
        canonical(person)? == canonical(current)?
    } else {
        false
    };
    if !unassigned && !followed {
        return Ok(current.clone());
    }
    if unassigned && !ask(brain, &row.id, UNCLEAR)? {
        return Ok(current.clone());
    }
    let named = if followed {
        named_person(s, roster, owners, voices, voice, (None, None))?
    } else {
        named_person(s, roster, owners, voices, voice, proposal)?
    };
    let command = notes::commit(
        &format!("ownership/{}/voice/{}", row.id, super::Uuid::new_v4()),
        name.unwrap_or_default(),
    );
    if let Some(person) = named {
        let nobody = (canonical(&row.beneficiary_id)? == canonical(&person)?)
            .then(|| notes::participants_topic(brain, voices.meeting))
            .transpose()?;
        let same_page = canonical(current)? == canonical(&person)?;
        let stored = if same_page { current.clone() } else { person };
        let reviewing = brain
            .list_open_reviews(Some(KIND))
            .map_err(notes::brain_error)?
            .iter()
            .any(|review| review.target_id == row.id);
        if reviewing {
            brain
                .answer_promise_reviews(
                    &command,
                    std::slice::from_ref(&row.id),
                    Some(&stored),
                    nobody.as_deref(),
                )
                .map_err(notes::brain_error)?;
        } else if !same_page {
            brain
                .change_voice_promisor(&command, &row.id, &stored, nobody.as_deref())
                .map_err(notes::brain_error)?;
        }
        if !same_page || voice_promisor.is_none() {
            *voice_promisor = Some(stored.clone());
        }
        *voice_name = name.map(str::to_owned);
        return Ok(stored);
    }
    if followed {
        let clear = name == Some("");
        let target = if clear {
            self::unassigned(brain)?
        } else {
            current.clone()
        };
        brain
            .reopen_promise_owner_review(&command, &row.id, &target, UNCLEAR)
            .map_err(notes::brain_error)?;
        if clear {
            *voice_promisor = Some(target.clone());
        }
        *voice_name = name.map(str::to_owned);
        return Ok(target);
    }
    Ok(current.clone())
}

#[derive(Deserialize, Serialize)]
struct NoteRecovery {
    retries: u8,
    failed: Vec<super::Uuid>,
}

/// Scan once. On a later start, only retry the meetings that could not be recovered.
pub(super) fn recover_notes(s: &Meetings) -> super::Result<()> {
    let marker = s.dir.join("promise-note-recovery-v1.json");
    if marker.try_exists()? {
        let value: serde_json::Value = super::read(&marker)?;
        if value == true {
            return Ok(());
        }
        let mut pending: NoteRecovery = serde_json::from_value(value)
            .map_err(|_| super::Failure("invalid ownership recovery marker"))?;
        if pending.retries >= 3 || pending.failed.is_empty() {
            return Ok(());
        }
        pending.retries += 1;
        // Count an interrupted retry as an attempt.
        super::write(&marker, &pending)?;
        pending.failed.retain(|id| {
            let result = if s.folder(*id).exists() {
                s.get(*id).and_then(|m| recover_meeting(s, m))
            } else {
                Ok(())
            };
            result.is_err()
        });
        return super::write(&marker, &pending);
    }
    let cutoff = super::now() - 30 * 24 * 60 * 60 * 1000;
    let brain = s.brain();
    let open_reviews = s
        .chat
        .memory
        .review_ids()
        .ok_or(super::Failure("could not read ownership questions"))?;
    let unassigned = brain
        .list_promises(None)
        .map_err(notes::brain_error)?
        .into_iter()
        .filter(|p| {
            matches!(p.status, PromiseStatus::Open | PromiseStatus::Snoozed)
                && !open_reviews.contains(&p.id)
        })
        .filter(|p| {
            brain
                .get_entity(&p.promisor_id)
                .is_ok_and(|e| e.kind == EntityKind::Topic && e.display_name == "Unassigned")
        })
        .map(|p| p.id)
        .collect::<std::collections::HashSet<_>>();
    let mut meetings = Vec::new();
    let mut failed = Vec::new();
    for id in s.ids()? {
        let Ok(m) = s.get(id) else {
            eprintln!("Arca meetings: could not load {id} for ownership recovery");
            failed.push(id);
            continue;
        };
        if m.created_at >= cutoff
            && !m.is_swift_import()
            && matches!(m.phase, super::Phase::Complete)
            && let Some(note) = m.notes.as_ref()
            && note.promises.iter().any(|p| {
                p.receipt.is_none() || p.receipt.as_ref().is_some_and(|id| unassigned.contains(id))
            })
        {
            meetings.push(m);
        }
    }
    meetings.sort_by_key(|m| std::cmp::Reverse((m.created_at, m.id)));
    for m in meetings {
        let id = m.id;
        if recover_meeting(s, m).is_err() {
            eprintln!("Arca meetings: could not recover ownership for {id}");
            failed.push(id);
        }
    }
    super::write(&marker, &NoteRecovery { retries: 0, failed })
}

fn recover_meeting(s: &Meetings, mut m: super::Meeting) -> super::Result<()> {
    if m.created_at >= super::now() - 30 * 24 * 60 * 60 * 1000
        && !m.is_swift_import()
        && matches!(m.phase, super::Phase::Complete)
        && m.notes.is_some()
    {
        notes::persist(s, &mut m)?;
        s.save(&m)?;
    }
    Ok(())
}

pub(super) fn backfill(s: &Meetings) -> super::Result<()> {
    let names = names(s);
    let marker = s.dir.join("promise-ownership-v1.json");
    if names.is_empty() || marker.exists() {
        return Ok(());
    }
    let brain = s.brain();
    let mut complete = true;
    for p in brain.list_promises(None).map_err(notes::brain_error)? {
        if !matches!(p.status, PromiseStatus::Open | PromiseStatus::Snoozed)
            || p.promisor_id == s.chat.memory.owner
        {
            continue;
        }
        let Some((id, _)) = p.commitment_key.split_once("/promise/") else {
            continue;
        };
        let Ok(id) = super::Uuid::parse_str(id) else {
            continue;
        };
        let Ok(person) = brain.get_entity(&p.promisor_id) else {
            complete = false;
            continue;
        };
        if person.kind != EntityKind::Person || !candidate(&person.display_name, &names) {
            continue;
        }
        // An answer that names somebody with the owner's name is still the answer.
        match brain.review_resolved(KIND, &p.id) {
            Ok(false) => (),
            Ok(true) => continue,
            Err(_) => {
                complete = false;
                continue;
            }
        }
        // A deleted recording leaves its promises, and nothing to judge them by.
        if matches!(s.folder(id).join("meeting.json").try_exists(), Ok(false)) {
            continue;
        }
        let Ok(meeting) = s.get(id) else {
            complete = false;
            continue;
        };
        if meeting.is_swift_import() || !super::sync::locally_authored(&meeting) {
            continue;
        }
        let lines: Vec<_> = meeting.segments.iter().map(Line::from).collect();
        let cited = match p.source_span {
            SourceSpan::Audio { start_ms, end_ms } => {
                let mut matches = meeting
                    .segments
                    .iter()
                    .filter(|seg| seg.start_ms == start_ms && seg.end_ms == end_ms);
                let first = matches.next();
                first.filter(|_| matches.next().is_none()).map(Line::from)
            }
            _ => None,
        };
        let who = match decide(&person.display_name, &names, cited, &lines, None) {
            Decision::Mine => s.chat.memory.owner.clone(),
            Decision::Ask(reason) => {
                match ask(brain, &p.id, reason) {
                    Ok(true) => (),
                    Ok(false) => continue,
                    Err(error) => {
                        complete = false;
                        eprintln!(
                            "Arca meetings: could not open ownership review for {} ({})",
                            p.id, error.0
                        );
                        continue;
                    }
                }
                match unassigned(brain) {
                    Ok(id) => id,
                    Err(error) => {
                        complete = false;
                        eprintln!("Arca meetings: could not create Unassigned ({})", error.0);
                        continue;
                    }
                }
            }
        };
        if let Err(error) = brain
            .change_promisor(
                &notes::commit(&format!("ownership/{}/backfill", p.id), &who),
                &p.id,
                &who,
            )
            .map_err(notes::brain_error)
        {
            complete = false;
            eprintln!(
                "Arca meetings: could not backfill promise {} ({})",
                p.id, error.0
            );
        }
    }
    if complete {
        super::write(&marker, &true)
    } else {
        Ok(())
    }
}

impl<'a> From<&'a Segment> for Line<'a> {
    fn from(segment: &'a Segment) -> Self {
        Self {
            text: &segment.text,
            channel: match super::speakers::source(segment.channel.as_deref()) {
                super::speakers::Fallback::Microphone => Channel::Microphone,
                super::speakers::Fallback::System => Channel::System,
                _ => Channel::Other,
            },
            at_ms: segment.start_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Decision {
    Mine,
    Ask(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Channel {
    Microphone,
    System,
    Other,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Line<'a> {
    pub text: &'a str,
    pub channel: Channel,
    pub at_ms: i64,
}

/// Decide whether a cited promise was spoken by the account owner.
/// `owner_voice` is supplied by the speaker-number pipeline when available.
pub(super) fn decide(
    who: &str,
    owner_names: &[String],
    cited: Option<Line<'_>>,
    lines: &[Line<'_>],
    owner_voice: Option<bool>,
) -> Decision {
    if who.trim().is_empty() || !candidate(who, owner_names) {
        return Decision::Ask("the promise names someone else");
    }
    if !crate::desktop_chat::agent_loop::only_owner(who, owner_names) {
        return Decision::Ask("the promise names several people");
    }
    let Some(cited) = cited else {
        return Decision::Ask("the promise has no cited line");
    };
    let normalized_citation = normalized(cited.text);
    if cited.channel == Channel::System || owner_voice == Some(false) {
        return Decision::Ask("the cited line does not establish the owner's voice");
    }
    if owner_voice == Some(true) {
        return Decision::Mine;
    }
    if cited.channel != Channel::Microphone {
        return Decision::Ask("the cited line has no microphone channel");
    }
    if normalized_citation.len() < 8 {
        return Decision::Ask("the cited line is too short to prove");
    }
    let system = lines.iter().filter(|line| line.channel == Channel::System);
    let microphone_count = lines
        .iter()
        .filter(|line| line.channel == Channel::Microphone)
        .count();
    let distinct = system
        .map(|line| normalized(line.text))
        .filter(|line| line.len() >= 8)
        .collect::<std::collections::HashSet<_>>()
        .len();
    let call = distinct >= 20
        && microphone_count > 0
        && (distinct as f64 / microphone_count as f64) >= 0.15;
    if !call {
        return Decision::Ask("the recording does not prove a separate call");
    }
    if lines.iter().any(|line| {
        line.channel == Channel::System
            && normalized(line.text).len() >= 6
            && line.at_ms.abs_diff(cited.at_ms) <= 30_000
            && echo(&normalized_citation, &normalized(line.text))
    }) {
        return Decision::Ask("the microphone line is echoed from the system channel");
    }
    Decision::Mine
}

/// A phone can label every speaker with the owner's name when separation
/// fails. Long single-label conversations often contain somebody else's words.
const MAX_PHONE_SECONDS: f64 = 10.0 * 60.0;

pub(super) fn phone_evidence(
    wire: &serde_json::Value,
    items: &[serde_json::Value],
    owners: &[String],
) -> Decision {
    if !wire["duration"]
        .as_f64()
        .is_some_and(|d| (0.0..=MAX_PHONE_SECONDS).contains(&d))
    {
        return Decision::Ask("the phone recording is missing a duration or exceeds ten minutes");
    }
    let mut label = None;
    let mut speaker_name = None;
    for turn in wire["segments"].as_array().into_iter().flatten() {
        let Some(name) = ["speakerKey", "speakerName"]
            .iter()
            .find_map(|key| turn[*key].as_str().map(str::trim).filter(|s| !s.is_empty()))
        else {
            return Decision::Ask("a phone line has no speaker label");
        };
        if turn["speakerName"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .is_some_and(|name| speaker_name.replace(name).is_some_and(|old| old != name))
            || label.replace(name).is_some_and(|previous| previous != name)
        {
            return Decision::Ask("the phone recording has several speakers");
        }
    }
    if label.is_none() {
        return Decision::Ask("the phone recording has no speaker labels");
    }
    if (!wire["participants"].is_null() && !wire["participants"].is_array())
        || wire["participants"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| {
                p["name"].as_str().is_none_or(|name| {
                    name.trim().is_empty()
                        || !crate::desktop_chat::agent_loop::only_owner(name, owners)
                })
            })
        || items.iter().any(|item| {
            item["assigneeName"]
                .as_str()
                .is_some_and(|name| !crate::desktop_chat::agent_loop::only_owner(name, owners))
        })
    {
        return Decision::Ask("the phone recording names another person");
    }
    Decision::Mine
}

fn normalized(text: &str) -> Vec<char> {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn echo(a: &[char], b: &[char]) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    // Each character in a matching block of three or more is in a matching trigram.
    let trigrams: std::collections::HashSet<_> = long.windows(3).collect();
    let mut covered = 0;
    let mut end = 0;
    for (i, window) in short.windows(3).enumerate() {
        if trigrams.contains(window) {
            covered += i + 3 - end.max(i);
            end = i + 3;
        }
    }
    covered * 5 >= short.len() * 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        vec!["Dana Lee".into()]
    }
    fn call_lines() -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for i in 0..20 {
            lines.push(Line {
                text: Box::leak(format!("system evidence line number {i}").into_boxed_str()),
                channel: Channel::System,
                at_ms: i * 100,
            });
        }
        lines.push(Line {
            text: "I will send the draft tomorrow",
            channel: Channel::Microphone,
            at_ms: 10_000,
        });
        lines
    }

    #[test]
    fn repeated_system_lines_do_not_make_a_call() {
        let lines = (0..30)
            .map(|_| Line {
                text: "invented silence line",
                channel: Channel::System,
                at_ms: 0,
            })
            .collect::<Vec<_>>();
        assert!(matches!(
            decide(
                "Dana",
                &names(),
                Some(Line {
                    text: "I will do it",
                    channel: Channel::Microphone,
                    at_ms: 0
                }),
                &lines,
                None
            ),
            Decision::Ask(_)
        ));
    }

    #[test]
    fn echo_at_23_seconds_and_deliberate_repetition_need_review() {
        let lines = call_lines();
        for (offset, expected) in [(23_000, false), (31_000, true), (5_000, false)] {
            let mut sample = lines.clone();
            let cited = sample[20];
            sample.push(Line {
                channel: Channel::System,
                at_ms: cited.at_ms - offset,
                ..cited
            });
            assert_eq!(
                decide("Dana", &names(), Some(cited), &sample, None) == Decision::Mine,
                expected
            );
        }
    }

    #[test]
    fn microphone_line_is_mine_and_echo_is_not() {
        let lines = call_lines();
        assert_eq!(
            decide("Dana", &names(), Some(lines[20]), &lines, None),
            Decision::Mine
        );
        let mut echoed = lines.clone();
        echoed.push(Line {
            text: "I will send the draft tomorrow",
            channel: Channel::System,
            at_ms: 10_100,
        });
        assert!(matches!(
            decide("Dana", &names(), Some(echoed[20]), &echoed, None),
            Decision::Ask(_)
        ));
    }

    #[test]
    fn a_shared_promise_is_not_the_owners_alone() {
        let lines = call_lines();
        for who in ["Dana Lee, Sam", "Dana and Sam", "나, 지현"] {
            assert_eq!(
                decide(who, &names(), Some(lines[20]), &lines, Some(true)),
                Decision::Ask("the promise names several people"),
                "{who}"
            );
        }
        assert_eq!(
            decide("Me", &names(), Some(lines[20]), &lines, None),
            Decision::Mine
        );
    }

    #[test]
    fn short_lines_require_positive_voice_evidence() {
        let lines = call_lines();
        let short = Line {
            text: "yes",
            ..lines[20]
        };
        assert_eq!(
            decide("Dana", &names(), Some(short), &lines, Some(true)),
            Decision::Mine
        );
        assert!(matches!(
            decide("Dana", &names(), Some(short), &lines, None),
            Decision::Ask(_)
        ));
        assert!(matches!(
            decide("Dana", &names(), Some(lines[20]), &lines, Some(false)),
            Decision::Ask(_)
        ));
    }
}
