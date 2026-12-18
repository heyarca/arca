//! The briefing wire API under the existing private daemon boundary:
//! `GET /v3/briefings`, `PUT /v3/briefings/settings` (revision-checked, audited),
//! `POST /v3/briefings/run` (idempotent by command id, honest queued status),
//! `POST /v3/briefings/history/clear`, and `GET /v3/briefings/locations?q=`.

use super::runner;
use super::store::{JobInsert, RunKind, SettingsWriteError};
use super::{BriefingSettings, run_json, state_json};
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
    Ok(Json(state_json(&s.briefing)?).into_response())
}

#[derive(Deserialize)]
pub(super) struct RunRequest {
    #[serde(rename = "commandId")]
    command_id: String,
}

/// An explicit user request. Idempotent by command id; one active or queued
/// manual job per profile. Quiet and busy deferrals return the honest queued
/// status instead of a false success.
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
    let failed = || super::super::Failure("briefing store is unavailable");
    let now = b.clock().now_ms();
    let existing = b
        .store
        .lock()
        .map_err(|_| failed())?
        .job_by_command(command)
        .map_err(|_| failed())?;
    if let Some(job) = existing {
        return Ok(Json(run_json(&job)).into_response());
    }
    let Some((revision, settings)) = runner::settings_of(b, now) else {
        return Err(failed());
    };
    if !settings.enabled || !settings.consent_to_model_processing {
        return Ok(bad_request("briefings are disabled"));
    }
    let id = {
        let Ok(mut store) = b.store.lock() else {
            return Err(failed());
        };
        if let Some(active) = store.active_manual().map_err(|_| failed())? {
            return Ok(Json(run_json(&active)).into_response());
        }
        let id = runner::manual_job_id(&b.owner, command);
        store
            .insert_job(JobInsert {
                id: &id,
                slot: None,
                command_id: Some(command),
                kind: RunKind::Manual,
                settings_revision: revision,
                scheduled_for: now,
                now,
            })
            .map_err(|_| failed())?;
        id
    };
    // The loop wakes immediately instead of waiting out the minute tick.
    b.notify.notify_one();
    let job = b
        .store
        .lock()
        .map_err(|_| failed())?
        .job(&id)
        .map_err(|_| failed())?
        .ok_or_else(failed)?;
    Ok(Json(run_json(&job)).into_response())
}

#[derive(Deserialize)]
pub(super) struct ClearRequest {
    #[serde(rename = "expectedRevision")]
    expected_revision: i64,
}

/// Hide every published briefing body. The revision check and the audit line
/// share one transaction; job slots and the dedup ledger survive so clearing
/// cannot replay old briefs.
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
        .history_cleared(&runner::clear_event_id(
            &s.briefing.owner,
            input.expected_revision,
            now,
        ));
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
mod tests {
    // Route presence is covered by the HTTP integration tests below.
}

#[cfg(test)]
mod http_tests {
    use super::super::schedule::Clock as _;
    use super::super::tests_support::*;
    use super::super::{BriefingSettings, RESERVED_THREAD};
    use super::*;
    use crate::desktop_chat::Service;
    use serde_json::{Value, json};
    use std::sync::Arc;
    use std::sync::Mutex;

    /// 2026-12-01 08:00 UTC.
    const MORNING: i64 = 1_796_112_000_000;

    struct Server {
        url: String,
        /// Keeps the profile directory alive for the whole test.
        _dir: tempfile::TempDir,
        b: super::super::BriefingApp,
        clock: super::super::schedule::TestClock,
        model: Arc<ScriptModel>,
        sources: Arc<FakeSources>,
        notes: Arc<CaptureNotifier>,
        _handle: tokio::task::JoinHandle<()>,
    }

