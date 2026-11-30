//! Give/take relationship signals and the 90-day relationship temperature.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::entities::fetch_entity_tx;
use crate::error::BrainError;
use crate::model::{
    DAY_MS, RelationshipTemperature, Signal, SignalDirection, SignalInput,
    TEMPERATURE_HALF_LIFE_DAYS, TEMPERATURE_MIN_SAMPLES, TEMPERATURE_WINDOW_DAYS, WriteOutcome,
    derived_id,
};
use crate::store::{BrainStore, bad_stored};

pub(crate) const SIGNAL_COLUMNS: &str =
    "id, viewer_id, person_id, direction, weight, occurred_at, source_ref";

pub(crate) fn signal_from_row(row: &rusqlite::Row<'_>) -> Result<Signal, rusqlite::Error> {
    let direction_text: String = row.get("direction")?;
    let source_ref_text: String = row.get("source_ref")?;
    Ok(Signal {
        id: row.get("id")?,
        viewer_id: row.get("viewer_id")?,
        person_id: row.get("person_id")?,
        direction: SignalDirection::from_db(&direction_text)
            .map_err(|error| bad_stored(3, error))?,
        weight: row.get("weight")?,
        occurred_at: row.get("occurred_at")?,
        source_ref: serde_json::from_str(&source_ref_text).map_err(|error| bad_stored(6, error))?,
    })
}

pub(crate) fn fetch_signal_tx(
    tx: &Transaction<'_>,
    signal_id: &str,
) -> Result<Option<Signal>, BrainError> {
    let statement = format!("SELECT {SIGNAL_COLUMNS} FROM relationship_signals WHERE id = ?1");
    tx.query_row(&statement, params![signal_id], signal_from_row)
        .optional()
        .map_err(BrainError::from)
}

fn age_days(now_ms: i64, occurred_at: i64) -> f64 {
    let age_ms = (now_ms - occurred_at).max(0);
    age_ms as f64 / DAY_MS as f64
}

impl BrainStore {
    /// Record one observed help. Identical content (viewer, person,
    /// direction, time, source reference) deduplicates onto one row, so the
    /// same help seen in two channels is not counted twice.
    pub fn add_signal(&self, input: SignalInput) -> Result<WriteOutcome<Signal>, BrainError> {
        if input.viewer_id == input.person_id {
            return Err(BrainError::Invalid(
                "a signal cannot pair an entity with itself".to_string(),
            ));
        }
        if !(1..=3).contains(&input.weight) {
            return Err(BrainError::Invalid(
                "signal weight must be between 1 and 3".to_string(),
            ));
        }
        let source_ref_text = serde_json::to_string(&input.source_ref)?;
        let signal_id = derived_id(
            "signal",
            &format!(
                "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
                input.viewer_id,
                input.person_id,
                input.direction.as_str(),
                input.occurred_at,
                source_ref_text
            ),
        );
        self.with_tx(|tx| {
            if fetch_entity_tx(tx, &input.viewer_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {}", input.viewer_id)));
            }
            if fetch_entity_tx(tx, &input.person_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {}", input.person_id)));
            }
            if let Some(existing) = fetch_signal_tx(tx, &signal_id)? {
                return Ok(WriteOutcome::existing(existing));
            }
            tx.execute(
                "INSERT INTO relationship_signals (id, viewer_id, person_id, direction, weight, \
                 occurred_at, source_ref) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    signal_id,
                    input.viewer_id,
                    input.person_id,
                    input.direction.as_str(),
                    input.weight,
                    input.occurred_at,
                    source_ref_text
                ],
            )
            .map_err(BrainError::from)?;
            let stored = fetch_signal_tx(tx, &signal_id)?
                .ok_or_else(|| BrainError::Internal("inserted signal is missing".to_string()))?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// The 90-day give/take aggregate at the current time.
    pub fn relationship_temperature(
        &self,
        viewer_id: &str,
        person_id: &str,
    ) -> Result<RelationshipTemperature, BrainError> {
        let now = crate::store::now_ms();
        self.relationship_temperature_as_of(viewer_id, person_id, now)
    }

    /// The 90-day give/take aggregate anchored at `now_ms`. Give and take
    /// each sum `weight * 0.5 ** (ageDays / 45)` over the window; the balance
    /// is reported only when at least
    /// [`TEMPERATURE_MIN_SAMPLES`](crate::TEMPERATURE_MIN_SAMPLES) helps were
    /// observed, matching the Relationship OS "insufficient observation" rule.
    pub fn relationship_temperature_as_of(
        &self,
        viewer_id: &str,
        person_id: &str,
        now_ms: i64,
    ) -> Result<RelationshipTemperature, BrainError> {
        let window_start = now_ms.saturating_sub(TEMPERATURE_WINDOW_DAYS * DAY_MS);
        self.with_tx(|tx| {
            let rows = tx
                .prepare(
                    "SELECT direction, weight, occurred_at FROM relationship_signals
                     WHERE viewer_id = ?1 AND person_id = ?2
                       AND occurred_at >= ?3 AND occurred_at <= ?4
                     ORDER BY occurred_at, id",
                )
                .map_err(BrainError::from)?
                .query_map(params![viewer_id, person_id, window_start, now_ms], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            let samples = rows.len() as i64;
            let mut give = 0.0;
            let mut take = 0.0;
            for (direction_text, weight, occurred_at) in rows {
                let direction = SignalDirection::from_db(&direction_text)
                    .map_err(|error| bad_stored(0, error))?;
                let decayed = weight as f64
                    * 0.5f64.powf(age_days(now_ms, occurred_at) / TEMPERATURE_HALF_LIFE_DAYS);
                match direction {
                    SignalDirection::Give => give += decayed,
                    SignalDirection::Take => take += decayed,
                }
            }
            let total = give + take;
            let balance = if samples >= TEMPERATURE_MIN_SAMPLES && total > 0.0 {
                Some((give - take) / total)
            } else {
                None
            };
            Ok(RelationshipTemperature {
                viewer_id: viewer_id.to_string(),
                person_id: person_id.to_string(),
                give,
                take,
                balance,
                samples,
                window_days: TEMPERATURE_WINDOW_DAYS,
            })
        })
    }
}
