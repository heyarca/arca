//! Harness v3 HTTP API (docs/architecture/v3/ARCHITECTURE.md section 1): an axum router over
//! any [`arca_harness_api::HarnessService`], with bearer-token authentication and
//! Server-Sent Events for run event streams.

mod error;
mod events;
mod extract;
#[cfg(unix)]
mod local;
mod net;

use crate::error::HttpError;
use crate::extract::{AuthUser, Json};
use arca_harness_api::{
    ApprovalRespondRequest, ApprovalSummary, Authenticator, CreateRunRequest, ErrorBody,
    HarnessService, PostMessageRequest, RunId, RunList, RunSummary, ServiceIdentity,
    StopRunRequest,
};
use axum::Router;
use axum::extract::{DefaultBodyLimit, RawQuery, Request, State};
use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use axum::middleware::Next;
use axum::response::sse::Sse;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use std::sync::Arc;

#[cfg(unix)]
pub use local::serve_unix;
pub use net::{BindError, ensure_loopback, serve};

/// How a request's user is established.
#[derive(Clone)]
enum RequestIdentity {
    /// The `Authorization: Bearer` header through an [`Authenticator`] (remote listeners).
    Bearer(Arc<dyn Authenticator>),
    /// The per-user Unix socket: the peer credential validated the caller, so every request
    /// carries the provisioned identity and no Authorization header is read.
    Local(ServiceIdentity),
}

/// Shared state of the router.
#[derive(Clone)]
struct Ctx {
    service: Arc<dyn HarnessService>,
    identity: RequestIdentity,
}

/// The Harness v3 router for remote listeners. Request and response bodies are the JSON forms
/// of the arca-harness-api types; every error is an `ErrorBody` JSON document.
pub fn router(service: Arc<dyn HarnessService>, auth: Arc<dyn Authenticator>) -> Router {
    local_routes(
        Arc::new(Ctx {
            service,
            identity: RequestIdentity::Bearer(auth),
        }),
        false,
    )
}

/// The Harness v3 router for the per-user Unix socket. No Authorization header is read;
/// every request is attributed to `identity.user_id`, and `GET /v3/identity` reports the
/// provisioned [`ServiceIdentity`].
pub fn local_router(service: Arc<dyn HarnessService>, identity: ServiceIdentity) -> Router {
    local_routes(
        Arc::new(Ctx {
            service,
            identity: RequestIdentity::Local(identity),
        }),
        true,
    )
}

fn local_routes(ctx: Arc<Ctx>, with_identity_route: bool) -> Router {
    let mut router = Router::new()
        .route("/v3/runs", post(create_run).get(list_runs))
        .route("/v3/runs/{run_id}", get(get_run))
        .route("/v3/runs/{run_id}/events", get(run_events))
        .route("/v3/runs/{run_id}/messages", post(post_message))
        .route("/v3/runs/{run_id}/stop", post(stop_run))
        .route(
            "/v3/approvals/{approval_id}/respond",
            post(respond_approval),
        );
    if with_identity_route {
        router = router.route("/v3/identity", get(get_identity));
    }
    router
        .layer(DefaultBodyLimit::max(extract::MAX_BODY_BYTES))
        .layer(axum::middleware::from_fn(map_framework_rejections))
        .with_state(ctx)
}

async fn get_identity(State(ctx): State<Arc<Ctx>>) -> Result<Json<ServiceIdentity>, HttpError> {
    match &ctx.identity {
        RequestIdentity::Local(identity) => Ok(Json(identity.clone())),
        RequestIdentity::Bearer(_) => Err(HttpError::not_found()),
    }
}

/// Rejections that never reach a handler (unknown routes, unsupported methods, extractor
/// failures) return bare statuses; they become the same JSON `ErrorBody` as every other
/// error. Handler-produced errors are already JSON and pass through untouched.
async fn map_framework_rejections(req: Request, next: Next) -> Response {
    let response = next.run(req).await;
    let status = response.status();
    if !(status.is_client_error() || status.is_server_error()) {
        return response;
    }
    let is_json = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(extract::is_json_media_type);
    if is_json {
        return response;
    }
    let (code, message) = match status.as_u16() {
        404 => ("notFound", "no route for this path"),
        405 => (
            "methodNotAllowed",
            "this method is not allowed on the route",
        ),
        500..=599 => ("internal", "the harness failed to handle the request"),
        _ => ("badRequest", "the request was rejected"),
    };
    (
        status,
        Json(ErrorBody {
            code: code.to_owned(),
            message: message.to_owned(),
        }),
    )
        .into_response()
}

