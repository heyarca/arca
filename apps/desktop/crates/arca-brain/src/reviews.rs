use rusqlite::{OptionalExtension, params};

use crate::error::BrainError;
use crate::model::{Commit, Promise, WriteOutcome};
use crate::promises::fetch_promise_tx;
use crate::store::BrainStore;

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
            let existing: Option<(String, String, String, Option<i64>)> = tx.query_row(
                "SELECT id, kind, target_id, resolved_seq FROM review_candidates WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            ).optional()?;
            if let Some((id, kind, target_id, resolved_seq)) = existing {
                return Ok(WriteOutcome::existing(ReviewCandidate { id, kind, target_id, reason: reason.into(), resolved: resolved_seq.is_some() }));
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
}
