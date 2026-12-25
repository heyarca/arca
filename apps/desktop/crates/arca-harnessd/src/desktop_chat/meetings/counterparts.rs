//! Who each promise of a meeting is owed to, and what naming a voice changes.
//!
//! A person was there when somebody said so: the owner named their voice or corrected the roster,
//! or the transcript shows them taking part. An invitation is not attendance. Only a talk between
//! two people fills in the other side by itself. How a side came to be is kept with the promise in
//! the ledger, so what this Mac worked out can be taken back and what a person said cannot.
//!
//! Only recordings made on this Mac, and only names given here. The phone keeps the transcript,
//! the names and the to-dos of its own recordings, and it can put one name on every line. There
//! the owner chooses the other side.
use super::super::idle::FromPhone;
use super::*;
use actions::local_only;
use arca_brain::{BrainError, EntityKind, Promise as Entry, PromiseSides, PromiseStatus};
use axum::Extension;
use notes::identity::same_person;
use notes::{brain_error, directory, person};
use participants::normalized;
use speakers::Voice;
use std::collections::{BTreeMap, BTreeSet};

/// Fewer turns than this is a greeting, not a conversation.
const TALKED: usize = 6;

#[derive(Clone, Copy, PartialEq)]
enum Told {
    Me,
    /// An index into `Room::others`.
    Other(usize),
    /// A name several people here share, or a line that is not its voice's.
    Unclear,
}

struct Known {
    name: String,
    row: Option<usize>,
}

struct Room {
    voices: Vec<Voice>,
    /// Who said each line, where somebody told.
    told: Vec<Option<Told>>,
    /// Everybody else who was there.
    others: Vec<Known>,
    /// Invited or guessed, and nothing says they came.
    guests: Vec<String>,
    /// Every track with words had its voices told apart, and no line is called by another name.
    apart: bool,
}

impl Room {
    fn read(s: &Meetings, m: &Meeting) -> Result<Self> {
        let owner = ownership::names(s);
        let voices = speakers::voices(s, m)?;
        let rows = m.participants.iter().flatten().enumerate();
        let rows: Vec<_> = rows
            .map(|(i, row)| (i, row, normalized(&row.name)))
            .filter(|(_, row, name)| !name.is_empty() && !ownership::candidate(&row.name, &owner))
            .collect();
        let mut others: Vec<Known> = rows
            .iter()
            .filter(|(_, row, _)| row.attended())
            .map(|(i, row, _)| Known {
                name: row.name.trim().into(),
                row: Some(*i),
            })
            .collect();
        let told = voices
            .iter()
            .map(|voice| {
                if voice.doubted {
                    return Some(Told::Unclear);
                }
                if voice.mine {
                    return Some(Told::Me);
                }
                let name = voice.name.as_deref()?.trim();
                if ownership::candidate(name, &owner) {
                    let only = crate::desktop_chat::agent_loop::only_owner(name, &owner);
                    return only.then_some(Told::Me);
                }
                let key = normalized(name);
                // "서연" who spoke is the invited "이서연".
                let mut same: Vec<_> = rows.iter().filter(|(_, _, n)| *n == key).collect();
                if same.is_empty() {
                    same = rows
                        .iter()
                        .filter(|(_, _, n)| same_person(n, &key))
                        .collect();
                }
                let (known, row) = match same.as_slice() {
                    [(i, row, _)] => (
                        others.iter().position(|o| o.row == Some(*i)),
                        Some((*i, row.name.trim())),
                    ),
                    [] => (
                        others
                            .iter()
                            .position(|o| o.row.is_none() && normalized(&o.name) == key),
                        None,
                    ),
                    _ => return Some(Told::Unclear),
                };
                Some(Told::Other(known.unwrap_or_else(|| {
                    others.push(Known {
                        name: row.map_or(name, |(_, name)| name).into(),
                        row: row.map(|(i, _)| i),
                    });
                    others.len() - 1
                })))
            })
            .collect();
        let guests = rows
            .iter()
            .filter(|(i, _, _)| others.iter().all(|o| o.row != Some(*i)))
            .map(|(_, row, _)| row.name.trim().to_owned())
            .collect();
        let track = |i: usize| speakers::source(m.segments[i].channel.as_deref());
        let lines = 0..voices.len();
        let placed = |t| {
            lines
                .clone()
                .any(|i| track(i) == t && voices[i].number.is_some())
        };
        let apart = lines
            .clone()
            .all(|i| placed(track(i)) && !voices[i].elsewhere);
        Ok(Self {
            apart,
            voices,
            told,
            others,
            guests,
        })
    }

    fn heard(&self) -> BTreeSet<&str> {
        let placed = self.voices.iter().filter(|voice| voice.number.is_some());
        placed.map(|voice| voice.id.as_str()).collect()
    }

