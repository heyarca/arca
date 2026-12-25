use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};

use crate::entities::resolve_redirect_tx;
use crate::error::BrainError;
use crate::model::{Commit, Promise, PromiseStatus, WriteOutcome};
use crate::promises::fetch_promise_tx;
use crate::store::BrainStore;

/// Kept with the promise, so an interrupted change never leaves one without the other. Older
/// versions ignore the table, and a merge that drops a promise drops its row.
pub(crate) const SIDES_TABLE: &str = "
CREATE TABLE IF NOT EXISTS promise_sides (
  promise_id TEXT PRIMARY KEY REFERENCES promises(id) ON DELETE CASCADE,
  voiced INTEGER NOT NULL DEFAULT 0 CHECK(voiced IN (0, 1)),
  filled INTEGER NOT NULL DEFAULT 0 CHECK(filled IN (0, 1)),
  meant_id TEXT REFERENCES entities(id)
) STRICT;
";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromiseSides {
    /// Whoever owes it follows from a name given to a voice.
    pub voiced: bool,
    /// Whoever it is owed to follows from who was there.
    pub filled: bool,
    /// Whoever somebody said or chose it is owed to. It outlives a change of the promisor.
    pub meant: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewCandidate {
    pub id: String,
    pub kind: String,
    pub target_id: String,
    pub reason: String,
    pub resolved: bool,
}