    fn app_router(dir: &std::path::Path, b: super::super::BriefingApp) -> axum::Router {
        // The same handler set the daemon serves, minus the bearer middleware
        // (owned elsewhere) and without any engine process.
        let memory = b.memory.clone();
        let app = Arc::new(Service {
            state: dir.to_path_buf(),
            owner: "owner-1".into(),
            binary: dir.join("t3"),
            git_card_engine: false,
            voice_sessions: Default::default(),
            checkpoint_writes: Default::default(),
            turns: Default::default(),
            engine: tokio::sync::Mutex::new(None),
            engine_child: Default::default(),
            idle: Default::default(),
            memory,
            briefing: b,
            calendar: crate::desktop_chat::calendar::Calendar::with_provider(
                Arc::new(crate::desktop_chat::calendar::tests_support::Refusing),
                dir.join("calendar-writes.json"),
            ),
        });
        crate::desktop_chat::briefing::routes::router()
            .route("/v3/chat/threads", get(crate::desktop_chat::list))
            .route("/v3/chat/threads/{id}", get(crate::desktop_chat::detail))
            .route(
                "/v3/chat/threads/{id}/messages",
                post(crate::desktop_chat::turns::send),
            )
            .route(
                "/v3/chat/threads/{id}/stop",
                post(crate::desktop_chat::turns::stop),
            )
            .route(
                "/v3/chat/threads/{id}/delete",
                post(crate::desktop_chat::delete),
            )
            .route(
                "/v3/chat/threads/{id}/manage",
                post(crate::desktop_chat::threads::manage),
            )
            .with_state(app)
    }

    async fn server(now_ms: i64) -> Server {
        let dir = tempfile::tempdir().expect("temp dir");
        let (b, clock) = test_app(dir.path(), "owner-1", now_ms);
        let model = ScriptModel::new(Vec::new());
        let sources = FakeSources::new(super::super::evidence::ExternalEvidence::default());
        let notes = Arc::new(CaptureNotifier(Mutex::new(Vec::new())));
        b.set_model(model.clone());
        b.set_sources(sources.clone());
        b.set_notifier(notes.clone());
        let router = app_router(dir.path(), b.clone());
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        let handle = tokio::spawn(async move {
            axum::serve(listener, router).await.expect("serve");
        });
        Server {
            url,
            _dir: dir,
            b,
            clock,
            model,
            sources,
            notes,
            _handle: handle,
        }
    }

    impl Server {
        fn enable(&self) -> i64 {
            let now = self.clock.now_ms();
            let mut store = self.b.store.lock().expect("store");
            let (rev, mut next) = store.read_settings(now).expect("settings");
            next.enabled = true;
            next.consent_to_model_processing = true;
            store.write_settings(rev, &next, now).expect("enable").0
        }
        async fn get(&self, path: &str) -> (u16, Value) {
            let response = reqwest::get(format!("{}{path}", self.url))
                .await
                .expect("get");
            let status = response.status().as_u16();
            let body = response.json::<Value>().await.unwrap_or(Value::Null);
            (status, body)
        }
        async fn post(&self, path: &str, body: Value) -> (u16, Value) {
            let response = reqwest::Client::new()
                .post(format!("{}{path}", self.url))
                .json(&body)
                .send()
                .await
                .expect("post");
            let status = response.status().as_u16();
            let body = response.json::<Value>().await.unwrap_or(Value::Null);
            (status, body)
        }
        async fn put(&self, path: &str, body: Value) -> (u16, Value) {
            let response = reqwest::Client::new()
                .put(format!("{}{path}", self.url))
                .json(&body)
                .send()
                .await
                .expect("put");
            let status = response.status().as_u16();
            let body = response.json::<Value>().await.unwrap_or(Value::Null);
            (status, body)
        }
    }

    fn settings_body(expected: i64, change: impl FnOnce(&mut BriefingSettings)) -> Value {
        let mut settings = BriefingSettings {
            enabled: true,
            consent_to_model_processing: true,
            ..Default::default()
        };
        change(&mut settings);
        json!({"expectedRevision": expected, "settings": settings})
    }

