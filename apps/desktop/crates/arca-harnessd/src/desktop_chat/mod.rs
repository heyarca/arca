//! Private desktop profile. The authenticated daemon owns a lazy, pinned T3 process.
mod admin;
mod agent_loop;
mod approvals;
mod asks;
mod brain;
mod briefing;
mod calendar;
mod captain;
mod chat_sync;
mod checkpoints;
mod cloud_memory;
mod composer;
mod engine;
mod git;
mod idle;
#[cfg(target_os = "macos")]
mod meeting_media;
#[cfg(target_os = "macos")]
mod meetings;
mod memory_import;
mod notes;
mod ops;
mod overlap;
mod people_identity;
mod picker;
mod projects;
mod questions;
mod runs;
mod saved;
mod schedules;
mod search;
mod setup;
mod skill_links;
mod talk;
mod terminal;
mod threads;
mod todos;
mod turns;
use crate::{CallerAuthenticator, CallerSecret, Error};
use arca_harness_api::{ServiceIdentity, UserId};
use arca_t3::{T3Client, T3Error};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use engine::{Engine, EngineChild, random_id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{ffi::OsString, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::Mutex;

type Result<T> = std::result::Result<T, Failure>;
#[derive(Debug)]
struct Failure(&'static str);

/// The 400 response for actions the reserved Briefings conversation refuses;
/// `Failure` alone would read as an engine outage.
fn readonly_thread() -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"code":"badRequest","message":"the Briefings conversation is read-only"})),
    )
        .into_response()
}
impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self("engine I/O failed")
    }
}
impl From<T3Error> for Failure {
    fn from(e: T3Error) -> Self {
        match e {
            T3Error::Rejected { summary, failure } => {
                let message = failure
                    .errors
                    .iter()
                    .find_map(|error| {
                        ["detail", "reason", "message"].iter().find_map(|key| {
                            error.raw[*key].as_str().filter(|value| !value.is_empty())
                        })
                    })
                    .unwrap_or(&summary);
                Self(Box::leak(
                    message
                        .chars()
                        .take(400)
                        .collect::<String>()
                        .into_boxed_str(),
                ))
            }
            T3Error::Protocol { .. } => Self("incompatible engine response"),
            _ => Self("engine connection failed"),
        }
    }
}
/// A send was refused because what the caller saw is no longer what is on record: nothing left,
/// and the caller reads the record again. A 409 instead of the generic 503.
const SHARE_CHANGED: &str = "the shared notes changed since they were shown";
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        eprintln!("Arca chat: {}", self.0);
        if self.0 == SHARE_CHANGED {
            return (
                StatusCode::CONFLICT,
                Json(json!({"code":"changed","message":self.0})),
            )
                .into_response();
        }
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"code":"unavailable","message":self.0})),
        )
            .into_response()
    }
}
struct Service {
    state: PathBuf,
    owner: String,
    binary: PathBuf,
    git_card_engine: bool,
    voice_sessions: talk::Sessions,
    checkpoint_writes: std::sync::Mutex<std::collections::HashSet<String>>,
    /// Reviewed calendar events: the writable calendars and one confirmed write per key.
    calendar: calendar::Calendar,
    turns: Arc<tokio::sync::RwLock<()>>,
    engine: Mutex<Option<Engine>>,
    engine_child: EngineChild,
    idle: idle::Activity,
    memory: Arc<brain::Memory>,
    briefing: briefing::BriefingApp,
}
type App = Arc<Service>;
/// The refusal while an update is about to restart the app.
const UPDATING: &str = "restarting to update";
impl Service {
    fn admit_turn(&self) -> Result<idle::Turn> {
        let guard = self
            .turns
            .clone()
            .try_read_owned()
            .map_err(|_| Failure(UPDATING))?;
        Ok(self.idle.turn(guard))
    }