impl BrainStore {
    pub fn open_review(
        &self,
        commit: &Commit,
        kind: &str,
        target_id: &str,
        reason: &str,
    ) -> Result<WriteOutcome<ReviewCandidate>, BrainError> {
        if kind.trim().is_empty() || target_id.trim().is_empty() || reason.trim().is_empty() {
            return Err(BrainError::Invalid(
                "review fields must not be empty".into(),
            ));
        }
        let id = format!("review/{kind}/{target_id}");
        self.with_tx(|tx, context| {
            let existing: Option<(String, String, String, String, Option<i64>)> = tx.query_row(
                "SELECT id, kind, target_id, reason, resolved_seq FROM review_candidates WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            ).optional()?;
            if let Some((id, kind, target_id, reason, resolved_seq)) = existing {
                return Ok(WriteOutcome::existing(ReviewCandidate { id, kind, target_id, reason, resolved: resolved_seq.is_some() }));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Err(BrainError::Internal("review commit replayed without a row".into()));
            }
            tx.execute("INSERT INTO review_candidates (id, kind, target_id, reason, created_seq) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, kind, target_id, reason.trim(), receipt.seq])?;
            Ok(WriteOutcome::fresh(ReviewCandidate { id, kind: kind.into(), target_id: target_id.into(), reason: reason.trim().into(), resolved: false }))
        })
    }

    pub fn list_open_reviews(
        &self,
        kind: Option<&str>,
    ) -> Result<Vec<ReviewCandidate>, BrainError> {
        self.with_tx(|tx, _| {
            let mut statement = tx.prepare("SELECT id, kind, target_id, reason FROM review_candidates WHERE resolved_seq IS NULL AND (?1 IS NULL OR kind = ?1) ORDER BY created_seq, id")?;
            let rows = statement.query_map(params![kind], |row| Ok(ReviewCandidate { id: row.get(0)?, kind: row.get(1)?, target_id: row.get(2)?, reason: row.get(3)?, resolved: false }))?.collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Whether the person answered this question, or it was taken back.
    pub fn review_resolved(&self, kind: &str, target_id: &str) -> Result<bool, BrainError> {
        self.with_tx(|tx, _| {
            Ok(tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM review_candidates WHERE kind = ?1 AND target_id = ?2 AND resolved_seq IS NOT NULL)",
                params![kind, target_id],
                |row| row.get(0),
            )?)
        })
    }

    pub fn resolve_review(&self, commit: &Commit, review_id: &str) -> Result<bool, BrainError> {
        self.with_tx(|tx, context| {
            let existing: Option<String> = tx
                .query_row(
                    "SELECT id FROM review_candidates WHERE id = ?1 AND resolved_seq IS NULL",
                    params![review_id],
                    |row| row.get(0),
                )
                .optional()?;
            if existing.is_none() {
                return Ok(false);
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(true);
            }
            tx.execute(
                "UPDATE review_candidates SET resolved_seq = ?1 WHERE id = ?2",
                params![receipt.seq, review_id],
            )?;
            Ok(true)
        })
    }

    pub fn change_promisor(
        &self,
        commit: &Commit,
        promise_id: &str,
        promisor_id: &str,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.with_tx(|tx, context| {
            let current = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
            validate_promisor(tx, &current, promisor_id)?;
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(WriteOutcome::existing(current));
            }
            tx.execute(
                "UPDATE promises SET promisor_id = ?1 WHERE id = ?2",
                params![promisor_id, promise_id],
            )?;
            context.touch(promisor_id);
            context.touch(&current.promisor_id);
            let updated = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::Internal("updated promise is missing".into()))?;
            Ok(WriteOutcome::fresh(updated))
        })
    }

    /// How the two sides of each promise came to be, where it was not simply noted that way.
    pub fn promise_sides(&self) -> Result<HashMap<String, PromiseSides>, BrainError> {
        self.with_tx(|tx, _| {
            let mut rows = tx
                .prepare("SELECT promise_id, voiced, filled, meant_id FROM promise_sides")?
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        PromiseSides {
                            voiced: row.get(1)?,
                            filled: row.get(2)?,
                            meant: row.get(3)?,
                        },
                    ))
                })?
                .collect::<Result<HashMap<_, _>, _>>()?;
            for sides in rows.values_mut() {
                if let Some(id) = &sides.meant {
                    sides.meant = Some(resolve_redirect_tx(tx, id)?);
                }
            }
            Ok(rows)
        })
    }

    /// Writes both sides of an open promise with how they came to be. `was` is what the caller
    /// read; anything else there by now is a conflict. A new promisor settles the question of
    /// whose it is, or asks it again for the reason in `ask`.
    pub fn set_promise_sides(
        &self,
        commit: &Commit,
        promise_id: &str,
        was: (&str, &str),
        now: (&str, &str),
        sides: &PromiseSides,
        ask: Option<&str>,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.with_tx(|tx, context| {
            let current = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(WriteOutcome::existing(current));
            }
            if (current.promisor_id.as_str(), current.beneficiary_id.as_str()) != was {
                return Err(BrainError::Conflict("the promise changed".into()));
            }
            let next = Promise { beneficiary_id: now.1.to_owned(), ..current.clone() };
            validate_promisor(tx, &next, now.0)?;
            // The foreign keys refuse an entity that does not exist.
            tx.execute(
                "UPDATE promises SET promisor_id = ?1, beneficiary_id = ?2 WHERE id = ?3",
                params![now.0, now.1, promise_id],
            )?;
            tx.execute(
                "INSERT INTO promise_sides (promise_id, voiced, filled, meant_id) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(promise_id) DO UPDATE SET voiced = ?2, filled = ?3, meant_id = ?4",
                params![promise_id, sides.voiced, sides.filled, sides.meant],
            )?;
            if let Some(reason) = ask {
                tx.execute(
                    "INSERT INTO review_candidates (id, kind, target_id, reason, created_seq)
                     VALUES ('review/promise_owner/' || ?1, 'promise_owner', ?1, ?2, ?3)
                     ON CONFLICT(id) DO UPDATE SET resolved_seq = NULL, reason = ?2",
                    params![promise_id, reason, receipt.seq],
                )?;
            } else if was.0 != now.0 {
                tx.execute(
                    "UPDATE review_candidates SET resolved_seq = ?1 WHERE target_id = ?2 AND kind = 'promise_owner' AND resolved_seq IS NULL",
                    params![receipt.seq, promise_id],
                )?;
            }
            for side in [was.0, was.1, now.0, now.1] {
                context.touch(side);
            }
            let updated = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::Internal("updated promise is missing".into()))?;
            Ok(WriteOutcome::fresh(updated))
        })
    }

    /// A typed answer can create a person. Check the original request before
    /// doing so, including after the caller lost the response.
    pub fn review_answer_replayed(&self, commit: &Commit) -> Result<bool, BrainError> {
        self.with_tx(|tx, _| {
            Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM commits WHERE device_id = ?1 AND command_id = ?2 AND request_hash = ?3)",
                params![commit.device_id, commit.command_id, commit.request_hash], |row| row.get(0))?)
        })
    }

    /// Resolve exactly the questions the person saw, or none of them. A repeated
    /// request reuses its commit even when the first response was lost. `nobody` takes the other
    /// side of a promise that was owed to the one who turns out to owe it.
    pub fn answer_promise_reviews(
        &self,
        commit: &Commit,
        promise_ids: &[String],
        promisor: Option<&str>,
        nobody: Option<&str>,
    ) -> Result<(), BrainError> {
        self.with_tx(|tx, context| {
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed { return Ok(()); }
            for id in promise_ids {
                let mut current = fetch_promise_tx(tx, id)?
                    .ok_or_else(|| BrainError::NotFound(format!("promise {id}")))?;
                if !matches!(current.status, PromiseStatus::Open | PromiseStatus::Snoozed) {
                    return Err(BrainError::InvalidTransition("promise is closed".into()));
                }
                let changed = tx.execute(
                    "UPDATE review_candidates SET resolved_seq = ?1 WHERE target_id = ?2 AND kind = 'promise_owner' AND resolved_seq IS NULL",
                    params![receipt.seq, id],
                )?;
                if changed != 1 {
                    return Err(BrainError::InvalidTransition("ownership question is closed".into()));
                }
                if let Some(person) = promisor {
                    // The person's word replaces what a voice said.
                    tx.execute("UPDATE promise_sides SET voiced = 0 WHERE promise_id = ?1", [id])?;
                    if current.beneficiary_id == person && let Some(nobody) = nobody {
                        // Remember who it was owed to, unless this Mac only filled that in.
                        tx.execute(
                            "INSERT INTO promise_sides (promise_id, meant_id) VALUES (?1, ?2)
                             ON CONFLICT(promise_id) DO UPDATE SET filled = 0,
                               meant_id = CASE WHEN filled THEN meant_id ELSE COALESCE(meant_id, ?2) END",
                            params![id, person],
                        )?;
                        tx.execute("UPDATE promises SET beneficiary_id = ?1 WHERE id = ?2", params![nobody, id])?;
                        current.beneficiary_id = nobody.to_owned();
                    }
                    validate_promisor(tx, &current, person)?;
                    tx.execute("UPDATE promises SET promisor_id = ?1 WHERE id = ?2", params![person, id])?;
                    context.touch(person);
                } else {
                    crate::promises::insert_history_row_tx(tx, id, receipt.seq, PromiseStatus::Discarded, Some(&current), None, None, None)?;
                }
                context.touch(&current.promisor_id);
                context.touch(&current.beneficiary_id);
            }
            Ok(())
        })
    }
}

fn validate_promisor(
    tx: &rusqlite::Transaction<'_>,
    current: &Promise,
    promisor_id: &str,
) -> Result<(), BrainError> {
    if !matches!(current.status, PromiseStatus::Open | PromiseStatus::Snoozed) {
        return Err(BrainError::InvalidTransition(format!(
            "promise is already {}",
            current.status.as_str()
        )));
    }
    if current.beneficiary_id == promisor_id {
        return Err(BrainError::Invalid(
            "promisor and beneficiary cannot be the same entity".into(),
        ));
    }
    let entity_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM entities WHERE id = ?1)",
        params![promisor_id],
        |row| row.get(0),
    )?;
    if !entity_exists {
        return Err(BrainError::NotFound(format!("entity {promisor_id}")));
    }
    Ok(())
}