    #[tokio::test]
    async fn settings_round_trip_conflicts_and_invalid_documents() {
        let server = server(MORNING).await;
        let (status, state) = server.get("/v3/briefings").await;
        assert_eq!(status, 200);
        assert_eq!(state["revision"], 0);
        assert_eq!(state["settings"]["enabled"], false);
        assert_eq!(state["settings"]["morningTime"], "08:00");
        assert_eq!(state["nextScheduledAt"], Value::Null);
        assert_eq!(state["recentRuns"], json!([]));
        // Valid write bumps the revision and audits the changed fields.
        let (status, state) = server
            .put(
                "/v3/briefings/settings",
                settings_body(0, |s| s.timezone = "Asia/Seoul".into()),
            )
            .await;
        assert_eq!(status, 200);
        assert_eq!(state["revision"], 1);
        assert_eq!(state["settings"]["timezone"], "Asia/Seoul");
        // Audit rows come oldest first; the first write changed consent fields too.
        assert_eq!(
            state["settingsAudit"][0]["fields"],
            json!(["enabled", "consentToModelProcessing", "timezone"])
        );
        // Stale revision is a 409 and writes nothing.
        let (status, _) = server
            .put(
                "/v3/briefings/settings",
                settings_body(0, |s| s.timezone = "UTC".into()),
            )
            .await;
        assert_eq!(status, 409);
        // Invalid document is a 400 and writes nothing.
        let (status, body) = server
            .put(
                "/v3/briefings/settings",
                settings_body(1, |s| s.timezone = "Mars/Olympus".into()),
            )
            .await;
        assert_eq!(status, 400);
        assert_eq!(body["code"], "badRequest");
        let (_, state) = server.get("/v3/briefings").await;
        assert_eq!(state["revision"], 1);
        // Enabling without consent is refused.
        let (status, _) = server
            .put(
                "/v3/briefings/settings",
                json!({"expectedRevision": 1, "settings": {"enabled": true}}),
            )
            .await;
        assert_eq!(status, 400);
    }

    #[tokio::test]
    async fn a_disabled_manual_run_is_refused_and_an_enabled_one_is_idempotent() {
        let server = server(MORNING).await;
        let (status, _) = server
            .post("/v3/briefings/run", json!({"commandId": "cmd-1"}))
            .await;
        assert_eq!(status, 400, "disabled briefings refuse explicit runs");
        server.enable();
        let (status, run) = server
            .post("/v3/briefings/run", json!({"commandId": "cmd-1"}))
            .await;
        assert_eq!(status, 200);
        assert_eq!(run["kind"], "manual");
        assert_eq!(run["status"], "queued");
        let id = run["id"].as_str().expect("run id").to_string();
        // Same command id replays the same run.
        let (status, again) = server
            .post("/v3/briefings/run", json!({"commandId": "cmd-1"}))
            .await;
        assert_eq!(status, 200);
        assert_eq!(again["id"], id);
        // One active manual job per profile: a different command id joins it.
        let (status, third) = server
            .post("/v3/briefings/run", json!({"commandId": "cmd-2"}))
            .await;
        assert_eq!(status, 200);
        assert_eq!(third["id"], id);
        // The state endpoint lists the run and schedules nothing extra.
        let (_, state) = server.get("/v3/briefings").await;
        assert_eq!(state["recentRuns"].as_array().expect("runs").len(), 1);
    }

    #[tokio::test]
    async fn locations_come_from_the_injected_geocoder_only() {
        let server = server(MORNING).await;
        server.sources.geocodes.lock().unwrap().push(Ok(vec![
            super::super::evidence::WeatherLocation {
                name: "Yeouido".into(),
                latitude: 37.5219,
                longitude: 126.9245,
            },
        ]));
        let (status, list) = server
            .get("/v3/briefings/locations?q=%EC%97%AC%EC%9D%BC%EB%8F%84")
            .await;
        assert_eq!(status, 200);
        assert_eq!(list[0]["name"], "Yeouido");
        assert_eq!(list[0]["latitude"], 37.5219);
        // Too-short queries never reach the network.
        let (status, _) = server.get("/v3/briefings/locations?q=y").await;
        assert_eq!(status, 400);
    }

