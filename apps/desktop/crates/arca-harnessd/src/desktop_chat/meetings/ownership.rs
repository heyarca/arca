//! Conservative ownership decisions for meeting promises.

use super::super::idle::FromPhone;
use super::{Meetings, Segment, notes};
use crate::desktop_chat::briefing::records;
use arca_brain::{BrainStore, EntityKind, PromiseStatus, SourceSpan};
use axum::{
    Extension, Json,
    extract::{Path, State},
};
use notes::{directory, person};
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
            let promise = review
                .strip_prefix("review/promise_owner/")
                .ok_or(super::Failure("invalid ownership question"))?;
            if !super::promises::receipts(&m).any(|p| p == promise) {
                return Err(super::Failure("question belongs to another recording"));
            }
            Ok(promise.to_owned())
        })
        .collect::<super::Result<_>>()?;
    let payload = serde_json::to_string(&input).map_err(|_| foreign)?;
    let command = notes::commit(
        &format!("{id}/ownership/{}", input.receipt_ids.join(",")),
        &payload,
    );
    let brain = s.brain();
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
                || candidate(name, &names(&s))
            {
                return Err(super::Failure("enter another person's name"));
            }
            // Reject stale requests before creating a person page. The transaction
            // below also checks every row, and recognizes a lost response.
            if brain
                .review_answer_replayed(&command)
                .map_err(notes::brain_error)?
            {
                return Ok(Json(true));
            }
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
            let mut people = directory(&s)?;
            Some(person(brain, &mut people, name)?)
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
    brain
        .answer_promise_reviews(&command, &ids, person_id.as_deref(), nobody.as_deref())
        .map_err(notes::brain_error)?;
    // Knowing who owes it can also tell who it is owed to.
    if super::counterparts::settle(&s, &mut m)? {
        s.save(&m)?;
    }
    Ok(Json(true))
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

/// Marks each item of the shown note with the ledger's answer and returns the open questions,
/// with the words they are about. The saved note and the phone's document stay as they are.
pub(super) fn project(
    s: &Meetings,
    heads: &super::promises::Heads,
    meeting: &mut serde_json::Value,
) -> serde_json::Value {
    use serde_json::json;
    let answers = Answers::read(s, heads);
    let reviews = s.brain().list_open_reviews(Some(KIND)).unwrap_or_default();
    let mut questions = vec![];
    let said = meeting["segments"].as_array().map_or(0, Vec::len) as u64;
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
        let to = heads
            .get(&id)
            .and_then(|head| person_page(s, &head.beneficiary));
        action["to"] = json!(to.map(|page| {
            let me = page.id == s.chat.memory.owner;
            json!({"id": page.id, "name": page.display_name, "me": me})
        }));
        if let Some(r) = reviews.iter().find(|r| r.target_id == id)
            && let Some(head) = heads.get(&id)
            && matches!(head.status.as_str(), "open" | "snoozed")
        {
            let question =
                json!({"id":r.id,"promiseId":id,"reason":r.reason,"action":action["what"]});
            let gone = action["segment"].as_u64().is_some_and(|at| at >= said);
            let span = if gone {
                SourceSpan::Record
            } else {
                head.span.clone()
            };
            questions.push((question, span));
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

/// The person behind one side of a promise. Nobody has a page of another kind.
pub(super) fn person_page(s: &Meetings, id: &str) -> Option<arca_brain::Entity> {
    let page = s.brain().get_entity(id).ok()?;
    (page.kind == EntityKind::Person).then_some(page)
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
            && line.at_ms.abs_diff(cited.at_ms) <= 8_000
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
