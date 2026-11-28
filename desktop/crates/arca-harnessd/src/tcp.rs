//! The loopback tcp endpoint of the Harness v3 API (docs/architecture/v3, PR #82): the
//! same router and service as the Unix socket, reachable with the bearer caller secret,
//! with the service identity served at `GET /v3/identity`.

use std::sync::Arc;

use arca_harness_api::{Authenticator, ErrorBody, HarnessService, ServiceIdentity};
use arca_harness_http::router;
use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;

/// The v3 router of the tcp endpoint: the shared service behind the shared routes, an
/// authenticated `GET /v3/identity`, and a gate that authenticates the bearer caller
/// secret on every request before it reaches the service.
pub fn tcp_router(
    service: Arc<dyn HarnessService>,
    authenticator: Arc<dyn Authenticator>,
    identity: ServiceIdentity,
) -> Router {
    router(service, authenticator.clone())
        .route(
            "/v3/identity",
            get(move || {
                let identity = identity.clone();
                async move { axum::Json(identity) }
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            authenticator,
            require_caller_secret,
        ))
}

/// 401 with the shared JSON error body; the message matches the bearer extraction of
/// the v3 router.
fn unauthorized(message: &'static str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(ErrorBody {
            code: "unauthorized".to_owned(),
            message: message.to_owned(),
        }),
    )
        .into_response()
}

async fn require_caller_secret(
    State(authenticator): State<Arc<dyn Authenticator>>,
    request: Request,
    next: Next,
) -> Response {
    let Some(value) = request.headers().get(AUTHORIZATION) else {
        return unauthorized("missing Authorization header");
    };
    let Ok(raw) = value.to_str() else {
        return unauthorized("Authorization header is not valid UTF-8");
    };
    let Some(token) = raw
        .strip_prefix("Bearer ")
        .filter(|token| !token.is_empty())
    else {
        return unauthorized("Authorization header must be a Bearer token");
    };
    if authenticator.authenticate(token).await.is_err() {
        return unauthorized("authentication required");
    }
    next.run(request).await
}