    /// The one other person of a talk between two.
    fn only_other(&self) -> Option<usize> {
        // Two voices with one name are a voice that was split, and hide whoever else spoke.
        let one_voice = |who: Told| {
            let lines = self.voices.iter().zip(&self.told);
            let ids = lines.filter(|(_, told)| **told == Some(who));
            ids.map(|(voice, _)| &voice.id)
                .collect::<BTreeSet<_>>()
                .len()
                <= 1
        };
        (self.others.len() == 1
            && self.guests.is_empty()
            && self.apart
            && self.heard().len() == 2
            && !self.told.contains(&Some(Told::Unclear))
            && one_voice(Told::Me)
            && one_voice(Told::Other(0)))
        .then_some(0)
    }

    /// The page of somebody who was there.
    fn page(&self, s: &Meetings, m: &Meeting, who: usize) -> Result<String> {
        let brain = s.brain();
        let known = &self.others[who];
        let row = known.row.and_then(|i| m.participants.as_ref()?.get(i));
        if let Some(row) = row
            && let Some(id) = &row.person_id
        {
            let id = brain.canonical_id(id).map_err(brain_error)?;
            // A corrected row without an address keeps the page of the name it had before.
            let kept = brain.get_entity(&id).is_ok_and(|page| {
                let (page, name) = (normalized(&page.display_name), normalized(&row.name));
                row.email.is_some() || page == name || same_person(&page, &name)
            });
            if kept {
                return Ok(id);
            }
        }
        person(brain, &mut directory(s)?, &known.name)
    }
}

fn open(entry: &Entry) -> bool {
    matches!(entry.status, PromiseStatus::Open | PromiseStatus::Snoozed)
}

fn ledger(s: &Meetings, id: Uuid) -> Result<BTreeMap<String, Entry>> {
    let own = format!("{id}/");
    let rows = s.brain().list_promises(None).map_err(brain_error)?;
    Ok(rows
        .into_iter()
        .filter(|entry| entry.commitment_key.starts_with(&own))
        .map(|entry| (entry.commitment_key.clone(), entry))
        .collect())
}