async fn create_run(
    State(ctx): State<Arc<Ctx>>,
    AuthUser(user): AuthUser,
    Json(request): Json<CreateRunRequest>,
) -> Result<Response, HttpError> {
    let (summary, created) = ctx.service.create_run(&user, request).await?;
    if created {
        Ok((axum::http::StatusCode::CREATED, Json(summary)).into_response())
    } else {
        Ok(Json(summary).into_response())
    }
}

async fn list_runs(
    State(ctx): State<Arc<Ctx>>,
    AuthUser(user): AuthUser,
) -> Result<Json<RunList>, HttpError> {
    let list = ctx.service.list_runs(&user).await?;
    Ok(Json(list))
}

async fn get_run(
    State(ctx): State<Arc<Ctx>>,
    AuthUser(user): AuthUser,
    axum::extract::Path(run_id): axum::extract::Path<RunId>,
) -> Result<Json<RunSummary>, HttpError> {
    let summary = ctx.service.get_run(&user, &run_id).await?;
    Ok(Json(summary))
}

async fn run_events(
    State(ctx): State<Arc<Ctx>>,
    AuthUser(user): AuthUser,
    axum::extract::Path(run_id): axum::extract::Path<RunId>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<
    Sse<
        impl futures_util::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
    >,
    HttpError,
> {
    let cursor = parse_cursor(&headers, query.as_deref())?;
    let rx = ctx.service.subscribe();
    let initial = ctx.service.events_after(&user, &run_id, cursor).await?;
    Ok(events::build_run_stream(
        Arc::clone(&ctx.service),
        user,
        run_id,
        rx,
        initial,
        cursor,
    ))
}

async fn post_message(
    State(ctx): State<Arc<Ctx>>,
    AuthUser(user): AuthUser,
    axum::extract::Path(run_id): axum::extract::Path<RunId>,
    Json(request): Json<PostMessageRequest>,
) -> Result<Json<RunSummary>, HttpError> {
    let summary = ctx.service.post_message(&user, &run_id, request).await?;
    Ok(Json(summary))
}

async fn stop_run(
    State(ctx): State<Arc<Ctx>>,
    AuthUser(user): AuthUser,
    axum::extract::Path(run_id): axum::extract::Path<RunId>,
    Json(request): Json<StopRunRequest>,
) -> Result<Json<RunSummary>, HttpError> {
    let summary = ctx.service.stop_run(&user, &run_id, request).await?;
    Ok(Json(summary))
}

async fn respond_approval(
    State(ctx): State<Arc<Ctx>>,
    AuthUser(user): AuthUser,
    axum::extract::Path(approval_id): axum::extract::Path<arca_harness_api::ApprovalId>,
    Json(request): Json<ApprovalRespondRequest>,
) -> Result<Json<ApprovalSummary>, HttpError> {
    let summary = ctx
        .service
        .respond_approval(&user, &approval_id, request)
        .await?;
    Ok(Json(summary))
}

/// The stream cursor: the `Last-Event-ID` header if present, else the `after` query
/// parameter, else none.
fn parse_cursor(headers: &HeaderMap, query: Option<&str>) -> Result<Option<u64>, HttpError> {
    if let Some(value) = headers.get("last-event-id") {
        let raw = value
            .to_str()
            .map_err(|_| HttpError::bad_request("Last-Event-ID header is not valid UTF-8"))?;
        let sequence = raw
            .parse::<u64>()
            .map_err(|_| HttpError::bad_request("Last-Event-ID must be a u64 sequence"))?;
        return Ok(Some(sequence));
    }
    if let Some(query) = query {
        for pair in query.split('&') {
            if let Some(value) = pair.strip_prefix("after=") {
                let sequence = value
                    .parse::<u64>()
                    .map_err(|_| HttpError::bad_request("after must be a u64 sequence"))?;
                return Ok(Some(sequence));
            }
        }
    }
    Ok(None)
}
