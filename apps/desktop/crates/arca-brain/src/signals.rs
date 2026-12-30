//! Relationship signals and the Relationship OS aggregates: the 90-day
//! give/take temperature and the direct-contact heat. Signal rows follow the
//! document shape: the `(viewer, person, kind, event)` tuple is the
//! identity, replies carry the replied-to event and observed latency, and
//! weights apply only to give/take.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::entities::fetch_entity_tx;
use crate::error::BrainError;
use crate::events::fetch_event_tx;
use crate::model::{
    CONTACT_HALF_LIFE_DAYS, CONTACT_WINDOW_DAYS, ContactHeat, DAY_MS, RelationshipTemperature,
    Signal, SignalInput, SignalKind, TEMPERATURE_HALF_LIFE_DAYS, TEMPERATURE_MIN_SAMPLES,
    TEMPERATURE_WINDOW_DAYS, WriteOutcome,
};
use crate::store::{BrainStore, bad_stored};

pub(crate) const SIGNAL_COLUMNS: &str = "viewer_id, person_id, event_id, kind, occurred_at, \
     reply_to_event_id, reply_ms, weight";

pub(crate) fn signal_from_row(row: &rusqlite::Row<'_>) -> Result<Signal, rusqlite::Error> {
    let kind_text: String = row.get("kind")?;
    Ok(Signal {
        viewer_id: row.get("viewer_id")?,
        person_id: row.get("person_id")?,
        kind: SignalKind::from_db(&kind_text).map_err(|error| bad_stored(3, error))?,
        event_id: row.get("event_id")?,
        occurred_at: row.get("occurred_at")?,
        reply_to_event_id: row.get("reply_to_event_id")?,
        reply_ms: row.get("reply_ms")?,
        weight: row.get("weight")?,
    })
}

pub(crate) fn fetch_signal_tx(
    tx: &Transaction<'_>,
    viewer_id: &str,
    person_id: &str,
    kind: SignalKind,
    event_id: &str,
) -> Result<Option<Signal>, BrainError> {
    tx.query_row(
        &format!(
            "SELECT {SIGNAL_COLUMNS} FROM relationship_signals
             WHERE viewer_id = ?1 AND person_id = ?2 AND kind = ?3 AND event_id = ?4"
        ),
        params![viewer_id, person_id, kind.as_str(), event_id],
        signal_from_row,
    )
    .optional()
    .map_err(BrainError::from)
}

fn age_days(now_ms: i64, occurred_at: i64) -> f64 {
    let age_ms = (now_ms - occurred_at).max(0);
    age_ms as f64 / DAY_MS as f64
}