/// Brings this meeting's promises in line with who is known to have been there. Runs under the
/// meetings worker, and changes nothing the second time. True when the note itself changed.
pub(super) fn settle(s: &Meetings, m: &mut Meeting) -> Result<bool> {
    if m.is_swift_import() || !sync::locally_authored(m) {
        return Ok(false);
    }
    // Unreadable speaker labels must not keep a note from being saved.
    let Ok(room) = Room::read(s, m) else {
        return Ok(false);
    };
    let (id, brain) = (m.id, s.brain());
    let me = s.chat.memory.owner.clone();
    let mut spoke = BTreeMap::new();
    let mut noted = false;
    if m.notes.is_some() {
        let entries = ledger(s, id)?;
        // The phone can have changed, given away or removed an item that is not filed yet.
        let items = sync::items(m);
        for i in 0..m.notes.as_ref().map_or(0, |n| n.promises.len()) {
            let key = format!("{id}/promise/{i}");
            let p = &m.notes.as_ref().unwrap().promises[i];
            let told = room.told.get(p.segment).copied().flatten();
            let receipt = match (&p.receipt, entries.get(&key)) {
                (Some(receipt), _) => receipt.clone(),
                // Written before the meeting could be saved.
                (None, Some(entry)) => {
                    notes::keep_receipt(m, i, entry.id.clone());
                    noted = true;
                    entry.id.clone()
                }
                (None, None) if notes::anonymous(&p.who) => {
                    let name = match told {
                        Some(Told::Me) => None,
                        Some(Told::Other(who)) => Some(normalized(&room.others[who].name)),
                        _ => continue,
                    };
                    // Part of a name can be somebody else's, and a shared item is not one person's.
                    let Some(item) = sync::item(&items, m, i).filter(|item| {
                        let who = item["assigneeName"].as_str().unwrap_or_default();
                        normalized(who) == normalized(&p.who)
                            || name.as_ref().map_or_else(
                                || speakers::own(s, who),
                                |name| normalized(who) == *name,
                            )
                    }) else {
                        continue;
                    };
                    noted = true;
                    notes::file_unclear(s, m, i, &key, item)?
                }
                _ => continue,
            };
            spoke.insert(receipt, told);
        }
    }

    let known = brain.promise_sides().map_err(brain_error)?;
    let entries = ledger(s, id)?;
    let other = room.only_other();
    if !entries.values().any(open) {
        return Ok(noted);
    }
    let told = spoke.values().any(Option::is_some);
    if !told && other.is_none() && !entries.values().any(|e| known.contains_key(&e.id)) {
        return Ok(noted);
    }
    let nobody = notes::participants_topic(brain, id)?;
    let unclear = ownership::unassigned(brain)?;
    let other = other.map(|who| room.page(s, m, who)).transpose()?;
    for entry in entries.values().filter(|entry| open(entry)) {
        let before = known.get(&entry.id).cloned().unwrap_or_default();
        let mut sides = before.clone();
        let from = brain
            .canonical_id(&entry.promisor_id)
            .map_err(brain_error)?;
        let owed = brain
            .canonical_id(&entry.beneficiary_id)
            .map_err(brain_error)?;
        let told = spoke.get(&entry.id).copied().flatten();
        let said = match told {
            Some(Told::Me) => Some(me.clone()),
            Some(Told::Other(who)) => Some(room.page(s, m, who)?),
            Some(Told::Unclear) | None => None,
        };
        // Nobody answered whose it is; the recording alone made it the owner's.
        let guessed = from == me
            && !sides.voiced
            && !brain
                .review_resolved(ownership::KIND, &entry.id)
                .map_err(brain_error)?;
        let promisor = match said {
            Some(who) if sides.voiced || guessed || from == unclear => {
                sides.voiced |= who != from;
                who
            }
            None if sides.voiced || guessed && told == Some(Told::Unclear) => {
                sides.voiced = false;
                unclear.clone()
            }
            _ => from,
        };
        if sides.meant.is_none() && !sides.filled && owed != nobody {
            sides.meant = Some(owed);
        }
        let to = match &sides.meant {
            Some(meant) if *meant == promisor => nobody.clone(),
            Some(meant) => meant.clone(),
            None => match &other {
                Some(other) if promisor == me => other.clone(),
                Some(other) if promisor == *other => me.clone(),
                _ => nobody.clone(),
            },
        };
        sides.filled = sides.meant.is_none() && to != nobody;
        if before.meant.is_none() && sides.meant.as_ref() == Some(&to) {
            // The promise itself says so.
            sides.meant = None;
        }
        if promisor == entry.promisor_id && to == entry.beneficiary_id && sides == before {
            continue;
        }
        let ask = (promisor == unclear && entry.promisor_id != unclear)
            .then_some("the voice it came from has no name");
        // A name can go back and forth, so every change is a commit of its own.
        let commit = notes::commit(&format!("{id}/counterparts/{}", Uuid::new_v4()), &entry.id);
        let was = (entry.promisor_id.as_str(), entry.beneficiary_id.as_str());
        match brain.set_promise_sides(&commit, &entry.id, was, (&promisor, &to), &sides, ask) {
            // Memory changed it in between. The next time settles it.
            Ok(_) | Err(BrainError::Conflict(_)) => {}
            Err(error) => return Err(brain_error(error)),
        }
    }
    Ok(noted)
}

/// The one voice worth asking about, while nobody else in the meeting is known.
pub(super) fn question(s: &Meetings, m: &Meeting) -> Value {
    ask(s, m).unwrap_or_default()
}

