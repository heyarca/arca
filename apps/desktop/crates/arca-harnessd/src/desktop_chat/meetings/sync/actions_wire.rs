//! Action items share an opaque ID; Brain receipts never leave this device.
use super::*;
use arca_brain::{Commit, DueSpec};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const KEY: &str = "actionItemsJSON";
const DEADLINE_KEYS: [&str; 4] = ["dueDay", "dueCleared", "due", "dueText"];

pub(super) fn decode(raw: &Value) -> Option<Vec<Value>> {
    serde_json::from_slice(&STANDARD.decode(raw.as_str()?).ok()?).ok()
}

pub(super) fn encode(items: &[Value]) -> Value {
    json!(STANDARD.encode(serde_json::to_vec(items).unwrap()))
}

pub(super) fn encode_for_relay(items: &[Value]) -> Value {
    let mut clean = items.to_vec();
    for item in &mut clean {
        if let Some(row) = item.as_object_mut() {
            row.remove("todoTaskUID");
            row.remove("calendarEventID");
        }
    }
    encode(&clean)
}

fn id(item: &Value) -> Option<Uuid> {
    Uuid::parse_str(item["id"].as_str()?).ok()
}

fn identity(item: &Value) -> Value {
    json!([item["text"], item["assigneeName"], item["evidence"]])
}

fn native_id(m: &Meeting, p: &Promise, item: &Value) -> Uuid {
    match &p.receipt {
        Some(receipt) => Uuid::new_v5(&m.id, format!("brain-action:{receipt}").as_bytes()),
        None => Uuid::new_v5(
            &m.id,
            serde_json::to_string(&identity(item)).unwrap().as_bytes(),
        ),
    }
}

fn set_day(item: &mut Value, day: Option<&str>) {
    clear_deadline(item);
    if let Some(day) = day {
        item["dueDay"] = json!(day);
        // Old phones can still show the civil day as text.
        item["dueText"] = json!(day);
    } else {
        item["dueCleared"] = json!(true);
    }
}

fn clear_deadline(item: &mut Value) {
    if let Some(fields) = item.as_object_mut() {
        for field in DEADLINE_KEYS {
            fields.remove(field);
        }
    }
}

pub(super) fn project(m: &Meeting) -> Vec<Value> {
    m.notes
        .iter()
        .flat_map(|n| &n.promises)
        .map(|p| {
            let mut item = json!({"text":p.what,"assigneeName":p.who,
            "evidence":m.segments.get(p.segment).map(|s|vec![s.start_ms as f64 / 1000.0])});
            item["id"] = json!(native_id(m, p, &item));
            if let Some(due) = p.due.as_deref() {
                if notes::date_ok(due) {
                    set_day(&mut item, Some(due));
                } else {
                    item["dueText"] = json!(due);
                }
            }
            item
        })
        .collect()
}

pub(super) fn native_promises(m: &Meeting) -> BTreeMap<Uuid, &Promise> {
    project(m)
        .iter()
        .zip(m.notes.iter().flat_map(|n| &n.promises))
        .filter_map(|(item, promise)| Some((id(item)?, promise)))
        .collect()
}

fn find(items: &[Value], item: &Value) -> Option<usize> {
    let mut matches =
        items
            .iter()
            .enumerate()
            .filter(|(_, candidate)| match (id(candidate), id(item)) {
                (Some(a), Some(b)) => a == b,
                _ => identity(candidate) == identity(item),
            });
    let first = matches.next()?.0;
    matches.next().is_none().then_some(first)
}

