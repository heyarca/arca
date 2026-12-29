//! What the local Brain knows that a message may use: open commitments with their dates,
//! yesterday's diary entry and claims about the saved interests. Read only.

use super::BriefingSettings;
use super::evidence::{BriefingSource, SourceChannel};
use super::schedule::{self, Language};
use crate::desktop_chat::agent_loop::is_owner;
use arca_brain::{Promise, PromiseStatus};
use serde_json::Value;
use std::path::Path;

const EXCERPT_CHARS: usize = 240;
const DIARY_CHARS: usize = 1_500;
const MAX_INTEREST_KEYWORDS: usize = 20;
const MAX_CLAIMS_PER_KEYWORD: usize = 3;

/// One open commitment from the ledger.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::desktop_chat) struct Commitment {
    pub id: String,
    pub seq: i64,
    pub occurred_at: i64,
    pub meeting_id: Option<String>,
    /// A person on the other side of the owner's promise, or the person who owes the owner.
    pub counterpart: Option<String>,
    /// Its due date as stored; any change makes it news again.
    pub revision: String,
    /// When it falls due, or None when it has no date.
    pub at: Option<i64>,
    /// A date without a time: due when that day ends.
    pub day: Option<String>,
    pub what: String,
    /// Who owes it, as the ledger names them; empty for the owner.
    pub who: String,
    /// Whether the owner owes it. None while Arca does not know the owner's name.
    pub mine: Option<bool>,
    /// The recording or chat it came from.
    pub from: Option<String>,
}

fn due_revision(p: &Promise) -> String {
    schedule::due_revision_string(
        p.due_at,
        p.due_local_date.as_deref(),
        p.due_timezone.as_deref(),
    )
}

/// The instant a promise falls due, in epoch ms, or None when undated.
pub(in crate::desktop_chat) fn due_instant(p: &Promise) -> Option<i64> {
    if let Some(at) = p.due_at {
        return Some(at);
    }
    let date = p.due_local_date.as_deref()?;
    let tz = schedule::zone(p.due_timezone.as_deref().unwrap_or("UTC")).ok()?;
    schedule::local_date_end(date, &tz)
        .ok()
        .map(|z| z.timestamp().as_millisecond())
}

const FAILED: super::Failure = super::Failure("could not read the local brain");

/// The name on the owner's account, as the window last read it. The phone writes it on their to-dos.
fn account_name(state: &Path) -> Option<String> {
    let saved = std::fs::read(state.join("meetings/preferences.json")).ok()?;
    let saved: Value = serde_json::from_slice(&saved).ok()?;
    saved["ownerName"].as_str().map(str::to_owned)
}

/// The names the owner goes by: the saved one, the one on their account and the aliases Memory has.
pub(in crate::desktop_chat) fn owner_names(
    state: &Path,
    memory: &super::brain::Memory,
    settings: &BriefingSettings,
) -> Vec<String> {
    let aliases = memory
        .store
        .list_aliases(&memory.owner)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.kind == arca_brain::AliasKind::Name && a.valid_to.is_none())
        .map(|a| a.lookup_key);
    std::iter::once(settings.display_name.clone())
        .chain(account_name(state))
        .chain(aliases)
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty() && n != "Me")
        .collect()
}

/// Whether `who` is the owner. None when it names somebody and no name of the owner is known.
pub(in crate::desktop_chat) fn mine(who: &str, names: &[String]) -> Option<bool> {
    if is_owner(who, "") || names.iter().any(|name| is_owner(who, name)) {
        return Some(true);
    }
    (!names.is_empty()).then_some(false)
}

