//! Private desktop profile. The authenticated daemon owns a lazy, pinned T3 process.
mod engine;
#[cfg(target_os = "macos")]
mod meetings;
mod picker;
mod setup;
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
use engine::{Engine, random_id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{ffi::OsString, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::Mutex;

type Result<T> = std::result::Result<T, Failure>;
#[derive(Debug)]
struct Failure(&'static str);
impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self("engine I/O failed")
    }
}
impl From<T3Error> for Failure {
    fn from(e: T3Error) -> Self {
        Self(match e {
            T3Error::Rejected { .. } => "engine rejected the command",
            T3Error::Protocol { .. } => "incompatible engine response",
            _ => "engine connection failed",
        })
    }
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        eprintln!("Arca chat: {}", self.0);
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"code":"unavailable","message":self.0})),
        )
            .into_response()
    }
}
struct Service {
    state: PathBuf,
    binary: PathBuf,
    engine: Mutex<Option<Engine>>,
}
type App = Arc<Service>;
impl Service {
    async fn engine(&self) -> Result<tokio::sync::MappedMutexGuard<'_, Engine>> {
        let mut g = self.engine.lock().await;
        if !g.as_mut().is_some_and(Engine::alive) {
            *g = Some(Engine::start(&self.binary, &self.state).await?);
        }
        Ok(tokio::sync::MutexGuard::map(g, |e| e.as_mut().unwrap()))
    }
    async fn rpc(&self) -> Result<T3Client> {
        Ok(self.engine().await?.rpc.clone())
    }
    async fn thread_snapshot(&self, id: &str) -> Result<Value> {
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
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
    let [dir, binary, owner] = args.as_slice() else {
        return Err(Error::Config(
            "desktop chat requires profile, bundled executable and owner".into(),
        ));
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
    let app = Arc::new(Service {
        state: state.clone(),
        binary: PathBuf::from(binary),
        engine: Mutex::new(None),
    });
    let routes = Router::new()
        .route("/v3/chat/threads", get(list).post(create))
        .route("/v3/chat/providers", get(providers))
        .route("/v3/chat/providers/{id}/{action}", post(setup::action))
        .route("/v3/chat/threads/{id}", get(detail))
        .route("/v3/chat/threads/{id}/messages", post(turns::send))
        .route("/v3/chat/threads/{id}/stop", post(turns::stop))
        .route("/v3/chat/threads/{id}/delete", post(delete))
        .with_state(app.clone())
        .merge(crate::connectors::router(&state.join("harness.sqlite")));
    #[cfg(target_os = "macos")]
    let routes = routes.merge(meetings::router(app)?);
    let routes = routes
        .clone()
        .merge(arca_relay_link::routes(routes, uid.0.clone()));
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
    tokio::select! {r=axum::serve(listener,router).into_future()=>r?,_=crate::shutdown_signal()=>{}}
    Ok(())
}
async fn list(State(s): State<App>) -> Result<Json<Value>> {
    let mut guard = s.engine.lock().await;
    let cache = s.state.join("thread-list.json");
    if guard.is_none() && !cache.exists() && s.state.join("engine/userdata/statev2.sqlite").exists()
    {
        // Upgrade a desktop profile with pre-cache history once.
        *guard = Some(Engine::start(&s.binary, &s.state).await?);
    }
    let Some(engine) = guard.as_mut() else {
        return match std::fs::read(cache) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Json)
                .map_err(|_| Failure("invalid thread list cache")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Json(json!([]))),
            Err(e) => Err(e.into()),
        };
    };
    let v = engine.read("/api/orchestration/shell").await?;
    let rows = v["threads"]
        .as_array()
        .ok_or(Failure("invalid thread list"))?
        .iter()
        .filter(|t| t["id"].as_str().is_some_and(|id| id.len() == 64))
        .map(|t| thread(t, &Value::Null))
        .collect::<Vec<_>>();
    let bytes = serde_json::to_vec(&rows).map_err(|_| Failure("invalid thread list"))?;
    let tmp = cache.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, cache)?;
    Ok(Json(json!(rows)))
}
fn thread(t: &Value, p: &Value) -> Value {
    let messages = p["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| matches!(m["role"].as_str(), Some("user" | "assistant")))
        .map(message)
        .collect::<Vec<_>>();
    json!({"id":t["id"],"title":t["title"],"createdAt":t["createdAt"],"updatedAt":t["updatedAt"],"lastActivity":t["updatedAt"],"projectId":t["projectId"],"provider":t["modelSelection"].get("instanceId").unwrap_or(&t["providerInstanceId"]),"model":t["modelSelection"]["model"],"options":t["modelSelection"].get("options").cloned().unwrap_or_else(||json!([])),"accessMode":t["runtimeMode"],"status":t.get("status").or_else(||p["runs"].as_array()?.last()?.get("status")).and_then(Value::as_str).unwrap_or("idle"),"messages":messages})
}
fn message(m: &Value) -> Value {
    json!({"id":m["id"],"role":m["role"],"markdown":m["text"],"createdAt":m["createdAt"]})
}
async fn detail(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let snapshot = s.thread_snapshot(&id).await?;
    let p = &snapshot["projection"];
    Ok(Json(thread(&p["thread"], p)))
}
async fn delete(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    s.thread_snapshot(&id).await?;
    s.rpc()
        .await?
        .unary(
            "orchestration.dispatchCommand",
            &json!({"type":"thread.delete","commandId":random_id(),"threadId":id}),
        )
        .await?;
    let _rows = list(State(s)).await?;
    Ok(Json(Value::Null))
}
async fn catalog(rpc: &T3Client) -> Result<Value> {
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    if !cfg["providers"].is_array() {
        return Err(Failure("invalid provider catalog"));
    }
    Ok(
        json!({"providers":cfg["providers"],"defaultRuntimeMode":cfg["settings"]["defaultRuntimeMode"]}),
    )
}
async fn providers(State(s): State<App>) -> Result<Json<Value>> {
    Ok(Json(catalog(&s.rpc().await?).await?))
}
#[derive(Deserialize, Default)]
pub(super) struct Selection {
    #[serde(default, rename = "subscriptionOnly")]
    subscription_only: bool,
    provider: Option<String>,
    model: Option<String>,
    title: Option<String>,
    #[serde(rename = "reasoningLevel")]
    reasoning: Option<String>,
    speed: Option<String>,
    #[serde(rename = "accessMode")]
    access: Option<String>,
}
async fn choose(rpc: &T3Client, sel: &Selection) -> Result<(Value, String)> {
    let mut ps = catalog(rpc).await?;
    // The pin starts background provider probes. Wait only on explicit chat actions.
    for _ in 0..12 {
        for p in ps["providers"].as_array().unwrap().iter().filter(|p| {
            picker::can_run(p)
                && (!sel.subscription_only || picker::subscription(p))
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
                .filter(|m| sel.model.as_ref().is_none_or(|id| m["slug"] == **id))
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
        tokio::time::sleep(Duration::from_millis(250)).await;
        ps = catalog(rpc).await?;
    }
    Err(Failure(if sel.subscription_only {
        "Select a signed-in subscription provider for this turn"
    } else {
        "no matching ready provider and model"
    }))
}
async fn create(State(s): State<App>, Json(sel): Json<Selection>) -> Result<Json<Value>> {
    let rpc = s.rpc().await?;
    let (model, mode) = choose(&rpc, &sel).await?;
    let project = rpc.unary("projects.ensureScratch", &json!({})).await?;
    let id = random_id();
    let v=rpc.unary("orchestration.launchThread",&json!({"commandId":random_id(),"threadId":id,"projectId":project["projectId"],"title":sel.title.as_deref().filter(|v|!v.trim().is_empty()).unwrap_or("Arca chat").chars().take(80).collect::<String>(),"modelSelection":model,"runtimeMode":mode,"interactionMode":"default","workspaceStrategy":{"type":"root"},"creationSource":"web"})).await?;
    let _rows = list(State(s)).await?;
    Ok(Json(thread(&v["projection"]["thread"], &v["projection"])))
}