    async fn engine(&self) -> Result<tokio::sync::MappedMutexGuard<'_, Engine>> {
        self.idle.touch();
        let mut g = self.engine.lock().await;
        if g.is_none() || !self.engine_child.alive().await {
            *g = None;
            *g = Some(Engine::start(&self.engine_child, &self.binary, &self.state).await?);
        }
        Ok(tokio::sync::MutexGuard::map(g, |e| e.as_mut().unwrap()))
    }
    async fn rpc(&self) -> Result<T3Client> {
        Ok(self.engine().await?.rpc.clone())
    }
    /// Threads no client may see or reach: the old memory thread, and the ones in which only a
    /// message of Arca's is being written.
    fn hidden(&self) -> Vec<String> {
        let mut ids = captain::load(&self.state).drafts;
        ids.extend(self.memory.memory_thread());
        ids
    }
    fn require_visible(&self, id: &str) -> Result<()> {
        if self.hidden().iter().any(|hidden| hidden == id) {
            return Err(Failure("unknown chat thread"));
        }
        Ok(())
    }
    async fn detail(&self, id: &str) -> Result<Value> {
        let projection = self.projection(id).await?;
        projects::require_worktree(&self.state, id, &projection["thread"])?;
        Ok(projection)
    }
    async fn projection(&self, id: &str) -> Result<Value> {
        Ok(self.thread_snapshot(id).await?["projection"].clone())
    }
    async fn thread_snapshot(&self, id: &str) -> Result<Value> {
        if !valid_thread_id(id) {
            return Err(Failure("unknown chat thread"));
        }
        let v = self
            .engine()
            .await?
            .read(&format!("/api/orchestration/threads/{id}"))
            .await?;
        if v["projection"]["thread"]["id"] != id {
            return Err(Failure("unknown chat thread"));
        }
        Ok(v)
    }
}
pub async fn serve(args: Vec<OsString>) -> std::result::Result<(), Error> {
    use std::io::Read;
    // The last argument is where the shell keeps this account's folder. It differs from the
    // profile only when an earlier beta moved the folder and left a link behind.
    let (dir, binary, owner, account) = match args.as_slice() {
        [dir, binary, owner] => (dir, binary, owner, dir),
        [dir, binary, owner, account] => (dir, binary, owner, account),
        _ => {
            return Err(Error::Config(
                "desktop chat requires profile, bundled executable and owner".into(),
            ));
        }
    };
    let state = PathBuf::from(dir);
    let mut key = String::new();
    std::io::stdin().take(129).read_to_string(&mut key)?;
    if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Config("invalid desktop bootstrap".into()));
    }
    let uid = UserId(
        owner
            .to_str()
            .ok_or_else(|| Error::Config("invalid owner".into()))?
            .into(),
    );
    let secret = CallerSecret::new(key);
    let brain_path = state.join("brain.sqlite3");
    let memory = arca_brain::BrainStore::open_for_owner(&brain_path, &uid.0)
        .and_then(|store| brain::Memory::with_store(store, state.join("memory-thread")))
        .map_err(|e| Error::Config(format!("cannot open the desktop Brain: {e}")))?;
    let binary = PathBuf::from(binary);
    let memory = Arc::new(memory);
    let briefing = briefing::Briefing::open(&state, memory.clone())?;
    let app = Arc::new(Service {
        state: state.clone(),
        owner: uid.0.clone(),
        git_card_engine: git::patched_engine(&binary),
        binary,
        checkpoint_writes: Default::default(),
        turns: Default::default(),
        engine: Mutex::new(None),
        engine_child: Default::default(),
        idle: Default::default(),
        memory,
        voice_sessions: Mutex::default(),
        briefing: briefing.clone(),
        calendar: calendar::Calendar::open(&state),
    });
    briefing.attach(app.clone());
    let (stop_loop, agent_loop) = agent_loop::spawn(&briefing);
    let update_state = app.clone();
    let reaper = idle::reap(app.clone());
    let _due = asks::watch_due(app.clone());
    let _notes = notes::spawn(app.clone());
    let routes = chat_router(app.clone());
    #[cfg(target_os = "macos")]
    let routes = routes.merge(meetings::account_router(app.clone(), account.as_ref())?);
    let relay_chat = routes.clone().layer(axum::middleware::from_fn_with_state(
        app.clone(),
        idle::relay_request,
    ));
    let routes = routes.merge(arca_relay_link::routes(relay_chat, uid.0.clone()));
    // Reviewed calendar events stay off the phone relay's copy of the chat
    // routes: only this Mac's shell may list calendars or confirm a write.
    let routes = routes.merge(calendar::router(app.clone()));
    let routes = routes.merge(cloud_memory::router(&app)?);
    // The relay has no routes for local raw recording bytes or waveforms.
    #[cfg(target_os = "macos")]
    let routes = routes.merge(meeting_media::router(&state));
    // Desktop-only routes stay off the phone relay's copy of the router.
    let routes = routes.merge(people_identity::router(app.clone()));
    let routes = routes
        .route(
            "/v3/chat/threads/{id}/saved",
            get(saved::detail).with_state(app.clone()),
        )
        .route(
            "/desktop-window/visibility",
            post(idle::window_visibility).with_state(app.clone()),
        )
        // The shell holds this response open while Squirrel stages a restart.
        .route(
            "/desktop-update/reserve",
            post(reserve_update).with_state(update_state),
        );
    let router = crate::tcp::authenticated_router(
        routes,
        Arc::new(CallerAuthenticator::new(uid.clone(), secret.clone())),
        ServiceIdentity {
            issuer: "https://arca-the-zone-bio.vercel.app".into(),
            user_id: uid,
        },
        secret,
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    println!("listening {}", listener.local_addr()?.port());
    let result = tokio::select! {
        result = axum::serve(listener, router).into_future() => result,
        _ = crate::shutdown_signal() => Ok(()),
        _ = reaper => Ok(()),
    };
    app.engine_child.close();
    // Let a message Arca is writing finish and stop the next one from starting. One that is cut
    // off is written again after the next start.
    let _ = stop_loop.send(true);
    let mut agent_loop = agent_loop;
    if tokio::time::timeout(Duration::from_secs(5), &mut agent_loop)
        .await
        .is_err()
    {
        agent_loop.abort();
        let _ = agent_loop.await;
    }
    // Reap T3 before the shell can reopen this profile. Dropping the runtime
    // alone can leave the old process holding the profile's server lock.
    if let Err(error) = app.engine_child.stop().await {
        eprintln!("Arca engine shutdown: {}", error.0);
    }
    Ok(result?)
}
fn chat_router(app: App) -> Router {
    Router::new()
        .merge(briefing::routes::router())
        .route("/v3/chats/sync", post(chat_sync::exchange))
        .route("/v3/chat/threads", get(list).post(create))
        .route("/v3/chat/main", post(agent_loop::claim_main))
        .route("/v3/chat/main/model", post(agent_loop::pick_model))
        .route("/v3/chat/talk/sessions", post(talk::open))
        .route("/v3/chat/talk/sessions/{id}/messages", post(talk::turn))
        .route("/v3/chat/talk/sessions/{id}/close", post(talk::close))
        .route(
            "/v3/chat/providers",
            get(providers).post(admin::add_instance),
        )
        .route(
            "/v3/chat/providers/{id}/instance",
            get(admin::instance).post(admin::update_instance),
        )
        .route("/v3/chat/providers/t3/import", post(setup::import_t3))
        .route("/v3/chat/providers/{id}/{action}", post(setup::action))
        .route("/v3/chat/threads/{id}", get(detail))
        .route("/v3/chat/threads/{id}/work/{item}", get(work_output))
        .route("/v3/chat/threads/{id}/messages", post(turns::send))
        .route(
            "/v3/chat/threads/{id}/queue/{run}",
            post(turns::update_queued),
        )
        .route(
            "/v3/chat/threads/{id}/questions/{request}",
            post(questions::answer),
        )
        .route(
            "/v3/chat/threads/{id}/questions/{request}/dismiss",
            post(questions::dismiss),
        )
        .route(
            "/v3/chat/threads/{id}/mcp-sign-in/{step}",
            post(approvals::mcp_sign_in),
        )
        .route(
            "/v3/chat/threads/{id}/approvals/{request}",
            post(approvals::respond),
        )
        .route("/v3/chat/threads/{id}/asks/{ask}", post(asks::act))
        .route("/v3/chat/threads/{id}/stop", post(turns::stop_from))
        .route("/v3/chat/threads/{id}/force-stop", post(runs::force_stop))
        .route(
            "/v3/chat/threads/{id}/queue-resume",
            post(runs::resume_queue),
        )
        .route("/v3/chat/threads/{id}/fork", post(runs::fork))
        .route(
            "/v3/chat/threads/{id}/subagents/{child}/stop",
            post(runs::stop_subagent),
        )
        .route("/v3/chat/threads/{id}/notes", post(captain::post_note))
        .route(
            "/v3/chat/threads/{id}/move-to-worktree",
            post(overlap::move_to_worktree),
        )
        .route("/v3/chat/captain/runs", post(captain::start_split))
        .route(
            "/v3/chat/attachments",
            post(turns::upload).layer(axum::extract::DefaultBodyLimit::max(
                turns::MAX_FILE_BYTES as usize,
            )),
        )
        .route(
            "/v3/chat/threads/{id}/attachments/{file}",
            get(turns::attachment),
        )
        .route("/v3/chat/threads/{id}/delete", post(delete))
        .route(
            "/v3/chat/threads/{id}/to-project",
            post(projects::from_thread),
        )
        .route("/v3/chat/threads/{id}/manage", post(threads::manage))
        .route("/v3/chat/archived", get(threads::archived))
        .route("/v3/chat/search", get(search::search))
        .route("/v3/gestures", post(gesture))
        .route("/v3/memory/days/{day}/summary", post(brain::summarize_day))
        .route("/v3/chat/projects", get(projects::list).post(projects::add))
        .route("/v3/chat/projects/new", post(projects::create_new))
        .route("/v3/chat/projects/clone", post(projects::clone_repo))
        .route("/v3/chat/projects/{id}", post(projects::edit))
        .route("/v3/chat/projects/{id}/branches", get(projects::branches))
        .route(
            "/v3/chat/projects/{id}/worktrees/cleanup",
            post(projects::cleanup_worktrees),
        )
        .route(
            "/v3/chat/threads/{id}/workspace",
            get(projects::workspace_folder),
        )
        .route("/v3/chat/threads/{id}/diff", get(checkpoints::diff))
        .route(
            "/v3/chat/threads/{id}/runs/{run}/diff",
            get(checkpoints::turn_diff),
        )
        .route(
            "/v3/chat/threads/{id}/runs/{run}/revert",
            get(checkpoints::preview).post(checkpoints::revert),
        )
        .route(
            "/v3/chat/threads/{id}/runs/{run}/revert/{request}",
            get(checkpoints::status),
        )
        .route(
            "/v3/chat/threads/{id}/runs/{run}/rewind",
            post(checkpoints::rewind_keep),
        )
        .route("/v3/chat/threads/{id}/git", get(git::status).post(git::act))
        .route("/v3/chat/threads/{id}/git/branches", get(git::branches))
        .route("/v3/chat/threads/{id}/git/live", get(git::live))
        .route("/v3/chat/threads/{id}/pr", get(git::pull_request))
        .route("/v3/chat/threads/{id}/review", get(git::review))
        .route(
            "/v3/chat/threads/{id}/review/commits",
            get(git::review_commits),
        )
        .route("/v3/chat/composer/files", get(composer::files))
        .route("/v3/chat/composer/commands", get(composer::commands))
        .route(
            "/v3/chat/skill-links",
            get(skill_links::list).post(skill_links::link),
        )
        .route("/v3/chat/files/markdown", get(projects::read_markdown))
        .route("/v3/chat/files/image", get(projects::read_image))
        .route("/v3/chat/files/open-editor", post(projects::open_file))
        .route("/v3/chat/files/read", get(projects::read_file))
        .route(
            "/v3/chat/threads/{id}/renders/{file}",
            get(projects::render_page),
        )
        .route("/v3/chat/files/entries", get(projects::entries))
        .route("/v3/chat/files/find", get(projects::find))
        .route("/v3/chat/files/grep", get(projects::grep))
        .route("/v3/chat/editors", get(projects::editors))
        .route(
            "/v3/chat/settings",
            get(admin::settings).post(admin::update_settings),
        )
        .route("/v3/chat/diagnostics", get(admin::diagnostics))
        .route("/v3/chat/storage", get(ops::storage))
        .route("/v3/chat/storage/cleanup", post(ops::run_cleanup))
        .route("/v3/chat/usage", get(ops::usage))
        .route("/v3/chat/usage/prices", post(ops::refresh_prices))
        .route(
            "/v3/chat/keybindings",
            get(ops::keybindings).post(ops::set_keybinding),
        )
        .route(
            "/v3/chat/secrets",
            get(ops::secrets).post(ops::add_secret_provider),
        )
        .route("/v3/chat/secrets/check", post(ops::check_secret))
        .route(
            "/v3/chat/secrets/{id}/remove",
            post(ops::remove_secret_provider),
        )
        .route(
            "/v3/chat/agent-sessions",
            get(ops::scan_sessions).post(ops::import_sessions),
        )
        .route("/v3/chat/acp", get(ops::acp_search).post(ops::acp_add))
        .route(
            "/v3/chat/projects/{id}/settings",
            get(admin::project_settings).post(admin::update_project_settings),
        )
        .route(
            "/v3/chat/threads/{id}/secrets/{item}",
            post(admin::answer_secret),
        )
        .route("/v3/chat/terminal/{id}/stream", get(terminal::stream))
        .route("/v3/chat/terminal/{id}/write", post(terminal::write))
        .route("/v3/chat/terminal/{id}/close", post(terminal::close))
        .route("/v3/chat/terminal/{id}/resize", post(terminal::resize))
        .route("/v3/chat/terminal/{id}/actions", get(terminal::actions))
        .route(
            "/v3/chat/terminal/{id}/actions/import",
            post(terminal::import_actions),
        )
        .route("/v3/chat/terminal/{id}/run", post(terminal::run))
        .route("/v3/chat/terminal/{id}/clear", post(terminal::clear))
        .route("/v3/chat/preview/servers", get(terminal::servers))
        .route(
            "/v3/chat/threads/{id}/open-editor",
            post(projects::open_editor),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            app.clone(),
            idle::request,
        ))
        .route("/v3/chat/activity-days", get(activity_days))
        .route("/v3/chat/map", get(overlap::map))
        .route(
            "/v3/chat/captain/settings",
            get(captain::settings).post(captain::update_settings),
        )
        .route("/v3/brain/people", get(people))
        .route("/v3/brain/promises", get(promise_counts).post(todos::add))
        .route("/v3/brain/promises/{id}/state", post(todos::set_state))
        .route("/v3/chat/asks", get(open_asks))
        .route("/v3/skills", get(skills))
        .route("/v3/memory", get(brain::index))
        .route("/v3/memory/sequence", get(brain::sequence))
        .route("/v3/memory/search", get(brain::search))
        .route("/v3/memory/writings", get(brain::writings))
        .route("/v3/memory/writings/forget", post(brain::forget_writing))
        .route("/v3/memory/days", get(brain::days))
        .route("/v3/memory/entities/{id}", get(brain::entity))
        .route("/v3/memory/documents", get(memory_import::documents))
        .route("/v3/notes", get(notes::list))
        .route("/v3/notes/search", get(notes::search))
        .route("/v3/notes/sync", post(notes::sync))
        .route(
            "/v3/notes/{id}",
            get(notes::read)
                .post(notes::save)
                .layer(axum::extract::DefaultBodyLimit::max(notes::BODY_LIMIT)),
        )
        .route("/v3/notes/{id}/settle", post(notes::settle))
        .route("/v3/notes/{id}/delete", post(notes::delete))
        .route("/v3/notes/{id}/sorting/undo", post(notes::undo))
        .route(
            "/v3/memory/import",
            get(memory_import::status).post(memory_import::start),
        )
        .route("/v3/memory/import/scan", get(memory_import::scan))
        .route("/v3/memory/import/cancel", post(memory_import::cancel))
        .route(
            "/v3/memory/import/slack/connect",
            post(memory_import::connect_slack),
        )
        .with_state(app.clone())
        .merge(crate::connectors::router(
            app.state.join("brain.sqlite3"),
            &app.owner,
        ))
}