/// Compose a native projection with the last phone edit without reapplying native
/// changes to the whole list. This keeps phone-only values and independent items.
pub(super) fn reconcile_projection(
    m: &Meeting,
    original: Vec<Value>,
    previous: &[Value],
    mut remote: Vec<Value>,
) -> Vec<Value> {
    // Upgrade existing phone items and legacy Mac copies to stable IDs.
    let matches: Vec<_> = remote
        .iter()
        .map(|item| {
            id(item)
                .or_else(|| find(&original, item).and_then(|index| id(&original[index])))
                .or_else(|| {
                    Some(Uuid::new_v5(
                        &m.id,
                        serde_json::to_string(&identity(item)).unwrap().as_bytes(),
                    ))
                })
        })
        .collect();
    for (item, key) in remote.iter_mut().zip(matches) {
        if let Some(key) = key
            && item.is_object()
        {
            item["id"] = json!(key);
        }
    }
    remote.retain(|item| {
        let was_native = find(previous, item);
        let still_native = find(&original, item);
        // Remove an obsolete generated item only if its replica was unchanged.
        still_native.is_some()
            || was_native.is_none_or(|index| {
                let mut prior = previous[index].clone();
                prior["id"] = item["id"].clone();
                prior != *item
            })
    });
    for item in original {
        let old = find(previous, &item).map(|index| &previous[index]);
        if let Some(index) = find(&remote, &item) {
            let row = remote[index].as_object_mut().unwrap();
            for (field, value) in item.as_object().unwrap() {
                if !DEADLINE_KEYS.contains(&field.as_str())
                    && old.is_some_and(|old| {
                        old.get(field) != Some(value) && old.get(field) == row.get(field)
                    })
                {
                    row.insert(field.to_owned(), value.clone());
                }
            }
            if old.is_some_and(|old| {
                DEADLINE_KEYS
                    .iter()
                    .all(|field| old.get(field) == row.get(*field))
                    && DEADLINE_KEYS
                        .iter()
                        .any(|field| old.get(field) != item.get(field))
            }) {
                for field in DEADLINE_KEYS {
                    row.remove(field);
                    if let Some(value) = item.get(field) {
                        row.insert(field.to_owned(), value.clone());
                    }
                }
            }
        } else if old != Some(&item) || m.relay.is_none() {
            remote.push(item);
        }
    }
    remote
}

pub(super) type Links = BTreeMap<Uuid, String>;

pub(super) fn links(m: &Meeting) -> Links {
    native_promises(m)
        .into_iter()
        .filter_map(|(id, p)| Some((id, p.receipt.clone()?)))
        .collect()
}

pub(super) fn with_heads(items: &[Value], links: &Links, heads: &promises::Heads) -> Vec<Value> {
    items
        .iter()
        .cloned()
        .map(|mut item| {
            if let Some(head) = id(&item)
                .and_then(|key| links.get(&key))
                .and_then(|receipt| heads.get(receipt))
            {
                if let Some(at) = head.due_at.filter(|_| head.due_local_date.is_none()) {
                    clear_deadline(&mut item);
                    // Swift's nested legacy `Date` encodes seconds from Jan 1, 2001.
                    item["due"] = json!(at as f64 / 1000.0 - 978_307_200.0);
                } else if head.had_deadline
                    || item["dueDay"].is_string()
                    || item["dueCleared"] == true
                {
                    set_day(&mut item, head.due_local_date.as_deref());
                }
            }
            item
        })
        .collect()
}

#[derive(PartialEq)]
enum Deadline<'a> {
    Day(&'a str),
    LegacyInstant(f64),
    Clear,
}

fn deadline(item: &Value) -> Option<Deadline<'_>> {
    item["dueDay"]
        .as_str()
        .filter(|day| notes::date_ok(day))
        .map(Deadline::Day)
        .or_else(|| {
            if item["dueCleared"] == true {
                return Some(Deadline::Clear);
            }
            if let Some(at) = item["due"].as_f64() {
                return Some(Deadline::LegacyInstant(at));
            }
            item["dueText"]
                .as_str()
                .filter(|day| notes::date_ok(day))
                .map(Deadline::Day)
        })
}

pub(super) const CONFLICT: &str = "action edits conflict; review the action items and try again";

