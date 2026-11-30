use std::path::{Path, PathBuf};
use std::sync::Arc;

use arca_connectors::{Calendar, Connectors, Kind, Recordings};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct SyncRequest {
    kind: Kind,
}

/// The desktop Brain file: `ARCA_BRAIN_DB`, or `brain.sqlite3` in the profile.
pub(crate) fn brain_path(profile: &Path) -> PathBuf {
    std::env::var_os("ARCA_BRAIN_DB").map_or_else(|| profile.join("brain.sqlite3"), PathBuf::from)
}

pub(crate) fn router(database: &Path) -> Router {
    let brain = brain_path(database.parent().unwrap_or(Path::new(".")));
    let recordings = std::env::var_os("ARCA_RECORDINGS_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::home_dir().map(|home| home.join("Library/Application Support/ArcaVoice"))
        })
        .unwrap_or_default();
    let connectors = Arc::new(Connectors::new(
        brain,
        Box::new(Recordings(recordings)),
        Box::new(Calendar),
    ));
    Router::new()
        .route("/v3/connectors/sync", post(sync))
        .route("/v3/connectors/status", get(status))
        .with_state(connectors)
}

async fn sync(
    State(connectors): State<Arc<Connectors>>,
    Json(request): Json<SyncRequest>,
) -> Result<Json<arca_connectors::Status>, StatusCode> {
    tokio::task::spawn_blocking(move || connectors.sync(request.kind))
        .await
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn status(State(connectors): State<Arc<Connectors>>) -> Result<Json<Value>, StatusCode> {
    let [recordings, calendar] = tokio::task::spawn_blocking(move || connectors.status())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(
        json!({"connectors": {"recordings": recordings, "calendar": calendar}}),
    ))
}
