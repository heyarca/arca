use rusqlite::{OptionalExtension, params};

use crate::entities::{active_emails, person_name_key, resolve_redirect_tx};
use crate::error::BrainError;
use crate::model::{Commit, Entity, derived_id};
use crate::store::BrainStore;

fn pair(a: &str, b: &str) -> (String, String) {
    let pair = if a < b { (a, b) } else { (b, a) };
    (
        derived_id("person-pair", &format!("{}\u{1f}{}", pair.0, pair.1)),
        pair.0.to_owned(),
    )
}

pub fn given_name(full: &str) -> Option<&str> {
    let hangul = full.chars().all(|c| ('가'..='힣').contains(&c));
    if hangul {
        let mut indices = full.char_indices();
        let second = indices.nth(1)?.0;
        let third = indices.next()?.0;
        let compound = [
            "남궁", "제갈", "선우", "황보", "독고", "사공", "서문", "동방",
        ]
        .contains(&&full[..third]);
        return match (full.chars().count(), compound) {
            (3, false) => Some(&full[second..]),
            (4, true) => Some(&full[third..]),
            _ => None,
        };
    }
    let (first, last) = full.split_once(' ')?;
    (first.chars().count() >= 2
        && first.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
        && last
            .chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, ' ' | '-' | '\'')))
    .then_some(first)
}

/// Full names use the same word order rule in the directory and the meeting roster.
pub fn same_person_name(a: &str, b: &str) -> bool {
    let parts = |s: &str| {
        let mut words = s
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        words.sort_unstable();
        words
    };
    let a = parts(a);
    !a.is_empty() && a == parts(b)
}

pub fn compatible_person_names(a: &str, b: &str) -> bool {
    let a = person_name_key(a);
    let b = person_name_key(b);
    same_person_name(&a, &b) || given_name(&a) == Some(&b) || given_name(&b) == Some(&a)
}

impl BrainStore {
    /// One unanswered review, in stable directory order.
    pub fn same_person_candidate(
        &self,
        id: &str,
        owner: &str,
        owner_names: &[String],
    ) -> Result<Option<Entity>, BrainError> {
        let person = self.get_entity(id)?;
        let people = self.list_people()?;
        if person.kind != crate::EntityKind::Person {
            return Ok(None);
        }
        self.with_tx(|tx, _| {
            for other in people {
                if other.id == person.id {
                    continue;
                }
                let related = if person.id == owner {
                    owner_names
                        .iter()
                        .any(|name| compatible_person_names(name, &other.display_name))
                } else if other.id == owner {
                    owner_names
                        .iter()
                        .any(|name| compatible_person_names(name, &person.display_name))
                } else {
                    compatible_person_names(&person.display_name, &other.display_name)
                };
                if related {
                    // Do not suggest two known email identities on a name alone.
                    let a = active_emails(tx, &person.id)?;
                    let b = active_emails(tx, &other.id)?;
                    if !a.is_empty() && !b.is_empty() && !a.iter().any(|key| b.contains(key)) {
                        continue;
                    }
                    if !crate::person_merges::promise_between(tx, &person.id, &other.id)?
                        && !dismissed(tx, &person.id, &other.id)?
                    {
                        return Ok(Some(other));
                    }
                }
            }
            Ok(None)
        })
    }

    pub fn dismiss_same_person(&self, commit: &Commit, a: &str, b: &str) -> Result<(), BrainError> {
        self.with_tx(|tx, context| {
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(());
            }
            let a = resolve_redirect_tx(tx, a)?;
            let b = resolve_redirect_tx(tx, b)?;
            if a == b {
                return Err(BrainError::Conflict("These people are already joined.".into()));
            }
            for id in [&a, &b] {
                if crate::entities::fetch_entity_tx(tx, id)?.is_none_or(|e| e.kind != crate::EntityKind::Person) {
                    return Err(BrainError::NotFound("person".into()));
                }
            }
            let (key, target) = pair(&a, &b);
            let changed = tx.execute(
                "INSERT INTO review_candidates (id, kind, target_id, reason, created_seq, resolved_seq)
                 VALUES (?1, 'same_person', ?2, 'different people', ?3, ?3)
                 ON CONFLICT(id) DO NOTHING",
                params![key, target, receipt.seq],
            )?;
            if changed != 0 {
                context.touch(&a);
                context.touch(&b);
            }
            Ok(())
        })
    }

    pub fn latest_person_merge(&self, id: &str) -> Result<Option<i64>, BrainError> {
        self.with_tx(|tx, _| latest_person_merge_tx(tx, &resolve_redirect_tx(tx, id)?))
    }

    pub fn other_person_names(&self, id: &str) -> Result<Vec<String>, BrainError> {
        self.with_tx(|tx, _| {
            let id = resolve_redirect_tx(tx, id)?;
            let mut stmt = tx.prepare(
                "SELECT display_name AS name FROM entities
                 WHERE id IN (SELECT id FROM pages WHERE page = ?1) AND id <> ?1
                 UNION SELECT lookup_key FROM page_aliases a WHERE entity_id = ?1 AND kind = 'name'
                   AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to > ?2)
                   AND NOT EXISTS (SELECT 1 FROM event_revocations r WHERE r.event_id = a.source_event_id)
                 ORDER BY name",
            )?;
            Ok(stmt.query_map(params![id, crate::store::now_ms()], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }
}

pub(crate) fn latest_person_merge_tx(
    tx: &rusqlite::Transaction<'_>,
    id: &str,
) -> Result<Option<i64>, BrainError> {
    Ok(tx
        .query_row(
            "SELECT recorded_from FROM (
                 SELECT recorded_from, reversible FROM entity_redirects
                 WHERE to_id = ?1 AND recorded_to IS NULL ORDER BY recorded_from DESC LIMIT 1
             ) WHERE reversible = 1",
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

fn dismissed(tx: &rusqlite::Transaction<'_>, a: &str, b: &str) -> Result<bool, BrainError> {
    let mut pairs =
        tx.prepare("SELECT x.id, y.id FROM pages x, pages y WHERE x.page = ?1 AND y.page = ?2")?;
    let mut check = tx.prepare("SELECT 1 FROM review_candidates WHERE id = ?1 AND kind = 'same_person' AND resolved_seq IS NOT NULL")?;
    for key in pairs.query_map(params![a, b], |r| {
        Ok(pair(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?).0)
    })? {
        if check.exists([key?])? {
            return Ok(true);
        }
    }
    Ok(false)
}