impl BrainStore {
    /// Record one observed contact, reply, or help. The
    /// `(viewer, person, kind, event)` tuple deduplicates: re-observing the
    /// same signal from the same event returns the stored row. Replies carry
    /// the replied-to event and the observed latency; give/take rows carry a
    /// weight of 1 to 3; direct contacts carry neither.
    pub fn add_signal(&self, mut input: SignalInput) -> Result<WriteOutcome<Signal>, BrainError> {
        if input.viewer_id == input.person_id {
            return Err(BrainError::Invalid(
                "a signal cannot pair an entity with itself".to_string(),
            ));
        }
        match input.kind {
            SignalKind::Reply => {
                if input.reply_to_event_id.is_none() || input.reply_ms.is_none() {
                    return Err(BrainError::Invalid(
                        "a reply signal carries reply_to_event_id and reply_ms".to_string(),
                    ));
                }
                if input.reply_ms.is_some_and(|ms| ms < 0) {
                    return Err(BrainError::Invalid(
                        "reply_ms must not be negative".to_string(),
                    ));
                }
                if input.weight.is_some() {
                    return Err(BrainError::Invalid(
                        "a reply signal carries no weight".to_string(),
                    ));
                }
            }
            SignalKind::Give | SignalKind::Take => {
                let weight_ok = input.weight.is_some_and(|weight| (1..=3).contains(&weight));
                if !weight_ok {
                    return Err(BrainError::Invalid(
                        "a give/take signal carries a weight between 1 and 3".to_string(),
                    ));
                }
                if input.reply_to_event_id.is_some() || input.reply_ms.is_some() {
                    return Err(BrainError::Invalid(
                        "a give/take signal carries no reply fields".to_string(),
                    ));
                }
            }
            SignalKind::DirectContact => {
                if input.weight.is_some()
                    || input.reply_to_event_id.is_some()
                    || input.reply_ms.is_some()
                {
                    return Err(BrainError::Invalid(
                        "a direct contact carries no weight and no reply fields".to_string(),
                    ));
                }
            }
        }
        self.with_tx(|tx, context| {
            input.viewer_id = crate::entities::resolve_redirect_tx(tx, &input.viewer_id)?;
            input.person_id = crate::entities::resolve_redirect_tx(tx, &input.person_id)?;
            if input.viewer_id == input.person_id {
                return Err(BrainError::Invalid(
                    "a signal cannot pair an entity with itself".into(),
                ));
            }
            if fetch_entity_tx(tx, &input.viewer_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {}", input.viewer_id)));
            }
            if fetch_entity_tx(tx, &input.person_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {}", input.person_id)));
            }
            if fetch_event_tx(tx, &input.event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {}", input.event_id)));
            }
            if let Some(reply_to) = &input.reply_to_event_id
                && fetch_event_tx(tx, reply_to)?.is_none()
            {
                return Err(BrainError::NotFound(format!("event {reply_to}")));
            }
            if let Some(existing) = fetch_signal_tx(
                tx,
                &input.viewer_id,
                &input.person_id,
                input.kind,
                &input.event_id,
            )? {
                return Ok(WriteOutcome::existing(existing));
            }
            tx.execute(
                "INSERT INTO relationship_signals (viewer_id, person_id, event_id, kind, \
                 occurred_at, reply_to_event_id, reply_ms, weight) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    input.viewer_id,
                    input.person_id,
                    input.event_id,
                    input.kind.as_str(),
                    input.occurred_at,
                    input.reply_to_event_id,
                    input.reply_ms,
                    input.weight
                ],
            )
            .map_err(BrainError::from)?;
            context.touch(&input.viewer_id);
            context.touch(&input.person_id);
            let stored = fetch_signal_tx(
                tx,
                &input.viewer_id,
                &input.person_id,
                input.kind,
                &input.event_id,
            )?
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
    /// each sum `weight * 0.5 ** (ageDays / 45)` over the observed helps in
    /// the window; the balance is reported only when at least
    /// [`TEMPERATURE_MIN_SAMPLES`](crate::TEMPERATURE_MIN_SAMPLES) helps were
    /// observed, matching the Relationship OS "insufficient observation" rule.
    pub fn relationship_temperature_as_of(
        &self,
        viewer_id: &str,
        person_id: &str,
        now_ms: i64,
    ) -> Result<RelationshipTemperature, BrainError> {
        let window_start = now_ms.saturating_sub(TEMPERATURE_WINDOW_DAYS * DAY_MS);
        self.with_tx(|tx, _| {
            let viewer_id = crate::entities::resolve_redirect_tx(tx, viewer_id)?;
            let person_id = crate::entities::resolve_redirect_tx(tx, person_id)?;
            let rows = tx
                .prepare(&format!(
                    "SELECT kind, weight, occurred_at FROM {} ORDER BY occurred_at, event_id",
                    crate::person_views::signals(
                        "original_viewer IN (SELECT ?1 UNION ALL SELECT id FROM redirects WHERE page = ?1)
                        AND original_person IN (SELECT ?2 UNION ALL SELECT id FROM redirects WHERE page = ?2)
                        AND kind IN ('give','take') AND occurred_at BETWEEN ?3 AND ?4"
                    )
                ))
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
            for (kind_text, weight, occurred_at) in rows {
                let kind = SignalKind::from_db(&kind_text).map_err(|error| bad_stored(0, error))?;
                let decayed = weight as f64
                    * 0.5f64.powf(age_days(now_ms, occurred_at) / TEMPERATURE_HALF_LIFE_DAYS);
                match kind {
                    SignalKind::Give => give += decayed,
                    SignalKind::Take => take += decayed,
                    SignalKind::DirectContact | SignalKind::Reply => {}
                }
            }
            Ok(RelationshipTemperature {
                viewer_id: viewer_id.to_string(),
                person_id: person_id.to_string(),
                give,
                take,
                balance: if samples >= TEMPERATURE_MIN_SAMPLES && give + take > 0.0 {
                    Some((give - take) / (give + take))
                } else {
                    None
                },
                samples,
                window_days: TEMPERATURE_WINDOW_DAYS,
            })
        })
    }

    /// The decayed direct-contact heat at the current time.
    pub fn contact_heat(
        &self,
        viewer_id: &str,
        person_id: &str,
    ) -> Result<ContactHeat, BrainError> {
        let now = crate::store::now_ms();
        self.contact_heat_as_of(viewer_id, person_id, now)
    }

    /// `heat = sum over distinct direct-contact days of 0.5 ** (ageDays / 30)`
    /// within the window, per the Relationship OS contact rule: the same day
    /// counts once however many channels carried it.
    pub fn contact_heat_as_of(
        &self,
        viewer_id: &str,
        person_id: &str,
        now_ms: i64,
    ) -> Result<ContactHeat, BrainError> {
        let window_start = now_ms.saturating_sub(CONTACT_WINDOW_DAYS * DAY_MS);
        self.with_tx(|tx, _| {
            let viewer_id = crate::entities::resolve_redirect_tx(tx, viewer_id)?;
            let person_id = crate::entities::resolve_redirect_tx(tx, person_id)?;
            let occurred: Vec<i64> = tx
                .prepare(&format!(
                    "SELECT occurred_at FROM {}",
                    crate::person_views::signals(
                        "original_viewer IN (SELECT ?1 UNION ALL SELECT id FROM redirects WHERE page = ?1)
                        AND original_person IN (SELECT ?2 UNION ALL SELECT id FROM redirects WHERE page = ?2)
                        AND kind = 'direct_contact' AND occurred_at BETWEEN ?3 AND ?4"
                    )
                ))
                .map_err(BrainError::from)?
                .query_map(params![viewer_id, person_id, window_start, now_ms], |row| {
                    row.get(0)
                })
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            let mut days: Vec<i64> = occurred.iter().map(|at| at / DAY_MS).collect();
            days.sort_unstable();
            days.dedup();
            let heat = days
                .iter()
                .map(|day| 0.5f64.powf(age_days(now_ms, day * DAY_MS) / CONTACT_HALF_LIFE_DAYS))
                .sum();
            Ok(ContactHeat {
                viewer_id: viewer_id.to_string(),
                person_id: person_id.to_string(),
                heat,
                contact_days: days.len() as i64,
                window_days: CONTACT_WINDOW_DAYS,
            })
        })
    }
}
