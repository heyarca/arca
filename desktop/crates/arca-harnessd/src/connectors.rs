use std::path::PathBuf;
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

pub(crate) fn router(brain: PathBuf, owner: &str) -> Router {
    let recordings = std::env::var_os("ARCA_RECORDINGS_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::home_dir().map(|home| home.join("Library/Application Support/ArcaVoice"))
        })
        .unwrap_or_default();
    let connectors = Connectors::new(
        brain,
        Box::new(Recordings {
            root: recordings,
            owner: owner.into(),
        }),
        Box::new(Calendar),
    )
    .for_owner(owner);
    Router::new()
        .route("/v3/connectors/sync", post(sync))
        .route("/v3/connectors/status", get(status))
        .with_state(Arc::new(connectors))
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
