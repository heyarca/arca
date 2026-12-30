//! Read-only evidence for the recording, the morning and the main chat.
use super::super::brain::Memory;
use super::super::briefing::{records, records::Commitment, store::Store};
use super::context::due;
use super::news::{DAY, News};
use super::recordings::{Recording, when};
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

// Starting values to tune after two weeks of use.
const OVERDUE: i64 = DAY;
/// The morning stops naming a date as due after this long.
pub(super) const LONG_OVERDUE: i64 = 7 * DAY;
const SILENCE: i64 = 7 * DAY;
const FADE: i64 = 14 * DAY;
const MAX_AGE: i64 = 60 * DAY;
const FOLD: i64 = 7 * DAY;
const WITH_THEM: usize = 4;
/// Items one message has room for. More would count as told without being said.
const PER_MORNING: usize = 3;

#[derive(Default)]
pub(in crate::desktop_chat) struct Signals {
    people: HashMap<String, String>,
    pub(in crate::desktop_chat) attended: HashMap<String, HashSet<String>>,
    last_met: HashMap<String, i64>,
    changes: HashMap<i64, i64>,
}

impl Signals {
    pub fn read(memory: &Memory, names: &[String], rows: &[Arc<Recording>]) -> Self {
        let mut signals = Self::default();
        let Ok(people) = memory.store.list_people() else {
            return signals;
        };
        for person in people {
            signals.people.insert(person.id, person.display_name);
        }
        let owner = |name: &str| records::mine(name, names) == Some(true);
        let mut emails = HashMap::new();
        let mut saved_ids = HashMap::new();
        for r in rows {
            for participant in r.participants.iter().filter(|p| !owner(&p.name)) {
                let Some(id) = emails
                    .entry((&participant.name, &participant.email))
                    .or_insert_with(|| {
                        memory
                            .store
                            .person_by_confirmed_email(
                                &participant.name,
                                &participant.email,
                                &memory.owner,
                            )
                            .ok()
                            .flatten()
                    })
                    .as_ref()
                else {
                    continue;
                };
                if *id == memory.owner
                    || !signals.people.get(id).is_some_and(|name| !owner(name))
                    || participant.person_id.as_ref().is_some_and(|saved| {
                        saved != id
                            && saved_ids
                                .entry(saved)
                                .or_insert_with(|| memory.store.canonical_id(saved).ok())
                                .as_ref()
                                != Some(id)
                    })
                {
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
        json!({"id":c.id,"what":c.what, "who":who, "to":to, "with":other, "due":due(c, tz), "source":c.from})
    }

    pub(super) fn with_them(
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

    pub(super) fn morning(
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
            let Some((at, key)) = signal_due(c, signal) else {
                continue;
            };
            if now < at {
                continue;
            }
            let list = if c.mine == Some(false) {
                &mut waiting
            } else {
                &mut fading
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

fn signal_due(c: &Commitment, signal: i64) -> Option<(i64, String)> {
    let undated = c.revision == "none";
    if c.mine == Some(false) && c.counterpart.is_some() {
        let at = if undated {
            signal.saturating_add(SILENCE)
        } else {
            c.at?.saturating_add(OVERDUE)
        };
        Some((at, format!("silence:{signal}")))
    } else if c.mine == Some(true) {
        let fade = signal.saturating_add(FADE);
        let at = if undated {
            fade
        } else {
            fade.max(c.at?.saturating_add(LONG_OVERDUE))
        };
        Some((at, format!("fade:{signal}")))
    } else {
        None
    }
}

impl Signals {
    /// Schedule each known signal on the first available morning. Jump to the
    /// next threshold, including distant due dates, then use the loop's ordering.
    pub(in crate::desktop_chat) fn wakes(
        &self,
        open: &[Commitment],
        store: &Store,
        settings: &super::BriefingSettings,
        now: i64,
        snoozes: &HashMap<String, i64>,
    ) -> HashMap<String, i64> {
        let mut out = HashMap::new();
        let mut dates = vec![];
        let mut signals = vec![];
        for c in open {
            let start = snoozes
                .get(&c.id)
                .copied()
                .unwrap_or(now)
                .max(now.saturating_add(1));
            if let Some((first, last)) = super::news::due_window(c)
                && !store.dedup_seen(&c.id, &c.revision).unwrap_or(true)
            {
                dates.push((start.max(first), last, c));
            }
            if let Some(signal) = self.last_signal(c)
                && let Some((first, key)) = signal_due(c, signal)
                && !store.dedup_seen(&c.id, &key).unwrap_or(true)
            {
                signals.push((
                    start.max(first),
                    c.occurred_at.max(c.at.unwrap_or(0)).saturating_add(MAX_AGE),
                    signal,
                    c,
                ));
            }
        }
        signals.sort_by_key(|(_, _, signal, c)| (c.mine != Some(false), *signal));
        let mut after = now;
        while let Some(first) = dates
            .iter()
            .map(|d| d.0)
            .chain(signals.iter().map(|s| s.0))
            .min()
        {
            let Some(at) = super::next_morning(settings, after.max(first.saturating_sub(1))) else {
                break;
            };
            after = at;
            let mut used = 0;
            dates.retain(|&(start, end, c)| {
                if end <= at || out.contains_key(&c.id) {
                    return false;
                }
                if start > at || used >= super::news::MAX_DATES {
                    return true;
                }
                out.insert(c.id.clone(), at);
                used += 1;
                false
            });
            signals.retain(|&(start, end, _, c)| {
                if end < at || out.contains_key(&c.id) {
                    return false;
                }
                if start > at || used >= PER_MORNING {
                    return true;
                }
                out.insert(c.id.clone(), at);
                used += 1;
                false
            });
        }
        out
    }
}
