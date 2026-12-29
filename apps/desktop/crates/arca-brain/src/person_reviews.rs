use rusqlite::{OptionalExtension, params};

use crate::entities::{person_name_key, resolve_redirect_tx};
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

fn likely(a: &str, b: &str) -> bool {
    let a = person_name_key(a);
    let b = person_name_key(b);
    a == b || given_name(&a) == Some(&b) || given_name(&b) == Some(&a)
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
                        .any(|name| likely(name, &other.display_name))
                } else if other.id == owner {
                    owner_names
                        .iter()
                        .any(|name| likely(name, &person.display_name))
                } else {
                    likely(&person.display_name, &other.display_name)
                };
                if related {
                    // Do not suggest two known email identities on a name alone.
                    let distinct_emails: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM entity_aliases a
                         WHERE a.entity_id = ?1 AND a.kind = 'email' AND a.valid_to IS NULL)
                         AND EXISTS(SELECT 1 FROM entity_aliases b
                         WHERE b.entity_id = ?2 AND b.kind = 'email' AND b.valid_to IS NULL)
                         AND NOT EXISTS(SELECT 1 FROM entity_aliases a JOIN entity_aliases b
                           ON lower(a.lookup_key) = lower(b.lookup_key)
                         WHERE a.entity_id = ?1 AND b.entity_id = ?2 AND a.kind = 'email'
                           AND b.kind = 'email' AND a.valid_to IS NULL AND b.valid_to IS NULL)",
                        params![person.id, other.id],
                        |row| row.get(0),
                    )?;
                    if distinct_emails {
                        continue;
                    }
                    let (key, _) = pair(&person.id, &other.id);
                    let dismissed: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM review_candidates
                        WHERE id = ?1 AND kind = 'same_person' AND resolved_seq IS NOT NULL)",
                        [key],
                        |row| row.get(0),
                    )?;
                    if !dismissed {
                        return Ok(Some(other));
                    }
                }
            }
            Ok(None)
        })
    }

    pub fn dismiss_same_person(&self, commit: &Commit, a: &str, b: &str) -> Result<(), BrainError> {
        self.with_tx(|tx, context| {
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
            let receipt = self.record_commit_tx(tx, context, commit)?;
            let (key, target) = pair(&a, &b);
            tx.execute(
                "INSERT INTO review_candidates (id, kind, target_id, reason, created_seq, resolved_seq)
                 VALUES (?1, 'same_person', ?2, 'different people', ?3, ?3)
                 ON CONFLICT(id) DO NOTHING",
                params![key, target, receipt.seq],
            )?;
            context.touch(&a);
            context.touch(&b);
            Ok(())
        })
    }

    pub fn latest_person_merge(&self, id: &str) -> Result<Option<i64>, BrainError> {
        self.with_tx(|tx, _| {
            let id = resolve_redirect_tx(tx, id)?;
            Ok(tx
                .query_row(
                    "SELECT recorded_from FROM entity_redirects
                 JOIN person_merge_moves_v1 ON seq = recorded_from
                 WHERE to_id = ?1 AND recorded_to IS NULL ORDER BY recorded_from DESC LIMIT 1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?)
        })
    }

    pub fn other_person_names(&self, id: &str) -> Result<Vec<String>, BrainError> {
        self.with_tx(|tx, _| {
            let id = resolve_redirect_tx(tx, id)?;
            let mut stmt = tx.prepare(
                "WITH RECURSIVE merged(id) AS (
                   SELECT ?1 UNION
                   SELECT r.from_id FROM entity_redirects r JOIN merged m ON r.to_id = m.id
                   WHERE r.recorded_to IS NULL
                 )
                 SELECT display_name AS name FROM entities WHERE id IN merged AND id <> ?1
                 UNION SELECT lookup_key FROM entity_aliases a WHERE entity_id = ?1 AND kind = 'name'
                   AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to > ?2)
                   AND NOT EXISTS (SELECT 1 FROM event_revocations r WHERE r.event_id = a.source_event_id)
                 ORDER BY name",
            )?;
            Ok(stmt.query_map(params![id, crate::store::now_ms()], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }
}