/// Open commitments, and snoozed ones whose snooze is over: dated ones first, soonest first. What
/// the person asked Arca to do is not here; Arca tracks that itself.
pub(in crate::desktop_chat) fn commitments(
    memory: &super::brain::Memory,
    names: &[String],
    now_ms: i64,
) -> Result<Vec<Commitment>, super::Failure> {
    let reviews = memory.review_ids().ok_or(FAILED)?;
    let promises = memory.store.list_promises(None).map_err(|_| FAILED)?;
    let mut titles = std::collections::HashMap::new();
    visible_commitments(memory, names, now_ms, &promises, &reviews, |id| {
        titles
            .entry(id.to_owned())
            .or_insert_with(|| memory.meeting_title(id))
            .clone()
    })
}

pub(in crate::desktop_chat) fn visible_commitments(
    memory: &super::brain::Memory,
    names: &[String],
    now_ms: i64,
    promises: &[Promise],
    reviews: &std::collections::HashSet<String>,
    mut title: impl FnMut(&str) -> Option<String>,
) -> Result<Vec<Commitment>, super::Failure> {
    let mut rows = vec![];
    for p in promises {
        let open = match p.status {
            PromiseStatus::Open => true,
            PromiseStatus::Snoozed => p.snooze_until.is_some_and(|until| until <= now_ms),
            _ => false,
        };
        if !open || p.promisor_id == memory.arca || reviews.contains(&p.id) {
            continue;
        }
        // A row that cannot be read is left out; the rest still count.
        let Ok(event) = memory.store.get_event(&p.source_event_id) else {
            continue;
        };
        let recording = event.channel == arca_brain::EventChannel::Recording
            || event.source_ref["meetingId"].is_string();
        let (who, mine, counterpart) = if p.promisor_id == memory.owner {
            (String::new(), Some(true), Some(p.beneficiary_id.clone()))
        } else {
            let Ok(entity) = memory.store.get_entity(&p.promisor_id) else {
                continue;
            };
            let name = entity.display_name;
            // A second page with the owner's name owes the owner nothing. A self word in somebody
            // else's speech does not identify the beneficiary.
            let to_owner = mine(&name, names) != Some(true)
                && (p.beneficiary_id == memory.owner
                    || memory.store.get_entity(&p.beneficiary_id).is_ok_and(|e| {
                        e.kind == arca_brain::EntityKind::Person
                            && !is_owner(&e.display_name, "")
                            && mine(&e.display_name, names) == Some(true)
                    }));
            let mine = if recording || to_owner {
                Some(false)
            } else {
                mine(&name, names)
            };
            let counterpart = if mine == Some(true) {
                Some(p.beneficiary_id.clone())
            } else if to_owner && entity.kind == arca_brain::EntityKind::Person {
                Some(p.promisor_id.clone())
            } else {
                None
            };
            (name, mine, counterpart)
        };
        let meeting_id = event.source_ref["meetingId"]
            .as_str()
            .or(recording.then_some(event.source_object.as_str()));
        let from = meeting_id
            .and_then(&mut title)
            .as_deref()
            .or_else(|| event.source_ref["title"].as_str())
            .map(|t| clip(t, 80))
            .filter(|t| !t.is_empty() && !crate::desktop_chat::todos::is_todo_event(&event));
        rows.push(Commitment {
            seq: p.seq,
            occurred_at: event.occurred_at,
            meeting_id: meeting_id.map(str::to_owned),
            counterpart,
            revision: due_revision(p),
            at: due_instant(p),
            day: p
                .due_at
                .is_none()
                .then(|| p.due_local_date.clone())
                .flatten(),
            what: clip(&p.action, EXCERPT_CHARS),
            id: p.id.clone(),
            who,
            mine,
            from,
        });
    }
    rows.sort_by_key(|c| (c.at.is_none(), c.at));
    Ok(rows)
}

/// Whether every commitment is still open with the date it had. A message about one that was
/// finished or moved while the model wrote is not sent.
pub(in crate::desktop_chat) fn unchanged(
    memory: &super::brain::Memory,
    told: &[(String, String)],
    now_ms: i64,
) -> bool {
    if told.is_empty() {
        return true;
    }
    let Some(reviews) = memory.review_ids() else {
        return false;
    };
    let Ok(rows) = memory.store.list_promises(None) else {
        return false;
    };
    let Ok(open) = visible_commitments(memory, &[], now_ms, &rows, &reviews, |_| None) else {
        return false;
    };
    told.iter()
        .all(|(id, revision)| open.iter().any(|c| c.id == *id && c.revision == *revision))
}

