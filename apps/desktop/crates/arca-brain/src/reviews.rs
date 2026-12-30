use rusqlite::{OptionalExtension, params};

use crate::error::BrainError;
use crate::model::{Commit, Promise, PromiseStatus, WriteOutcome};
use crate::promises::fetch_promise_tx;
use crate::store::BrainStore;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewCandidate {
    pub id: String,
    pub kind: String,
    pub target_id: String,
    pub reason: String,
    pub resolved: bool,
    pub created_seq: i64,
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
            let existing = tx.query_row(
                "SELECT id, kind, target_id, reason, resolved_seq IS NOT NULL, created_seq FROM review_candidates WHERE id = ?1",
                params![id],
                |row| Ok(ReviewCandidate {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    target_id: row.get(2)?,
                    reason: row.get(3)?,
                    resolved: row.get(4)?,
                    created_seq: row.get(5)?,
                }),
            ).optional()?;
            if let Some(review) = existing {
                return Ok(WriteOutcome::existing(review));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Err(BrainError::Internal("review commit replayed without a row".into()));
            }
            tx.execute("INSERT INTO review_candidates (id, kind, target_id, reason, created_seq) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, kind, target_id, reason.trim(), receipt.seq])?;
            Ok(WriteOutcome::fresh(ReviewCandidate { id, kind: kind.into(), target_id: target_id.into(), reason: reason.trim().into(), resolved: false, created_seq: receipt.seq }))
        })
    }

    pub fn list_open_reviews(
        &self,
        kind: Option<&str>,
    ) -> Result<Vec<ReviewCandidate>, BrainError> {
        self.with_tx(|tx, _| {
            let mut statement = tx.prepare("SELECT id, kind, target_id, reason, created_seq FROM review_candidates WHERE resolved_seq IS NULL AND (?1 IS NULL OR kind = ?1) ORDER BY created_seq, id")?;
            let rows = statement.query_map(params![kind], |row| Ok(ReviewCandidate { id: row.get(0)?, kind: row.get(1)?, target_id: row.get(2)?, reason: row.get(3)?, resolved: false, created_seq: row.get(4)? }))?.collect::<Result<Vec<_>, _>>()?;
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

    /// A verdict written by the ownership answer, as opposed to a separate ledger action.
    pub fn ownership_resolved_at(&self, promise_id: &str, seq: i64) -> Result<bool, BrainError> {
        self.with_tx(|tx, _| {
            Ok(tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM review_candidates
             WHERE kind = 'promise_owner' AND target_id = ?1 AND resolved_seq = ?2)",
                params![promise_id, seq],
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
        self.change_voice_promisor(commit, promise_id, promisor_id, None)
    }

    pub fn change_voice_promisor(
        &self,
        commit: &Commit,
        promise_id: &str,
        promisor_id: &str,
        nobody: Option<&str>,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.with_tx(|tx, context| {
            let mut current = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(WriteOutcome::existing(current));
            }
            let beneficiary = current.beneficiary_id.clone();
            if beneficiary == promisor_id
                && let Some(nobody) = nobody
            {
                current.beneficiary_id = nobody.to_owned();
            }
            validate_promisor(tx, &current, promisor_id)?;
            tx.execute(
                "UPDATE promises SET promisor_id = ?1, beneficiary_id = ?2 WHERE id = ?3",
                params![promisor_id, current.beneficiary_id, promise_id],
            )?;
            context.touch(promisor_id);
            context.touch(&current.promisor_id);
            if beneficiary != current.beneficiary_id {
                context.touch(&beneficiary);
                context.touch(&current.beneficiary_id);
            }
            let updated = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::Internal("updated promise is missing".into()))?;
            Ok(WriteOutcome::fresh(updated))
        })
    }

    /// A voice-name change can invalidate an earlier ownership answer.
    pub fn reopen_promise_owner_review(
        &self,
        commit: &Commit,
        promise_id: &str,
        promisor: &str,
        reason: &str,
    ) -> Result<(), BrainError> {
        self.with_tx(|tx, context| {
            let current = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(());
            }
            validate_promisor(tx, &current, promisor)?;
            if promisor != current.promisor_id {
                tx.execute("UPDATE promises SET promisor_id = ?1 WHERE id = ?2", params![promisor, promise_id])?;
            }
            tx.execute(
                "INSERT INTO review_candidates (id, kind, target_id, reason, created_seq)
                 VALUES (?1, 'promise_owner', ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET resolved_seq = NULL, reason = excluded.reason, created_seq = excluded.created_seq",
                params![format!("review/promise_owner/{promise_id}"), promise_id, reason, receipt.seq],
            )?;
            context.touch(&current.promisor_id);
            context.touch(promisor);
            Ok(())
        })
    }

    pub fn promise_owner_review_rounds(&self, ids: &[String]) -> Result<Vec<i64>, BrainError> {
        self.with_tx(|tx, _| {
            let mut query = tx.prepare(
                "SELECT created_seq FROM review_candidates WHERE kind = 'promise_owner' AND target_id = ?1",
            )?;
            ids.iter().map(|id| {
                query.query_row([id], |row| row.get(0)).map_err(BrainError::from)
            }).collect()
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
                    if current.beneficiary_id == person && let Some(nobody) = nobody {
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