fn ask(s: &Meetings, m: &Meeting) -> Option<Value> {
    if m.notes.is_none()
        || m.is_swift_import()
        || !sync::locally_authored(m)
        || speakers::separating(s, m.id)
        || speakers::skipped(s, m.id)
    {
        return None;
    }
    let room = Room::read(s, m).ok()?;
    if !room.others.is_empty() || room.heard().len() < 2 {
        return None;
    }
    let noted = m.notes.iter().flat_map(|n| &n.promises);
    let cited: Vec<usize> = noted.map(|p| p.segment).collect();
    // On a call the other side is the one that did not come in through the microphone.
    let (_, mut lines) = room
        .heard()
        .into_iter()
        .filter_map(|id| {
            let lines: Vec<usize> = (0..m.segments.len())
                .filter(|&i| room.voices[i].id == id && room.told[i].is_none())
                .collect();
            let promised = lines.iter().filter(|i| cited.contains(i)).count();
            if promised == 0 && lines.len() < TALKED {
                return None;
            }
            let remote = lines
                .iter()
                .filter(|&&i| {
                    let channel = m.segments[i].channel.as_deref();
                    speakers::source(channel) == speakers::Fallback::System
                })
                .count();
            Some(((remote * 2 > lines.len(), promised, lines.len()), lines))
        })
        .max_by_key(|(weight, _)| *weight)?;
    // Something they promised says most about who it was, then whatever they said at length.
    lines.sort_by_key(|&i| {
        let length = m.segments[i].text.chars().count();
        std::cmp::Reverse((cited.contains(&i), length))
    });
    let segment = lines[0];
    let voice = &room.voices[segment];
    let mut candidates = room.guests;
    let mut seen = BTreeSet::new();
    candidates.retain(|name| seen.insert(normalized(name)));
    Some(
        json!({"speakerId": voice.id, "number": voice.number, "segment": segment,
        "quote": m.segments[segment].text, "candidates": candidates}),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct VoiceAnswer {
    revision: String,
    speaker_id: String,
    #[serde(flatten)]
    answer: Whose,
}

#[derive(Deserialize)]
#[serde(tag = "answer", rename_all = "camelCase")]
enum Whose {
    Me,
    Named { name: String },
    Unknown,
}

pub(super) async fn answer_voice(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<FromPhone>>,
    Json(input): Json<VoiceAnswer>,
) -> Result<Json<bool>> {
    local_only(phone)?;
    if s.get(id)?.is_swift_import() {
        return Err(Failure("an imported recording cannot be changed"));
    }
    let name = match input.answer {
        Whose::Unknown => {
            let _guard = s.worker.lock().await;
            let m = s.get(id)?;
            // An answer to an earlier question must not hide the one that is open now.
            if question(&s, &m)["speakerId"] != input.speaker_id {
                return Err(Failure("speaker transcript changed"));
            }
            speakers::skip(&s, id)?;
            return Ok(Json(true));
        }
        Whose::Me => None,
        Whose::Named { name } if name.trim().is_empty() => {
            return Err(Failure("invalid speaker name"));
        }
        Whose::Named { name } => Some(name),
    };
    speakers::name_voice(&s, id, &input.revision, input.speaker_id, name.as_deref())?;
    Ok(Json(true))
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "to", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(super) enum Side {
    Me,
    Nobody,
    Person { person_id: String },
    Named { person_name: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Choose {
    receipt: String,
    /// One user action; a retry of the same edit is the same commit.
    edit_id: String,
    /// Whoever the window showed, or null for nobody.
    expected: Option<String>,
    #[serde(flatten)]
    side: Side,
}

/// The owner says who a promise is owed to.
pub(super) async fn choose(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<FromPhone>>,
    Json(input): Json<Choose>,
) -> Result<Json<bool>> {
    local_only(phone)?;
    let _guard = s.worker.lock().await;
    let m = s.get(id)?;
    if m.is_swift_import() || !promises::receipts(&m).any(|receipt| receipt == input.receipt) {
        return Err(Failure("this promise does not belong to this meeting"));
    }
    if input.edit_id.trim().is_empty() || input.edit_id.len() > 128 {
        return Err(Failure("a correction needs its own edit identifier"));
    }
    let entries = ledger(&s, id)?;
    let entry = entries
        .values()
        .find(|entry| entry.id == input.receipt && open(entry))
        .ok_or(Failure("this promise is closed"))?;
    let brain = s.brain();
    let me = &s.chat.memory.owner;
    let commit = notes::commit(
        &format!("{id}/promise-to/{}/{}", entry.id, input.edit_id.trim()),
        &serde_json::to_string(&input.side).map_err(|_| Failure("invalid person"))?,
    );
    let replayed = brain.review_answer_replayed(&commit).map_err(brain_error)?;
    if replayed {
        return Ok(Json(true));
    }
    let shown = ownership::person_page(&s, &entry.beneficiary_id).map(|page| page.id);
    if shown != input.expected {
        return Err(Failure(
            "the promise changed; reopen the meeting and try again",
        ));
    }
    let to = match input.side {
        Side::Me => me.clone(),
        Side::Nobody => notes::participants_topic(brain, id)?,
        Side::Person { person_id } => {
            let person_id = brain.canonical_id(&person_id).map_err(brain_error)?;
            let entity = brain.get_entity(&person_id).map_err(brain_error)?;
            if entity.kind != EntityKind::Person || person_id == s.chat.memory.arca {
                return Err(Failure("choose another person"));
            }
            person_id
        }
        Side::Named { person_name } => {
            let name = person_name.trim();
            if name.is_empty() || name.chars().count() > 160 || name.contains(char::is_control) {
                return Err(Failure("enter another person's name"));
            }
            if ownership::candidate(name, &ownership::names(&s)) {
                me.clone()
            } else {
                person(brain, &mut directory(&s)?, name)?
            }
        }
    };
    if to == entry.promisor_id {
        return Err(Failure("choose another person"));
    }
    let known = brain.promise_sides().map_err(brain_error)?;
    let sides = PromiseSides {
        filled: false,
        meant: Some(to.clone()),
        ..known.get(&entry.id).cloned().unwrap_or_default()
    };
    let was = (entry.promisor_id.as_str(), entry.beneficiary_id.as_str());
    brain
        .set_promise_sides(&commit, &entry.id, was, (was.0, &to), &sides, None)
        .map_err(brain_error)?;
    Ok(Json(true))
}