async fn reserve_update(State(s): State<App>) -> Result<Response> {
    let Ok(guard) = s.turns.clone().try_write_owned() else {
        return Ok(StatusCode::CONFLICT.into_response());
    };
    let path = s.state.join("engine/userdata/statev2.sqlite");
    if tokio::task::spawn_blocking(move || brain::active_chat(&path, None))
        .await
        .map_err(|_| Failure("could not check active turns"))??
    {
        return Ok(StatusCode::CONFLICT.into_response());
    }
    use futures_util::StreamExt;
    let accepted = futures_util::stream::iter([Ok(String::from("reserved\n"))]);
    let body = accepted.chain(futures_util::stream::once(async move {
        let _guard = guard;
        std::future::pending::<std::result::Result<String, std::convert::Infallible>>().await
    }));
    Ok(axum::body::Body::from_stream(body).into_response())
}
/// Read only calendar days from the pinned engine projection. World does not
/// need to launch the engine or transfer every conversation's message bodies.
async fn activity_days(State(s): State<App>) -> Result<Json<Vec<String>>> {
    let path = s.state.join("engine/userdata/statev2.sqlite");
    let hidden = s.memory.memory_thread();
    tokio::task::spawn_blocking(move || {
        if !path.try_exists()? {
            return Ok(Json(Vec::new()));
        }
        let read = |_| Failure("could not read chat activity");
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(read)?;
        let mut query = db
            .prepare(
                "SELECT DISTINCT date(m.created_at, 'localtime') AS day
             FROM orchestration_v2_projection_messages m
             JOIN orchestration_v2_projection_threads t ON t.thread_id = m.thread_id
             WHERE t.deleted_at IS NULL AND t.thread_id IS NOT ?1
               AND m.role IN ('user', 'assistant') ORDER BY day",
            )
            .map_err(read)?;
        let days = query
            .query_map([hidden], |r| r.get::<_, String>(0))
            .map_err(read)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(read)?;
        Ok(Json(days))
    })
    .await
    .map_err(|_| Failure("could not read chat activity"))?
}

async fn list(State(s): State<App>) -> Result<Json<Value>> {
    // The reserved conversation projects from the briefing store alone, so it
    // stays visible whenever the engine cannot answer. Normal history is never
    // invented in that case: the row list holds exactly what was readable.
    let briefing_row = briefing::list_row(&s.briefing)?;
    let live = match s.engine.try_lock() {
        Ok(guard) => match guard.as_ref() {
            Some(engine) if s.engine_child.alive().await => cache_threads(&s, engine)
                .await
                .inspect_err(|e| eprintln!("Arca thread list refresh: {}", e.0))
                .ok(),
            _ => None,
        },
        Err(_) => None,
    };
    let mut rows = match live {
        Some(rows) => rows,
        None => match saved::list(&s).await {
            Ok(rows) => rows,
            Err(_) if briefing_row.is_some() => Vec::new(),
            Err(e) => return Err(e),
        },
    };
    schedules::decorate(&s.state, &mut rows);
    agent_loop::show_row(&s, &mut rows);
    for phone in chat_sync::sidebar(&s.state)? {
        if !rows.iter().any(|row| row["id"] == phone["id"])
            && let Some(id) = phone["id"].as_str()
            && !chat_sync::has_engine_thread(&s.state, id)?
        {
            rows.push(phone);
        }
    }
    rows.retain(|row| {
        // Only Arca-generated IDs can have an isolation record. Keep the
        // existing sidebar metadata for other IDs from saved history.
        row["id"]
            .as_str()
            .filter(|id| valid_thread_id(id))
            .is_none_or(|id| projects::require_worktree(&s.state, id, row).is_ok())
    });

    if let Some(row) = briefing_row {
        rows.push(row);
    }
    Ok(Json(json!(rows)))
}