/// The cached summary of the day before `today`, in the chosen language or the one it exists in.
/// Nothing generates a missing one here.
pub(in crate::desktop_chat) fn diary(
    memory: &super::brain::Memory,
    settings: &BriefingSettings,
    today: &str,
    now_ms: i64,
) -> Option<BriefingSource> {
    let zone = settings.zone_name();
    let languages = match settings.language {
        Some(language) => vec![language],
        None => vec![Language::Ko, Language::En],
    };
    languages.into_iter().find_map(|language| {
        let days = memory
            .days_json(0, Some(&zone), language.as_str(), Some(today), 1)
            .ok()?;
        let day = days["days"].as_array()?.first()?.clone();
        let summary = day["summary"].as_str().filter(|s| !s.trim().is_empty())?;
        Some(BriefingSource {
            id: "memory:yesterday".into(),
            kind: SourceChannel::Memory,
            title: day["day"].as_str().unwrap_or("Yesterday").to_owned(),
            excerpt: clip(summary, DIARY_CHARS),
            url: None,
            fetched_at: schedule::iso(now_ms),
            record_id: day["day"].as_str().map(str::to_owned),
        })
    })
}

/// Claims matching the saved interests (notes and preferences only), deduplicated.
pub(in crate::desktop_chat) fn interests(
    memory: &super::brain::Memory,
    settings: &BriefingSettings,
    now_ms: i64,
) -> Vec<BriefingSource> {
    let mut sources = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for keyword in interest_keywords(&settings.interests) {
        let claims = memory.store.search_claims(&keyword).unwrap_or_default();
        let fresh = claims
            .into_iter()
            .filter(|c| {
                matches!(
                    c.predicate,
                    arca_brain::ClaimPredicate::Note | arca_brain::ClaimPredicate::Preference
                )
            })
            .filter_map(|c| {
                let text = claim_text(memory, &c);
                (!text.trim().is_empty()).then_some((c.id, text))
            })
            .filter(|(id, _)| seen.insert(id.clone()))
            .take(MAX_CLAIMS_PER_KEYWORD)
            .map(|(id, text)| BriefingSource {
                id: format!("memory:claim:{id}"),
                kind: SourceChannel::Memory,
                title: clip(&keyword, 80),
                excerpt: clip(&text, EXCERPT_CHARS),
                url: None,
                fetched_at: schedule::iso(now_ms),
                record_id: Some(id),
            });
        sources.extend(fresh);
    }
    sources
}

pub(in crate::desktop_chat) fn claim_text(
    memory: &super::brain::Memory,
    claim: &arca_brain::Claim,
) -> String {
    match (&claim.object_entity_id, &claim.value) {
        (Some(id), _) => memory
            .store
            .get_entity(id)
            .map(|e| e.display_name)
            .unwrap_or_default(),
        (None, Some(Value::String(s))) => s.clone(),
        (None, Some(v)) => v
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string()),
        (None, None) => String::new(),
    }
}

fn interest_keywords(interests: &str) -> Vec<String> {
    let mut keywords: Vec<String> = interests
        .split([',', '\n', ';'])
        .flat_map(|part| part.split_whitespace())
        .map(str::trim)
        .filter(|k| !k.is_empty() && k.chars().count() <= 40)
        .map(str::to_owned)
        .collect();
    keywords.dedup();
    keywords.truncate(MAX_INTEREST_KEYWORDS);
    keywords
}

fn clip(text: &str, chars: usize) -> String {
    let mut out: String = text.trim().chars().take(chars).collect();
    if out.chars().count() < text.trim().chars().count() {
        out = format!("{}…", out.trim_end());
    }
    out
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