    #[tokio::test]
    async fn the_reserved_thread_is_projected_read_only() {
        let server = server(MORNING + 60_000).await;
        server.enable();
        // Deliver one briefing through the real runner path.
        let web = super::super::evidence::BriefingSource {
            id: "feed-1#1".into(),
            kind: super::super::evidence::SourceChannel::Web,
            title: "Release notes".into(),
            excerpt: "Arca 3.2 shipped yesterday".into(),
            url: Some("https://example.com/notes".into()),
            fetched_at: super::super::schedule::iso(MORNING),
            record_id: None,
        };
        server
            .sources
            .evidence
            .lock()
            .unwrap()
            .sources
            .push(web.clone());
        server.model.answers.lock().unwrap().push(Ok(reply_for(
            &web.id,
            &web.excerpt,
            "Arca 3.2 shipped yesterday.",
        )));
        crate::desktop_chat::briefing::runner::run_once(&server.b).await;
        {
            let notes = server.notes.0.lock().unwrap();
            assert_eq!(notes.len(), 1);
            assert!(notes[0].1, "delivered with the alert allowed");
        }
        // The list shows the reserved row with briefing:true and no message bodies.
        let (status, rows) = server.get("/v3/chat/threads").await;
        assert_eq!(status, 200);
        let rows = rows.as_array().expect("rows");
        assert_eq!(rows.len(), 1, "no ordinary threads are invented");
        assert_eq!(rows[0]["id"], RESERVED_THREAD);
        assert_eq!(rows[0]["briefing"], true);
        assert_eq!(rows[0]["status"], "idle");
        assert_eq!(rows[0]["messages"], json!([]));
        // The detail carries the real assistant message with its briefing meta.
        let (status, view) = server.get("/v3/chat/threads/arca-briefings").await;
        assert_eq!(status, 200);
        assert_eq!(view["briefing"], true);
        let messages = view["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "assistant");
        assert!(
            messages[0]["markdown"]
                .as_str()
                .expect("markdown")
                .contains("Arca 3.2")
        );
        assert_eq!(messages[0]["briefing"]["kind"], "morning");
        assert_eq!(messages[0]["briefing"]["sources"][0]["id"], "feed-1#1");
        assert_eq!(view["runInProgress"], false);
        assert_eq!(view["pendingQuestions"], json!([]));
        // Every direct mutation is refused before any engine call.
        let (status, _) = server
            .post(
                "/v3/chat/threads/arca-briefings/messages",
                json!({"text": "hi", "messageId": "m-1"}),
            )
            .await;
        assert_eq!(status, 400);
        let (status, _) = server
            .post("/v3/chat/threads/arca-briefings/stop", json!({}))
            .await;
        assert_eq!(status, 400);
        // main's delete handler now answers Json (200) after the guard refuses the engine call.
        let (status, _) = server
            .post("/v3/chat/threads/arca-briefings/delete", json!({}))
            .await;
        assert_eq!(status, 200);
        let (status, _) = server
            .post(
                "/v3/chat/threads/arca-briefings/manage",
                json!({"action": "rename", "title": "x"}),
            )
            .await;
        assert_eq!(status, 400);
    }

    #[tokio::test]
    async fn clear_history_drops_the_row_and_bodies_but_keeps_the_runs() {
        let server = server(MORNING + 60_000).await;
        let rev = server.enable();
        let web = super::super::evidence::BriefingSource {
            id: "feed-clear".into(),
            kind: super::super::evidence::SourceChannel::Web,
            title: "Note".into(),
            excerpt: "a plain note".into(),
            url: None,
            fetched_at: super::super::schedule::iso(MORNING),
            record_id: None,
        };
        server
            .sources
            .evidence
            .lock()
            .unwrap()
            .sources
            .push(web.clone());
        server.model.answers.lock().unwrap().push(Ok(reply_for(
            &web.id,
            &web.excerpt,
            "A plain note.",
        )));
        crate::desktop_chat::briefing::runner::run_once(&server.b).await;
        assert_eq!(server.b.store.lock().unwrap().message_count().unwrap(), 1);
        // Stale revision cannot clear.
        let (status, _) = server
            .post(
                "/v3/briefings/history/clear",
                json!({"expectedRevision": rev - 1}),
            )
            .await;
        assert_eq!(status, 409);
        let (status, state) = server
            .post(
                "/v3/briefings/history/clear",
                json!({"expectedRevision": rev}),
            )
            .await;
        assert_eq!(status, 200);
        let audit = state["settingsAudit"].as_array().expect("audit");
        assert_eq!(
            audit.last().expect("clear audit")["fields"],
            json!(["historyCleared"])
        );
        // The thread row disappears until the next commit.
        let (status, rows) = server.get("/v3/chat/threads").await;
        assert_eq!(status, 200);
        assert_eq!(rows.as_array().expect("rows").len(), 0);
        // The delivered run and its audit survive; a clear cannot replay.
        let (_, state) = server.get("/v3/briefings").await;
        let runs = state["recentRuns"].as_array().expect("runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["status"], "delivered");
    }
}
