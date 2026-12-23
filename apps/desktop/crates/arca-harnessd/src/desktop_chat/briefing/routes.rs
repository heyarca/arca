//! The briefing wire API under the existing private daemon boundary:
//! `GET /v3/briefings`, `PUT /v3/briefings/settings` (revision-checked, audited),
//! `POST /v3/briefings/run` (idempotent by command id),
//! `POST /v3/briefings/history/clear`, and `GET /v3/briefings/locations?q=`.

use super::store::SettingsWriteError;
use super::{BriefingSettings, event_json, state_json};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) fn router() -> Router<super::super::App> {
    Router::new()
        .route("/v3/briefings", get(state))
        .route("/v3/briefings/settings", put(update_settings))
        .route("/v3/briefings/run", post(run_now))
        .route("/v3/briefings/history/clear", post(clear_history))
        .route("/v3/briefings/locations", get(locations))
}

fn bad_request(message: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"code":"badRequest","message":message})),
    )
        .into_response()
}

fn conflict() -> Response {
    (
        StatusCode::CONFLICT,
        Json(
            json!({"code":"conflict","message":"the briefing settings changed; reload and retry"}),
        ),
    )
        .into_response()
}

async fn state(State(s): State<super::super::App>) -> Result<Json<Value>, super::super::Failure> {
    Ok(Json(state_json(&s.briefing)?))
}

#[derive(Deserialize)]
pub(super) struct SettingsUpdate {
    #[serde(rename = "expectedRevision")]
    expected_revision: i64,
    settings: BriefingSettings,
}

/// Validated, revision-checked write. A mismatch is a 409 with nothing written;
/// an invalid document is a 400 with nothing written; an accepted write bumps
/// the revision and audits the changed field names in one transaction.
async fn update_settings(
    State(s): State<super::super::App>,
    Json(input): Json<SettingsUpdate>,
) -> Result<Response, super::super::Failure> {
    let now = s.briefing.clock().now_ms();
    {
        let Ok(mut store) = s.briefing.store.lock() else {
            return Err(super::super::Failure("briefing store is unavailable"));
        };
        match store.write_settings(input.expected_revision, &input.settings, now) {
            Ok(_) => {}
            Err(SettingsWriteError::Conflict) => return Ok(conflict()),
            Err(SettingsWriteError::Invalid(message)) => return Ok(bad_request(message)),
        }
    }
    s.briefing.cloud_changed.notify_one();
    s.briefing.notify.notify_one();
    Ok(Json(state_json(&s.briefing)?).into_response())
}

#[derive(Deserialize)]
pub(super) struct RunRequest {
    #[serde(rename = "commandId")]
    command_id: String,
}

/// The morning message now, because the person asked in Settings. Idempotent by command id, and
/// not held back by quiet hours.
async fn run_now(
    State(s): State<super::super::App>,
    Json(input): Json<RunRequest>,
) -> Result<Response, super::super::Failure> {
    let command = input.command_id.trim();
    if command.is_empty()
        || command.len() > 128
        || !command
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Ok(bad_request(
            "commandId must be 1-128 letters, digits, dashes or underscores",
        ));
    }
    let b = &s.briefing;
    let event = super::super::agent_loop::ask_morning(b, command)?;
    b.notify.notify_one();
    Ok(Json(event_json(&event)).into_response())
}

#[derive(Deserialize)]
pub(super) struct ClearRequest {
    #[serde(rename = "expectedRevision")]
    expected_revision: i64,
}

/// Empties the old Briefings chat. The revision check and the audit line share one transaction;
/// messages in the main chat are not touched.
async fn clear_history(
    State(s): State<super::super::App>,
    Json(input): Json<ClearRequest>,
) -> Result<Response, super::super::Failure> {
    let now = s.briefing.clock().now_ms();
    {
        let Ok(mut store) = s.briefing.store.lock() else {
            return Err(super::super::Failure("briefing store is unavailable"));
        };
        match store.clear_history(input.expected_revision, now) {
            Ok(()) => {}
            Err(SettingsWriteError::Conflict) => return Ok(conflict()),
            Err(SettingsWriteError::Invalid(message)) => return Ok(bad_request(message)),
        }
    }
    // The open Briefings view must empty immediately: a refresh-only event with
    // a stable, never-alerting id goes out after the commit.
    s.briefing
        .notifier()
        .history_cleared(&format!("cleared-{}-{now}", input.expected_revision));
    Ok(Json(state_json(&s.briefing)?).into_response())
}

#[derive(Deserialize)]
pub(super) struct LocationsQuery {
    q: String,
}

/// The location picker behind the weather setting. Only an explicit request
/// hits the fixed public geocoding endpoint; nothing is guessed from IP.
async fn locations(
    State(s): State<super::super::App>,
    Query(q): Query<LocationsQuery>,
) -> Result<Response, super::super::Failure> {
    let query = q.q.trim();
    if query.chars().count() < 2 || query.chars().count() > 100 {
        return Ok(bad_request("q must be 2 to 100 characters"));
    }
    match s.briefing.sources().geocode(query).await {
        Ok(list) => Ok(Json(list).into_response()),
        Err(reason) => {
            eprintln!("Arca briefings: location lookup failed: {reason}");
            Err(super::super::Failure("location lookup failed"))
        }
    }
}

#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;
