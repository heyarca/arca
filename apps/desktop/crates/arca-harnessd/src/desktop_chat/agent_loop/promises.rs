//! Read-only evidence for the recording, the morning and the main chat.
use super::super::brain::Memory;
use super::super::briefing::{records, records::Commitment, store::Store};
use super::context::due;
use super::news::{DAY, News};
use super::owner::normalize;
use super::recordings::{Recording, when};
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

// Starting values to tune after two weeks of use.
const OVERDUE: i64 = DAY;
/// The morning stops naming a date as due after this long.
const LONG_OVERDUE: i64 = 7 * DAY;
const SILENCE: i64 = 7 * DAY;
const FADE: i64 = 14 * DAY;
const MAX_AGE: i64 = 60 * DAY;
const FOLD: i64 = 7 * DAY;
const WITH_THEM: usize = 4;
/// Items one message has room for. More would count as told without being said.
const PER_MORNING: usize = 3;

#[derive(Default)]
pub(super) struct Signals {
    people: HashMap<String, String>,
    attended: HashMap<String, HashSet<String>>,
    last_met: HashMap<String, i64>,
    changes: HashMap<i64, i64>,
}

impl Signals {
    pub fn read(memory: &Memory, names: &[String], rows: &[Arc<Recording>]) -> Self {
        let mut signals = Self::default();
        let Ok(people) = memory.store.list_people() else {
            return signals;
        };
        let mut unique = HashMap::new();
        for person in people {
            unique
                .entry(normalize(&person.display_name))
                .and_modify(|id| *id = None)
                .or_insert_with(|| Some(person.id.clone()));
            signals.people.insert(person.id, person.display_name);
        }
        let owner = |name: &str| records::mine(name, names) == Some(true);
        for r in rows {
            for (id, name) in r.participants.iter().filter(|(_, name)| !owner(name)) {
                let Some(id) = id
                    .as_ref()
                    .filter(|id| signals.people.contains_key(*id))
                    .or_else(|| unique.get(&normalize(name)).and_then(Option::as_ref))
                else {
                    continue;
                };
                if *id == memory.owner || owner(&signals.people[id]) {
                    continue;
                }
                signals
                    .attended
                    .entry(r.id.clone())
                    .or_default()
                    .insert(id.clone());
                // Recordings arrive newest first.
                signals.last_met.entry(id.clone()).or_insert(r.created_at);
            }
        }
        signals.changes = memory.store.promise_change_times().unwrap_or_default();
        signals
    }

    fn last_signal(&self, c: &Commitment) -> Option<i64> {
        let changed = *self.changes.get(&c.seq)?;
        let met = c.counterpart.as_ref().and_then(|id| self.last_met.get(id));
        Some(
            c.occurred_at
                .max(changed)
                .max(met.copied().unwrap_or(i64::MIN)),
        )
    }

    pub fn folded(&self, c: &Commitment, store: &Store, now: i64) -> bool {
        if c.mine != Some(true) {
            return false;
        }
        let Some(signal) = self.last_signal(c) else {
            return false;
        };
        matches!(store.told_at(&c.id, &format!("fade:{signal}")), Ok(Some(at)) if at <= now - FOLD)
    }

    fn evidence(&self, c: &Commitment, tz: &TimeZone) -> Value {
        let other = c.counterpart.as_ref().and_then(|id| self.people.get(id));
        let (who, to) = if c.mine == Some(true) {
            ("the owner", other.map(String::as_str))
        } else {
            (c.who.as_str(), Some("the owner"))
        };
        json!({"what":c.what, "who":who, "to":to, "with":other, "due":due(c, tz), "source":c.from})
    }

    pub fn with_them(
        &self,
        r: &Recording,
        fresh: &BTreeSet<String>,
        open: &[Commitment],
        tz: &TimeZone,
        news: &mut News,
    ) -> Vec<Value> {
        let Some(present) = self.attended.get(&r.id) else {
            return vec![];
        };
        let mut items: Vec<_> = open
            .iter()
            .filter(|c| {
                c.meeting_id
                    .as_ref()
                    .is_none_or(|id| !fresh.contains(&id.to_lowercase()))
                    && !r.actions.iter().any(|a| a.receipt.as_ref() == Some(&c.id))
            })
            .filter(|c| {
                c.counterpart
                    .as_ref()
                    .is_some_and(|id| present.contains(id))
            })
            .filter(|c| !news.checked.iter().any(|(id, _)| *id == c.id))
            .collect();
        items.sort_by_key(|c| (c.at.is_none(), c.at, std::cmp::Reverse(c.occurred_at)));
        items
            .into_iter()
            .take(WITH_THEM)
            .map(|c| {
                news.checked.push((c.id.clone(), c.revision.clone()));
                self.evidence(c, tz)
            })
            .collect()
    }

    pub fn morning(
        &self,
        open: &[Commitment],
        store: &Store,
        others: usize,
        now: i64,
        tz: &TimeZone,
        news: &mut News,
    ) -> (Vec<Value>, Vec<Value>) {
        let mut candidates: Vec<_> = open
            .iter()
            .filter_map(|c| Some((self.last_signal(c)?, c)))
            .collect();
        candidates.retain(|(_, c)| c.occurred_at.max(c.at.unwrap_or(0)) >= now - MAX_AGE);
        // What others owe comes first, then the longest quiet. The rest waits for another morning.
        candidates.sort_by_key(|(signal, c)| (c.mine != Some(false), *signal));
        let room = PER_MORNING.saturating_sub(news.checked.len() + others);
        let (mut waiting, mut fading) = (vec![], vec![]);
        for (signal, c) in candidates {
            if news.told.signals.len() == room {
                break;
            }
            if news.checked.iter().any(|(id, _)| *id == c.id) {
                continue;
            }
            let undated = c.revision == "none";
            let (list, key) = if c.mine == Some(false)
                && c.counterpart.is_some()
                && (c.at.is_some_and(|at| at <= now - OVERDUE)
                    || (undated && signal <= now - SILENCE))
            {
                (&mut waiting, format!("silence:{signal}"))
            } else if c.mine == Some(true)
                && (undated || c.at.is_some_and(|at| at <= now - LONG_OVERDUE))
                && signal <= now - FADE
            {
                (&mut fading, format!("fade:{signal}"))
            } else {
                continue;
            };
            if store.dedup_seen(&c.id, &key).unwrap_or(true) {
                continue;
            }
            let mut item = self.evidence(c, tz);
            item["lastSignal"] = json!(when(signal, tz));
            list.push(item);
            news.checked.push((c.id.clone(), c.revision.clone()));
            news.told.signals.push((c.id.clone(), key));
        }
        (waiting, fading)
    }
}