async fn cache_threads(s: &Service, engine: &Engine) -> Result<Vec<Value>> {
    let cache = s.state.join("thread-list.json");
    let v = engine.read("/api/orchestration/shell").await?;
    let rows = shell_rows(&v, &s.hidden())?;
    let bytes = serde_json::to_vec(&rows).map_err(|_| Failure("invalid thread list"))?;
    let tmp = cache.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, cache)?;
    Ok(rows)
}
/// A thread the app made (64 hex) or one imported from another agent (`import:claudeAgent:<uuid>`).
fn valid_thread_id(id: &str) -> bool {
    let imported = id.strip_prefix("import:").is_some_and(|rest| {
        rest.split_once(':').is_some_and(|(driver, session)| {
            matches!(driver, "claudeAgent" | "codex" | "pi")
                && session.len() <= 96
                && !session.is_empty()
                && session
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
    });
    imported || (id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}
/// The engine's project behind chats that belong to none. It has an English name of its own, and each
/// client says "no project" in the person's language when a row names none.
fn is_scratch(project: &Value) -> bool {
    let root = project["workspaceRoot"].as_str();
    root.is_some_and(|root| root.ends_with("/engine/scratch"))
}
/// Sidebar rows from engine thread shells, without the hidden ones.
fn shell_rows(shell: &Value, hidden: &[String]) -> Result<Vec<Value>> {
    let titles: std::collections::HashMap<_, _> = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| !is_scratch(p))
        .filter_map(|p| Some((p["id"].as_str()?, p["title"].as_str()?)))
        .collect();
    Ok(shell["threads"]
        .as_array()
        .ok_or(Failure("invalid thread list"))?
        .iter()
        .filter(|t| {
            t["id"]
                .as_str()
                .is_some_and(|id| valid_thread_id(id) && !hidden.iter().any(|h| h == id))
        })
        .map(|t| {
            let mut row = thread(t, &Value::Null);
            if let (Some(row), Some(state)) =
                (row.as_object_mut(), threads::shell_state(t).as_object())
            {
                row.extend(state.clone());
            }
            if let Some(count) = t["visibleItemCount"].as_u64() {
                row["empty"] = json!(count == 0 && t["latestRunId"].is_null());
            }
            row["system"] = json!(t["createdBy"] == "system");
            // The newest visible message in one line (the notch's main chat row).
            if let Some(text) = t["latestVisibleMessage"]["text"].as_str() {
                row["lastLine"] = json!(agent_loop::one_line(captain::strip_context(text), 160));
            }
            if t["title"].as_str().is_none_or(|title| {
                matches!(
                    title.trim().to_ascii_lowercase().as_str(),
                    "" | "arca chat" | "new chat" | "untitled" | "새 대화"
                )
            }) && let Some(text) = t["latestVisibleMessage"]["text"].as_str()
            {
                row["title"] = json!(agent_loop::one_line(captain::strip_context(text), 80));
            }
            if let Some(title) = t["projectId"].as_str().and_then(|id| titles.get(id)) {
                row["projectTitle"] = json!(title);
            }
            row
        })
        .collect())
}
fn turn_status<'a>(t: &'a Value, p: &'a Value) -> &'a str {
    active_run(p)
        .and_then(|run| run["status"].as_str())
        .or_else(|| {
            p["runs"]
                .as_array()?
                .iter()
                .find(|r| r["status"] == "queued")?["status"]
                .as_str()
        })
        .or_else(|| t["status"].as_str())
        .or_else(|| p["runs"].as_array()?.last()?["status"].as_str())
        .unwrap_or("idle")
}

fn active_run(p: &Value) -> Option<&Value> {
    p["runs"]
        .as_array()?
        .iter()
        .rev()
        .find(|r| turns::in_progress(r) && r["status"] != "queued")
}

fn thread(t: &Value, p: &Value) -> Value {
    let runs: std::collections::HashMap<_, _> = p["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r["id"].as_str()?, r)))
        .collect();
    let steers: std::collections::HashSet<_> = p["turnItems"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let mid = i["messageId"].as_str()?;
            turns::is_steer(i, mid).then_some(mid)
        })
        .collect();
    let messages = p["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| matches!(m["role"].as_str(), Some("user" | "assistant")) && !engine_wrote(m))
        .filter_map(|m| {
            if m["runId"]
                .as_str()
                .and_then(|id| runs.get(id))
                .is_some_and(|r| r["status"] == "rolled_back")
            {
                return None;
            }
            let mut row = message(m);
            if m["role"] == "user" {
                let run = m["runId"].as_str().and_then(|id| runs.get(id));
                if let Some(r) = run
                    && r["userMessageId"] == m["id"]
                {
                    if r["status"] == "cancelled" && r["startedAt"].is_null() {
                        return None;
                    }
                    if r["status"] == "queued" {
                        row["delivery"] = json!("queued");
                    }
                }
                if row["delivery"].is_null()
                    && m["id"].as_str().is_some_and(|id| steers.contains(id))
                {
                    row["delivery"] = json!("steered");
                }
            }
            Some(row)
        })
        .collect::<Vec<_>>();
    let activity = p["turnItems"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(work_item)
        .collect::<Vec<_>>();
    let active = active_run(p);
    json!({"activeRunId":active.and_then(|r|r["id"].as_str()),"activeRunStartedAt":active.and_then(|r|r["startedAt"].as_str().or_else(|| r["requestedAt"].as_str())),"activity":activity,"changes":projects::changes(p),"missingChanges":projects::missing_changes(p),"worktreePath":t["worktreePath"],"id":t["id"],"title":t["title"],"createdAt":t["createdAt"],"updatedAt":t["updatedAt"],"lastActivity":t["updatedAt"],"projectId":t["projectId"],"provider":t["modelSelection"].get("instanceId").unwrap_or(&t["providerInstanceId"]),"model":t["modelSelection"]["model"],"options":t["modelSelection"].get("options").cloned().unwrap_or_else(||json!([])),"accessMode":t["runtimeMode"],"interactionMode":t["interactionMode"],"pinned":t["pinnedAt"].is_string(),"archived":t["archivedAt"].is_string(),"status":turn_status(t, p),"messages":messages})
}
/// Whether the engine wrote this user message for the agent: the words that let a turn go on after a
/// restart or a usage limit, or news about background work. Nobody typed it, so no client shows it.
fn engine_wrote(m: &Value) -> bool {
    m["role"] == "user" && m["createdBy"] == "agent" && m["creationSource"] == "server"
}
/// One message as every client shows it: without the context or ground rules Arca put around it and
/// without the blocks its replies carry for the daemon.
fn message(m: &Value) -> Value {
    let text = m["text"].as_str().map_or(m["text"].clone(), |t| {
        json!(shown(m["role"].as_str().unwrap_or(""), t))
    });
    let mut row = json!({"id":m["id"],"role":m["role"],"markdown":text,"createdAt":m["createdAt"],"revision":m["updatedAt"],"runId":m["runId"]});
    // Arca's own follow-up on unfinished asks: a user-role message nobody typed.
    if m["role"] == "user" && m["createdBy"] == "system" && m["creationSource"] == "server" {
        row["sender"] = json!("arca");
    }
    if let Some(files) = m["attachments"].as_array().filter(|a| !a.is_empty()) {
        row["attachments"] = files
            .iter()
            .map(|a| json!({"id":a["id"],"type":a["type"],"name":a["name"],"mimeType":a["mimeType"],"sizeBytes":a["sizeBytes"]}))
            .collect();
    }
    row
}
fn shown(role: &str, text: &str) -> String {
    if role == "assistant" {
        agent_loop::visible(text)
    } else {
        agent_loop::without_rules(captain::strip_context(text)).to_owned()
    }
}
/// The same for a message of one chat. In the main chat an offer reads as text, because the person
/// answers it in their own words there.
fn shown_in(main: bool, role: &str, text: &str) -> String {
    let text = shown(role, text);
    if main && role == "assistant" {
        agent_loop::choices_as_text(&text)
    } else {
        text
    }
}
/// One compact work-log row (T3's work log): commands, file edits, searches, tools and
/// sub-agents. Conversation text and reasoning are not work rows.
pub(super) fn work_item(i: &Value) -> Option<Value> {
    let kind = i["type"].as_str()?;
    let detail = match kind {
        "command_execution" => i["input"].clone(),
        "file_change" => i["fileName"].clone(),
        "file_search" => i["pattern"].clone(),
        "web_search" => i["patterns"][0].clone(),
        "dynamic_tool" => i["toolName"].clone(),
        "subagent" => i["prompt"].clone(),
        "todo_list" => json!(i["steps"].as_array().map_or(0, Vec::len)),
        _ => return None,
    };
    let clip = |v: &Value| match v.as_str() {
        Some(s) => json!(s.chars().take(400).collect::<String>()),
        None => v.clone(),
    };
    // A to-do list keeps its steps so the work log can show them, not just how many there are.
    let steps = (kind == "todo_list").then(|| {
        json!(
            i["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .take(40)
                .map(|s| json!({"text":clip(&s["text"]),"status":s["status"]}))
                .collect::<Vec<_>>()
        )
    });
    let command = kind == "command_execution";
    // The engine withholds command output from thread snapshots and live events and sets
    // `outputOmitted`; `work_output` reads it when the row opens. Commands stay whole.
    let has_output = command
        && (i["outputOmitted"] == true || i["output"].as_str().is_some_and(|o| !o.is_empty()));
    Some(json!({
        "id":i["id"],"runId":i["runId"],"type":kind,"title":i["title"],"status":i["status"],
        "detail":if command { detail } else { clip(&detail) },"exitCode":i["exitCode"],
        "hasOutput":has_output,
        "additions":i["additions"],"deletions":i["deletions"],
        "childThreadId":i["childThreadId"],"result":clip(&i["result"]),"steps":steps,
        "startedAt":i["startedAt"],"completedAt":i["completedAt"],
        "htmlRender":projects::html_render(i),
    }))
}
/// The suffix T3 appends to text it cut for transport. Its single-item read keeps the first
/// 256 KiB of a command's input and output.
const ENGINE_TRUNCATION: &str = "\n… output truncated for transport";

/// The output of one command in the work log, read when the row is opened.
async fn work_output(
    State(s): State<App>,
    Path((id, item)): Path<(String, String)>,
) -> Result<Json<Value>> {
    if briefing::is_reserved(&id) || !valid_thread_id(&id) {
        return Err(Failure("unknown chat thread"));
    }
    s.require_visible(&id)?;
    Ok(Json(command_output(&s.rpc().await?, &id, &item).await?))
}
async fn command_output(rpc: &T3Client, thread: &str, item: &str) -> Result<Value> {
    let v = rpc
        .unary(
            "orchestration.getTurnItem",
            &json!({"threadId":thread,"itemId":item}),
        )
        .await?;
    let i = &v["item"];
    if i["type"] != "command_execution" {
        return Err(Failure("unknown work item"));
    }
    let raw = i["output"].as_str().unwrap_or_default();
    let (text, truncated) = raw
        .strip_suffix(ENGINE_TRUNCATION)
        .map_or((raw, false), |t| (t, true));
    Ok(json!({
        "output": (!text.is_empty()).then_some(text),
        "outputTruncated": truncated,
        "exitCode": i["exitCode"],
        "status": i["status"],
    }))
}
fn merge_phone_messages(view: &mut Value, phone: Vec<Value>) -> Result<()> {
    if phone.is_empty() {
        return Ok(());
    }
    let rows = view["messages"]
        .as_array_mut()
        .ok_or(Failure("invalid thread messages"))?;
    rows.extend(phone);
    rows.sort_by(|a, b| {
        a["createdAt"]
            .as_str()
            .cmp(&b["createdAt"].as_str())
            .then(a["id"].as_str().cmp(&b["id"].as_str()))
    });
    Ok(())
}

async fn detail(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    if briefing::is_reserved(&id) {
        return Ok(Json(briefing::detail_view(&s.briefing)?));
    }
    s.require_visible(&id)?;
    let phone = chat_sync::phone_messages(&s.state, &id)?;
    if !phone.is_empty() && !chat_sync::has_engine_thread(&s.state, &id)? {
        let mut view = chat_sync::sidebar(&s.state)?
            .into_iter()
            .find(|r| r["id"] == id)
            .ok_or(Failure("unknown chat"))?;
        view["messages"] = json!(phone);
        return Ok(Json(view));
    }
    // A reopening composer reconciles a pending draft with this snapshot. Don't return
    // the gap between receipt and storage as evidence that the send was lost.
    let pending = agent_loop::is_main(&s.state, &id)
        && tokio::time::timeout(
            Duration::from_secs(5),
            s.briefing.conversation.sending.lock(),
        )
        .await
        .is_err();
    let p = s.detail(&id).await?;
    let mut view = thread(&p["thread"], &p);
    if pending {
        view["sendPending"] = json!(true);
    }
    schedules::decorate(&s.state, std::slice::from_mut(&mut view));
    merge_phone_messages(&mut view, phone)?;
    let receipts = s
        .memory
        .store
        .chat_reactions(&s.owner, &id)
        .map_err(|_| Failure("could not read reactions"))?;
    view["checkpointTurns"] = checkpoints::turns(&p);
    // A plain chat runs in the engine's scratch folder: it has no files to review or undo, and the
    // engine takes no usable snapshots there, so its checkpoints must never read as "changes".
    let scratch = s
        .rpc()
        .await?
        .unary("projects.ensureScratch", &json!({}))
        .await;
    if projects::in_scratch(&p, scratch.as_ref().ok()) {
        view["changes"] = json!([]);
        view["missingChanges"] = json!(false);
        view["checkpointTurns"] = json!([]);
    }
    let memory = s.memory.clone();
    let thread_id = id.clone();
    view["asks"] = tokio::task::spawn_blocking(move || memory.thread_asks(&thread_id))
        .await
        .ok()
        .and_then(std::result::Result::ok)
        .unwrap_or_else(|| json!([]));
    view["pendingSecrets"] = admin::pending_secrets(&p);
    view["pendingQuestions"] = json!(
        questions::pending(&p)
            .map(|item| json!({"requestId":item["requestId"], "questions":item["questions"]}))
            .collect::<Vec<_>>()
    );
    view["pendingApprovals"] = json!(approvals::for_thread(&s, &p).await);
    view["mcpSignIns"] = json!(approvals::mcp_notices(&p));
    runs::annotate(&mut view, &p);
    view["reactions"] = reaction_state(receipts);
    view["plan"] = threads::active_plan(&p);
    view["notes"] = captain::notes_view(&s, &id);
    captain::label_notes(&mut view);
    agent_loop::label_work(&s, &id, &mut view);
    agent_loop::show_main(&s, &id, &mut view);
    #[cfg(target_os = "macos")]
    if view["isMain"] == true {
        let book = captain::load(&s.state);
        let protected: std::collections::HashSet<_> = p["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["role"] == "user")
            .filter_map(|m| {
                let mid = m["id"].as_str()?;
                let raw = m["text"].as_str()?;
                (captain::has_calendar(raw)
                    && book
                        .calendar_questions
                        .contains(&agent_loop::agenda::receipt(&id, mid, raw)))
                .then_some(mid)
            })
            .collect();
        let runs: std::collections::HashSet<_> = p["runs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| {
                r["userMessageId"]
                    .as_str()
                    .is_some_and(|id| protected.contains(id))
            })
            .filter_map(|r| r["id"].as_str())
            .collect();
        for m in view["messages"].as_array_mut().into_iter().flatten() {
            if m["runId"].as_str().is_some_and(|id| runs.contains(id)) {
                m["calendarReply"] = json!(true)
            }
            if m["markdown"]
                .as_str()
                .is_some_and(|text| text.contains("arca-connect"))
                && let Some((key, _)) = agent_loop::agenda::offer(
                    &s.owner,
                    &id,
                    &book,
                    &p,
                    m["id"].as_str().unwrap_or_default(),
                )
            {
                m["connectKey"] = json!(key);
            }
        }
    }
    view["runInProgress"] = json!(
        p["runs"]
            .as_array()
            .into_iter()
            .flatten()
            .any(turns::in_progress)
    );
    Ok(Json(view))
}
/// Deletes the thread, then its worktree if that is clean and unshared. The reply names a
/// worktree that stays (`keptWorktree`). Archiving never reaches this. The reserved
/// Briefings conversation is read-only and never reaches the engine.
async fn delete(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    if briefing::is_reserved(&id) {
        return Ok(Json(Value::Null));
    }
    let p = s.detail(&id).await?;
    let rpc = s.rpc().await?;
    rpc.unary(
        "orchestration.dispatchCommand",
        &json!({"type":"thread.delete","commandId":random_id(),"threadId":id}),
    )
    .await?;
    agent_loop::forget(&s, &id);
    let kept = match p["thread"]["worktreePath"].as_str() {
        Some(path) => projects::drop_worktree(&s, &rpc, &p["thread"]["projectId"], path).await,
        None => None,
    };
    let _rows = list(State(s)).await?;
    Ok(Json(
        kept.map_or(Value::Null, |path| json!({"keptWorktree":path})),
    ))
}
async fn catalog(rpc: &T3Client) -> Result<Value> {
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    if !cfg["providers"].is_array() {
        return Err(Failure("invalid provider catalog"));
    }
    let providers = picker::mark_subscriptions(&cfg["providers"]);
    Ok(json!({"providers":providers,"defaultRuntimeMode":cfg["settings"]["defaultRuntimeMode"]}))
}
/// Marks the providers and models that meeting notes can reach through the configured gateway.
fn mark_meeting_gateway(catalog: &mut Value, origin: &str) {
    for provider in catalog["providers"].as_array_mut().into_iter().flatten() {
        let meeting_gateway = turns::meeting_gateway_provider(provider, origin);
        let models = provider["models"].as_array().map(|rows| {
            rows.iter()
                .cloned()
                .map(|mut row| {
                    let supported = row["slug"]
                        .as_str()
                        .is_some_and(|slug| turns::meeting_gateway_model(provider, slug, origin));
                    if let Some(fields) = row.as_object_mut() {
                        fields.insert("meetingGateway".into(), json!(supported));
                    }
                    row
                })
                .collect::<Vec<_>>()
        });
        if let Some(fields) = provider.as_object_mut() {
            fields.insert("meetingGateway".into(), json!(meeting_gateway));
            if let Some(models) = models {
                fields.insert("models".into(), json!(models));
            }
        }
    }
}
#[derive(Deserialize)]
struct CatalogQuery {
    #[serde(default)]
    background: bool,
}

async fn providers(
    State(s): State<App>,
    axum::extract::Query(query): axum::extract::Query<CatalogQuery>,
) -> Result<Json<Value>> {
    // Meeting notes exist on macOS only. A setting that cannot be read marks no meeting route
    // and never blocks the chat catalog; the meeting settings report it.
    #[cfg(target_os = "macos")]
    let origin = meetings::gateway_origin(&s.state).ok();
    #[cfg(not(target_os = "macos"))]
    let origin: Option<String> = None;
    let marked = |mut value: Value| {
        if let Some(origin) = &origin {
            mark_meeting_gateway(&mut value, origin);
        }
        Json(value)
    };
    if query.background {
        let guard = s.engine.lock().await;
        if let Some(engine) = guard.as_ref()
            && s.engine_child.alive().await
        {
            let value = catalog(&engine.rpc).await?;
            s.idle.save_catalog(&value);
            return Ok(marked(value));
        }
        if guard.is_none()
            && let Some(catalog) = s.idle.catalog()
        {
            return Ok(marked(catalog));
        }
    }
    let value = catalog(&s.rpc().await?).await?;
    s.idle.save_catalog(&value);
    Ok(marked(value))
}
#[derive(Deserialize, Default)]
pub(super) struct Selection {
    #[serde(default, rename = "subscriptionOnly")]
    subscription_only: bool,
    #[serde(default, rename = "allowMetered")]
    allow_metered: bool,
    #[serde(default, rename = "talkTurn")]
    talk_turn: bool,
    #[serde(skip)]
    toolless: bool,
    /// Recording notes never classify a custom endpoint as a subscription.
    #[serde(skip)]
    meeting_notes: bool,
    provider: Option<String>,
    model: Option<String>,
    title: Option<String>,
    #[serde(rename = "reasoningLevel")]
    reasoning: Option<String>,
    speed: Option<String>,
    #[serde(rename = "accessMode")]
    access: Option<String>,
    #[serde(rename = "projectId")]
    project: Option<String>,
    /// "worktree" runs a new chat in a new worktree of its project; anything else, the folder.
    workspace: Option<String>,
    /// A new worktree starts from this local branch; unset means the project's current branch.
    #[serde(default, rename = "baseRef")]
    base_ref: Option<String>,
    /// Reuse this existing worktree of the project instead of making a new one.
    #[serde(default, rename = "worktreePath")]
    worktree_path: Option<String>,
    /// "plan" asks the agent for a plan before it changes anything; "default" runs normally.
    #[serde(rename = "interactionMode")]
    interaction: Option<String>,
    /// The proposed plan this turn carries out ("Run this plan").
    #[serde(rename = "sourcePlanId")]
    source_plan: Option<String>,
    /// Starts a new provider session without the thread's earlier context (`/clear`).
    #[serde(default, rename = "freshContext")]
    fresh_context: bool,
    /// A new chat that is to be the main one. When there is a main chat already, that one opens.
    #[serde(default)]
    main: bool,
}
impl Selection {
    fn permits_metered(&self) -> bool {
        !self.subscription_only
            && self.allow_metered
            && self.provider.is_some()
            && self.model.is_some()
    }
}

async fn choose(rpc: &T3Client, sel: &Selection) -> Result<(Value, String)> {
    let mut ps = catalog(rpc).await?;
    let permits_metered = sel.permits_metered();
    // The pin starts background provider probes. Wait only on explicit chat actions, and longer for a
    // sign-in it is still looking at: its own look ends after 20 seconds.
    for tries in 1.. {
        for p in ps["providers"].as_array().unwrap().iter().filter(|p| {
            picker::can_run(p)
                && (permits_metered
                    || if sel.meeting_notes {
                        picker::meeting_subscription(p)
                    } else {
                        picker::subscription(p)
                    })
                && (!sel.toolless || picker::supports_toolless(p))
                && sel
                    .provider
                    .as_ref()
                    .is_none_or(|id| p["instanceId"] == **id)
        }) {
            let models = p["models"]
                .as_array()
                .ok_or(Failure("provider has no models"))?;
            let pick = models
                .iter()
                .filter(|m| {
                    sel.model.as_ref().is_none_or(|id| m["slug"] == **id)
                        && (permits_metered || !picker::metered_model(m))
                })
                .collect::<Vec<_>>();
            let pick = pick
                .iter()
                .copied()
                .find(|m| m["isDefault"] == true)
                .or_else(|| pick.first().copied());
            if let Some(m) = pick {
                let mode = picker::runtime_mode(
                    p,
                    sel.access.as_deref(),
                    ps["defaultRuntimeMode"].as_str(),
                )?;
                return Ok((picker::selection(p, m, sel)?, mode));
            }
        }
        let open = ps["providers"].as_array().unwrap().iter().any(|p| {
            picker::undecided(p)
                && sel
                    .provider
                    .as_ref()
                    .is_none_or(|id| p["instanceId"] == **id)
        });
        if tries >= if open { 80 } else { 12 } {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        ps = catalog(rpc).await?;
    }
    Err(Failure(if !permits_metered {
        "Select a signed-in subscription or explicitly choose a usage-billed model"
    } else {
        "no matching ready provider and model"
    }))
}
async fn create(State(s): State<App>, Json(sel): Json<Selection>) -> Result<Json<Value>> {
    let view = if sel.main {
        agent_loop::open_main(&s, sel).await?
    } else {
        start_thread(&s, sel).await?
    };
    Ok(Json(view))
}
/// Makes an empty chat on the chosen model and returns its view.
async fn start_thread(s: &App, sel: Selection) -> Result<Value> {
    start_thread_classified(s, sel)
        .await
        .map_err(turns::NoteAttempt::failure)
}

async fn start_thread_classified(
    s: &App,
    sel: Selection,
) -> std::result::Result<Value, turns::NoteAttempt> {
    use turns::NoteAttempt;
    let _turn = s.admit_turn()?;
    if sel.meeting_notes {
        NoteAttempt::check_running(s)?;
    }
    let interaction = threads::interaction_mode(&sel)?.unwrap_or("default");
    let rpc = s.rpc().await.map_err(NoteAttempt::engine)?;
    let (model, mode) = choose(&rpc, &sel).await.map_err(NoteAttempt::engine)?;
    // A folder another thread already works in gets this chat its own worktree (Settings can turn it off).
    let auto_worktree = sel.workspace.as_deref() != Some("worktree")
        && sel.worktree_path.is_none()
        && match sel.project.as_deref() {
            Some(project) => {
                captain::worktree_when_busy(s) && overlap::folder_busy(s, project).await
            }
            None => false,
        };
    let (project, strategy) = projects::workspace(
        s,
        &rpc,
        sel.project.as_deref(),
        sel.workspace.as_deref() == Some("worktree") || auto_worktree,
        sel.base_ref.as_deref(),
        sel.worktree_path.as_deref(),
    )
    .await
    .map_err(|error| {
        if sel.project.is_none() {
            NoteAttempt::engine(error)
        } else {
            error.into()
        }
    })?;
    let id = random_id();
    let title: String = sel
        .title
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("Arca chat")
        .chars()
        .take(80)
        .collect();
    let mut launches = projects::ProtectedLaunches::new(s, &rpc);
    if sel.meeting_notes {
        NoteAttempt::check_running(s)?;
    }
    let prepared = launches
        .prepare_classified(projects::LaunchThread {
            thread_id: &id,
            project,
            title: &title,
            model: &model,
            runtime_mode: &mode,
            interaction_mode: interaction,
            workspace: strategy,
        })
        .await;
    let projection = launches.finish(prepared).await?;
    // The chat exists now, whether or not the sidebar's copy of the list could be renewed.
    if let Err(error) = list(State(s.clone())).await {
        if sel.meeting_notes {
            eprintln!("Arca chat: could not refresh the chat list");
        } else {
            eprintln!("Arca chat: could not refresh the chat list: {}", error.0);
        }
    }
    let mut view = thread(&projection["thread"], &projection);
    if auto_worktree {
        view["autoWorktree"] = json!(true);
    }
    Ok(view)
}

fn gesture_hash(body: &Value) -> String {
    use sha2_11::Digest;
    sha2_11::Sha256::digest(body.to_string().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn reaction_state(receipts: Vec<arca_brain::GestureReceipt>) -> Value {
    let mut active = serde_json::Map::new();
    for receipt in receipts {
        let Ok(target) = serde_json::from_str::<Value>(&receipt.target_ref) else {
            continue;
        };
        let Some(message) = target["messageId"].as_str() else {
            continue;
        };
        let Some(action) = receipt.action.strip_prefix("reaction:") else {
            continue;
        };
        let (op, emoji) = if let Some(pair) = action.split_once(':') {
            pair
        } else {
            // Legacy rows kept the request hash, including the original operation.
            let mut request = json!({"kind":"reaction","commandId":receipt.command_id,"collectionId":receipt.collection_id,
                "emoji":action,"operation":"add","target":target});
            if gesture_hash(&request) == receipt.request_hash {
                ("add", action)
            } else {
                request["operation"] = json!("remove");
                if gesture_hash(&request) != receipt.request_hash {
                    continue;
                }
                ("remove", action)
            }
        };
        match op {
            "add" => {
                active.insert(message.into(), json!(emoji));
            }
            "remove" if active.get(message).and_then(Value::as_str) == Some(emoji) => {
                active.remove(message);
            }
            _ => {}
        }
    }
    Value::Object(active)
}

/// Highlight and reaction gestures land as receipts in the local brain. The same command id
/// with the same body replays its receipt; with another body it is rejected.
async fn gesture(State(s): State<App>, Json(body): Json<Value>) -> Result<Response> {
    // Highlights commit to memory (remember, taste) or start a run (execute).
    if body["kind"] == "highlight" {
        let Ok(g) = serde_json::from_value(body) else {
            return Err(Failure("invalid gesture"));
        };
        return Ok(brain::gestures(State(s), Json(g)).await);
    }
    let text = |k: &str| body[k].as_str().filter(|v| !v.trim().is_empty());
    let (Some(kind), Some(command), Some(collection)) =
        (text("kind"), text("commandId"), text("collectionId"))
    else {
        return Err(Failure("invalid gesture"));
    };
    let action = match kind {
        "highlight" => text("action").map(str::to_owned),
        "reaction" => match (text("operation"), text("emoji")) {
            (Some(op @ ("add" | "remove")), Some(emoji)) => Some(format!("{op}:{emoji}")),
            _ => None,
        },
        _ => None,
    }
    .ok_or(Failure("invalid gesture"))?;
    if !body["target"].is_object() {
        return Err(Failure("invalid gesture"));
    }
    let hash = gesture_hash(&body);
    let store = &s.memory.store;
    let input = arca_brain::GestureInput {
        user_id: s.owner.clone(),
        collection_id: collection.into(),
        origin: "desktop".into(),
        command_id: command.into(),
        request_hash: hash,
        target_ref: body["target"].to_string(),
        action: format!("{kind}:{action}"),
        mapping_version: 1,
        state: "received".into(),
        memory_ref: None,
        run_id: None,
    };
    Ok(Json(match store.add_gesture_receipt(input) {
        Ok(w) => json!({"gestureId":w.value.gesture_id,"acceptedSeq":0,
            "status":if w.existed {"deduplicated"} else {"accepted"}}),
        Err(arca_brain::BrainError::Conflict(_)) => {
            json!({"gestureId":"","acceptedSeq":0,"status":"rejected"})
        }
        Err(_) => return Err(Failure("could not save the gesture")),
    })
    .into_response())
}

/// The people the local brain knows (meeting notes add them), with how many promises are
/// still open with each one, most open first.
async fn people(State(s): State<App>) -> Result<Json<Value>> {
    let store = &s.memory.store;
    let read = |_| Failure("could not read the local brain");
    let mut counts = std::collections::HashMap::<String, usize>::new();
    for promise in store.list_promises(None).map_err(read)? {
        if promise.status == arca_brain::PromiseStatus::Open {
            if promise.beneficiary_id != promise.promisor_id {
                *counts.entry(promise.beneficiary_id).or_default() += 1;
            }
            *counts.entry(promise.promisor_id).or_default() += 1;
        }
    }
    let mut rows: Vec<_> = store
        .list_people()
        .map_err(read)?
        .into_iter()
        .filter(|p| p.id != s.memory.owner)
        .map(|person| (counts.remove(&person.id).unwrap_or_default(), person))
        .collect();
    rows.sort_by_key(|(open, _)| std::cmp::Reverse(*open));
    Ok(Json(json!(
        rows.into_iter()
            .map(|(open, p)| json!({"id":p.id,"name":p.display_name,"openPromises":open}))
            .collect::<Vec<_>>()
    )))
}

/// How many promises the local brain holds in each state: the Insights progress line. Asks the
/// user gave Arca are counted apart: kept, and missed (still open past their due date).
async fn promise_counts(State(s): State<App>) -> Result<Json<Value>> {
    let read = |_| Failure("could not read the local brain");
    let mut promises = s.memory.store.list_promises(None).map_err(read)?;
    promises.retain(|p| p.promisor_id != s.memory.arca);
    let count = |status| promises.iter().filter(|p| p.status == status).count();
    use arca_brain::PromiseStatus::*;
    let (kept, missed) = s.memory.ask_score(brain::now_ms()).map_err(read)?;
    Ok(Json(
        json!({"open":count(Open),"done":count(Done),"broken":count(Broken),"snoozed":count(Snoozed),
               "asks":{"kept":kept,"missed":missed}}),
    ))
}

/// Arca's open asks across every chat, for Quests.
async fn open_asks(State(s): State<App>) -> Result<Json<Value>> {
    let memory = s.memory.clone();
    tokio::task::spawn_blocking(move || memory.open_asks())
        .await
        .map_err(|_| Failure("could not read the local brain"))?
        .map(Json)
        .map_err(|_| Failure("could not read the local brain"))
}

/// The built-in skill catalog (ported from the Swift app), bilingual.
async fn skills() -> Json<Value> {
    Json(json!(&*arca_skills::SKILLS))
}

#[cfg(test)]
mod work_tests {
    use super::*;

    #[test]
    fn chat_selection_allows_a_signed_in_custom_endpoint_by_default() {
        // Claude through the user's own gateway reports subscription=false. Requiring a
        // subscription by default refused every chat turn on such Macs (seen 2026-12-04).
        let selection: Selection = serde_json::from_value(json!({})).unwrap();
        assert!(!selection.subscription_only);
    }

    #[test]
    fn reopening_folds_stored_reaction_operations_in_order() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("brain.sqlite");
        let store = arca_brain::BrainStore::open(&path).unwrap();
        for (i, (message, op, legacy)) in [
            ("one", "add", true),
            ("two", "add", false),
            ("two", "remove", true),
            ("three", "add", false),
            ("three", "remove", false),
        ]
        .into_iter()
        .enumerate()
        {
            let target = json!({"threadId":"thread","messageId":message,"sourceRevision":"1"});
            let command = i.to_string();
            let request = json!({"kind":"reaction","emoji":"👍","operation":op,"commandId":command,"target":target,"collectionId":"chat"});
            store
                .add_gesture_receipt(arca_brain::GestureInput {
                    user_id: "user".into(),
                    collection_id: "chat".into(),
                    origin: "desktop".into(),
                    command_id: command,
                    request_hash: gesture_hash(&request),
                    target_ref: target.to_string(),
                    action: if legacy {
                        "reaction:👍".into()
                    } else {
                        format!("reaction:{op}:👍")
                    },
                    mapping_version: 1,
                    state: "received".into(),
                    memory_ref: None,
                    run_id: None,
                })
                .unwrap();
        }
        drop(store);
        let store = arca_brain::BrainStore::open(&path).unwrap();
        assert_eq!(
            reaction_state(store.chat_reactions("user", "thread").unwrap()),
            json!({"one":"👍"})
        );
        assert!(
            store
                .chat_reactions("another", "thread")
                .unwrap()
                .is_empty()
        );
        assert!(store.chat_reactions("user", "another").unwrap().is_empty());
    }

    #[test]
    fn imported_threads_are_valid_but_nothing_else_with_a_colon_is() {
        assert!(valid_thread_id(&"a".repeat(64)));
        assert!(valid_thread_id(
            "import:claudeAgent:11111111-2222-4333-8444-555555555555"
        ));
        assert!(valid_thread_id("import:codex:abc_123"));
        for bad in [
            "",
            "import:",
            "import:grok:abc",
            "import:codex:",
            "import:codex:a/b",
            "import:codex:../x",
            "other:claudeAgent:abc",
            &"g".repeat(64),
        ] {
            assert!(!valid_thread_id(bad), "{bad}");
        }
        let shell = json!({"projects":[],"threads":[{"id":"import:claudeAgent:abc-1","title":"Add a README"},{"id":"nope","title":"x"}]});
        let rows = shell_rows(&shell, &[]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "import:claudeAgent:abc-1");
        assert!(rows[0]["lastLine"].is_null());
        let shell = json!({"projects":[],"threads":[{"id":"a".repeat(64),"title":"Main",
            "latestVisibleMessage":{"text":"  all   done\nwith the  thing ","role":"assistant"}}]});
        assert_eq!(
            shell_rows(&shell, &[]).unwrap()[0]["lastLine"],
            "all done with the thing"
        );
    }

    #[test]
    fn a_chat_without_a_project_does_not_get_the_engines_english_name_for_it() {
        let shell = json!({"projects":[
                {"id":"s","title":"No project","workspaceRoot":"/state/engine/scratch"},
                {"id":"p","title":"Site","workspaceRoot":"/work/site"}],
            "threads":[{"id":"a".repeat(64),"title":"Plans","projectId":"s"},
                {"id":"b".repeat(64),"title":"Header","projectId":"p"}]});
        let rows = shell_rows(&shell, &[]).unwrap();
        assert!(rows[0]["projectTitle"].is_null());
        assert_eq!(rows[1]["projectTitle"], "Site");
    }

    #[test]
    fn work_rows_keep_tools_and_drop_conversation() {
        let cmd = json!({"id":"i1","runId":"r1","type":"command_execution","title":"Ran","status":"completed",
            "input":"ls -la","output":"x".repeat(900),"exitCode":0});
        let row = work_item(&cmd).unwrap();
        assert_eq!(row["detail"], "ls -la");
        assert!(row["output"].is_null());
        assert_eq!(row["hasOutput"], true);
        assert_eq!(row["runId"], "r1");
        assert!(work_item(&json!({"type":"assistant_message","text":"hi"})).is_none());
        assert!(work_item(&json!({"type":"reasoning","text":"hm"})).is_none());
        let agent =
            work_item(&json!({"type":"subagent","prompt":"p".repeat(500),"childThreadId":"c"}))
                .unwrap();
        assert_eq!(agent["detail"].as_str().unwrap().len(), 400);
        assert_eq!(agent["childThreadId"], "c");
    }

    #[test]
    fn a_todo_row_carries_its_steps_in_order() {
        let row = work_item(&json!({"id":"t","type":"todo_list","status":"running","steps":[
            {"id":"1","text":"Read the code","status":"completed"},{"id":"2","text":"Write the fix","status":"running"}]})).unwrap();
        assert_eq!(row["detail"], 2);
        assert_eq!(
            row["steps"],
            json!([{"text":"Read the code","status":"completed"},{"text":"Write the fix","status":"running"}])
        );
        assert!(
            work_item(&json!({"id":"c","type":"command_execution","input":"ls"})).unwrap()["steps"]
                .is_null()
        );
    }

    #[test]
    fn command_rows_keep_the_whole_command_and_flag_withheld_output() {
        let long = format!("cat <<'EOF' > notes.md\n{}\nEOF", "line ".repeat(200));
        let wire = json!({"id":"i1","type":"command_execution","input":long,"outputOmitted":true});
        let row = work_item(&wire).unwrap();
        assert_eq!(row["detail"], long);
        assert_eq!(row["hasOutput"], true);
        assert!(row["output"].is_null());
        let silent =
            work_item(&json!({"id":"i2","type":"command_execution","input":"true"})).unwrap();
        assert_eq!(silent["hasOutput"], false);
        let search = work_item(&json!({"type":"file_search","pattern":"p".repeat(500)})).unwrap();
        assert_eq!(search["detail"].as_str().unwrap().len(), 400);
        assert_eq!(search["hasOutput"], false);
    }

    async fn engine() -> (
        turns::fake_engine::FakeT3Server,
        T3Client,
        turns::fake_engine::FakeConnection,
    ) {
        let server = turns::fake_engine::start_fake_server().await;
        let rpc = T3Client::connect(
            server.url.parse().unwrap(),
            arca_t3::T3Auth::Bearer("fixture".into()),
        )
        .await
        .unwrap();
        let conn = server.next_connection().await;
        (server, rpc, conn)
    }

    #[tokio::test]
    async fn command_output_reads_one_item_and_reports_engine_truncation() {
        let (_server, rpc, conn) = engine().await;
        let task =
            tokio::spawn(async move { command_output(&rpc, "chat", "item-1").await.unwrap() });
        let request = conn.next_request().await;
        assert_eq!(request["tag"], "orchestration.getTurnItem");
        assert_eq!(
            request["payload"],
            json!({"threadId":"chat","itemId":"item-1"})
        );
        let cut = format!("{}{ENGINE_TRUNCATION}", "a".repeat(1000));
        conn.send_exit(
            request["id"].as_str().unwrap(),
            json!({"item":{"id":"item-1","type":"command_execution","input":"yes","output":cut,"exitCode":1,"status":"failed"}}),
        )
        .await;
        assert_eq!(
            task.await.unwrap(),
            json!({"output":"a".repeat(1000),"outputTruncated":true,"exitCode":1,"status":"failed"})
        );
    }

    #[tokio::test]
    async fn command_output_refuses_other_items_and_reports_no_output() {
        let (_server, rpc, conn) = engine().await;
        let task = tokio::spawn(async move {
            (
                command_output(&rpc, "chat", "edit").await.is_err(),
                command_output(&rpc, "chat", "quiet").await.unwrap(),
            )
        });
        let request = conn.next_request().await;
        conn.send_exit(
            request["id"].as_str().unwrap(),
            json!({"item":{"id":"edit","type":"file_change","diffStr":"secret"}}),
        )
        .await;
        let request = conn.next_request().await;
        conn.send_exit(
            request["id"].as_str().unwrap(),
            json!({"item":{"id":"quiet","type":"command_execution","input":"true","exitCode":0,"status":"completed"}}),
        )
        .await;
        let (refused, quiet) = task.await.unwrap();
        assert!(refused);
        assert_eq!(
            quiet,
            json!({"output":null,"outputTruncated":false,"exitCode":0,"status":"completed"})
        );
    }
}