pub(super) fn accept(
    s: &Meetings,
    m: &Meeting,
    raw: &Value,
    current: Vec<Value>,
    heads: &promises::Heads,
) -> Result<Value> {
    if raw.is_null() {
        return Ok(encode(&current));
    }
    let mut items = decode(raw).ok_or(Failure("could not read action items"))?;
    let links = links(m);
    let mut edits: Vec<(Commit, &str, i64, Option<DueSpec>)> = Vec::new();
    let mut seen = BTreeSet::new();
    for item in &mut items {
        if !item["text"].is_string()
            || (item.get("id").is_some_and(|id| !id.is_null()) && id(item).is_none())
            || (item.get("dueDay").is_some_and(|due| !due.is_null())
                && !item["dueDay"].as_str().is_some_and(notes::date_ok))
            || (item["dueDay"].is_string() && item["dueCleared"] == true)
        {
            return Err(Failure("invalid action item"));
        }
        let before = find(&current, item).map(|index| &current[index]);
        // A legacy row without an ID can only be reattached by a unique exact
        // identity. A changed or duplicate identity cannot stand in for a receipt.
        if id(item).is_none() && before.is_none() && !current.is_empty() {
            return Err(Failure(CONFLICT));
        }
        let key = before.and_then(id).or_else(|| id(item)).unwrap_or_else(|| {
            Uuid::new_v5(
                &m.id,
                serde_json::to_string(&identity(item)).unwrap().as_bytes(),
            )
        });
        if !seen.insert(key) {
            return Err(Failure(CONFLICT));
        }
        item["id"] = json!(key);
        if let Some(before) = before {
            let next = deadline(item);
            let previous = deadline(before);
            if let Some(next) = next.filter(|next| Some(next) != previous.as_ref()) {
                if let Some(receipt) = links.get(&key) {
                    let head = heads.get(receipt).ok_or(Failure(CONFLICT))?;
                    let due = match next {
                        Deadline::Day(day) => Some(DueSpec::LocalDate {
                            date: day.to_owned(),
                            timezone: head
                                .due_timezone
                                .as_deref()
                                .filter(|_| head.due_local_date.is_some())
                                .or(Some(m.choice.timezone.as_str()).filter(|s| !s.is_empty()))
                                .unwrap_or("UTC")
                                .into(),
                        }),
                        Deadline::LegacyInstant(at) => {
                            Some(DueSpec::At(((at + 978_307_200.0) * 1000.0).round() as i64))
                        }
                        Deadline::Clear => None,
                    };
                    let content =
                        serde_json::to_string(&due).map_err(|_| Failure("invalid due date"))?;
                    edits.push((
                        notes::commit(&format!("{}/relay-due/{key}/{}", m.id, head.seq), &content),
                        receipt,
                        head.seq,
                        due,
                    ));
                }
            } else if deadline(item).is_none() {
                // No value is silence, not an explicit removal.
                for field in DEADLINE_KEYS {
                    if !item.get(field).is_some_and(|value| !value.is_null())
                        && let Some(value) = before.get(field)
                    {
                        item[field] = value.clone();
                    }
                }
            }
            let row = item.as_object_mut().unwrap();
            for (field, value) in before.as_object().unwrap() {
                if !DEADLINE_KEYS.contains(&field.as_str()) {
                    row.entry(field.to_owned()).or_insert_with(|| value.clone());
                }
            }
        }
    }
    if links
        .keys()
        .any(|key| current.iter().any(|item| id(item) == Some(*key)) && !seen.contains(key))
    {
        return Err(Failure(CONFLICT));
    }
    if !edits.is_empty() {
        s.brain()
            .set_promises_due(
                edits
                    .iter()
                    .map(|(commit, receipt, seq, due)| (commit, *receipt, *seq, due.clone()))
                    .collect(),
            )
            .map_err(|error| match error {
                arca_brain::BrainError::VersionConflict { .. }
                | arca_brain::BrainError::InvalidTransition(_)
                | arca_brain::BrainError::NotFound(_) => Failure(CONFLICT),
                _ => Failure("could not apply action deadlines"),
            })?;
    }
    Ok(encode(&items))
}

pub(super) fn effective(m: &Meeting, items: Vec<Value>) -> Vec<Promise> {
    let native = native_promises(m);
    items
        .into_iter()
        .filter_map(|item| {
            let what = item["text"].as_str()?.to_owned();
            let who = item["assigneeName"].as_str().unwrap_or_default().to_owned();
            let original = id(&item).and_then(|key| native.get(&key));
            let due = match deadline(&item) {
                Some(Deadline::Day(day)) => Some(day.into()),
                Some(Deadline::Clear) => None,
                Some(Deadline::LegacyInstant(at)) => {
                    item["dueText"].as_str().map(str::to_owned).or_else(|| {
                        let date =
                            time::OffsetDateTime::from_unix_timestamp((at + 978_307_200.0) as i64)
                                .ok()?;
                        Some(date.to_string())
                    })
                }
                None => item["dueText"].as_str().map(str::to_owned),
            };
            let segment = original
                .map(|p| p.segment)
                .or_else(|| {
                    let at = item["evidence"].get(0)?.as_f64()?;
                    m.segments
                        .iter()
                        .position(|s| s.start_ms == (at * 1000.0).round() as i64)
                })
                .unwrap_or_default();
            Some(Promise {
                who,
                what,
                due_segment: original
                    .filter(|p| p.due == due)
                    .and_then(|p| p.due_segment),
                due,
                segment,
                receipt: original.and_then(|p| p.receipt.clone()),
                beneficiary: original.and_then(|p| p.beneficiary.clone()),
            })
        })
        .collect()
}
