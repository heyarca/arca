//! The loopback tcp endpoint of the Harness v3 API (docs/architecture/v3, PR #82): the
//! same router and service as the Unix socket, reachable with the bearer caller secret,
//! with a challenge proof that lets a client verify the server before it sends the
//! secret, and the service identity served at `GET /v3/identity` behind the bearer.

use std::fmt::Write as _;
use std::sync::Arc;

use arca_harness_api::{Authenticator, ErrorBody, HarnessService, ServiceIdentity};
use arca_harness_http::router;
use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine as _;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use digest::KeyInit;
use hmac::{Hmac, Mac};
use serde::Serialize;
use sha2_11::Sha256;
use subtle::ConstantTimeEq;

use crate::secret::CallerSecret;

/// The ASCII prefix of every server proof (docs/architecture/v3 tcp handshake).
const SERVER_PROOF_PREFIX: &[u8] = b"harnessd-server";

/// The accepted challenge length range after decoding, in bytes.
const CHALLENGE_MIN_BYTES: usize = 16;
const CHALLENGE_MAX_BYTES: usize = 64;

/// The proof body of an unauthenticated `GET /v3/identity?challenge=<nonce>`: the only
/// response a caller without a bearer ever receives, and never an identity detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerProof {
    /// Hex HMAC-SHA256 over `harnessd-server` and the challenge as sent, keyed with the
    /// caller secret.
    pub proof: String,
}

/// The client side of the server proof: `true` when `proof` is the hex HMAC-SHA256 of
/// [`SERVER_PROOF_PREFIX`] and the challenge exactly as it was sent, keyed with
/// `secret`. The comparison runs in constant time, so a client can verify the server
/// before it sends the bearer anywhere; a proof never authenticates a request.
pub fn verify_server_proof(secret: &str, nonce: &str, proof: &str) -> bool {
    let Some(provided) = hex_bytes_32(proof) else {
        return false;
    };
    let Some(expected) = server_proof_bytes(&CallerSecret::new(secret.to_owned()), nonce) else {
        return false;
    };
    bool::from(provided.ct_eq(&expected))
}

/// The decoded length of a challenge: hex when every character is a hex digit and the
/// length is even, otherwise base64url; `None` when it is neither, or its decoded
/// length is outside the accepted range.
fn challenge_len(nonce: &str) -> Option<usize> {
    let is_hex = !nonce.is_empty()
        && nonce.len().is_multiple_of(2)
        && nonce.bytes().all(|byte| byte.is_ascii_hexdigit());
    let length = if is_hex {
        nonce.len() / 2
    } else {
        URL_SAFE_NO_PAD
            .decode(nonce)
            .or_else(|_| URL_SAFE.decode(nonce))
            .ok()?
            .len()
    };
    (CHALLENGE_MIN_BYTES..=CHALLENGE_MAX_BYTES)
        .contains(&length)
        .then_some(length)
}

/// The raw proof of this server for one challenge. HMAC accepts any key length, so the
/// only failure is a broken HMAC implementation.
fn server_proof_bytes(secret: &CallerSecret, nonce: &str) -> Option<[u8; 32]> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.expose().as_bytes()).ok()?;
    mac.update(SERVER_PROOF_PREFIX);
    mac.update(nonce.as_bytes());
    Some(mac.finalize().into_bytes().into())
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn hex_bytes_32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (index, chunk) in text.as_bytes().chunks(2).enumerate() {
        out[index] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(out)
}

/// The v3 router of the tcp endpoint: the shared service behind the shared routes, an
/// identity route that answers bearer holders with the identity and challenge carriers
/// with a server proof, and a gate that authenticates the bearer caller secret on every
/// other request before it reaches the service.
pub fn tcp_router(
    service: Arc<dyn HarnessService>,
    authenticator: Arc<dyn Authenticator>,
    identity: ServiceIdentity,
    secret: CallerSecret,
) -> Router {
    tcp_router_with_routes(service, authenticator, identity, secret, Router::new())
}

pub(crate) fn tcp_router_with_routes(
    service: Arc<dyn HarnessService>,
    authenticator: Arc<dyn Authenticator>,
    identity: ServiceIdentity,
    secret: CallerSecret,
    extra: Router,
) -> Router {
    authenticated_router(
        router(service, Arc::clone(&authenticator)).merge(extra),
        authenticator,
        identity,
        secret,
    )
}

pub(crate) fn authenticated_router(
    routes: Router,
    authenticator: Arc<dyn Authenticator>,
    identity: ServiceIdentity,
    secret: CallerSecret,
) -> Router {
    let identity_state = Arc::new(IdentityState {
        identity,
        secret,
        authenticator: Arc::clone(&authenticator),
    });
    routes
        .route(
            "/v3/identity",
            get(
                move |headers: HeaderMap,
                      axum::extract::RawQuery(query): axum::extract::RawQuery| {
                    let state = identity_state.clone();
                    async move { identity_endpoint(&state, headers, query).await }
                },
            ),
        )
        .layer(axum::middleware::from_fn_with_state(
            authenticator,
            require_caller_secret,
        ))
}

#[derive(Clone)]
struct IdentityState {
    identity: ServiceIdentity,
    secret: CallerSecret,
    authenticator: Arc<dyn Authenticator>,
}

/// What the Authorization header of the identity route carries.
enum BearerHeader<'a> {
    Absent,
    /// The header exists but is not a usable bearer token; the message is the refusal.
    Malformed(&'static str),
    Token(&'a str),
}

fn bearer_header<'a>(headers: &'a HeaderMap) -> BearerHeader<'a> {
    let Some(value) = headers.get(AUTHORIZATION) else {
        return BearerHeader::Absent;
    };
    let Ok(raw) = value.to_str() else {
        return BearerHeader::Malformed("Authorization header is not valid UTF-8");
    };
    match raw
        .strip_prefix("Bearer ")
        .filter(|token| !token.is_empty())
    {
        Some(token) => BearerHeader::Token(token),
        None => BearerHeader::Malformed("Authorization header must be a Bearer token"),
    }
}

/// The challenge value of the query string, when one is present.
fn challenge_of(query: &str) -> Option<&str> {
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("challenge="))
}

async fn identity_endpoint(
    state: &IdentityState,
    headers: HeaderMap,
    query: Option<String>,
) -> Response {
    match bearer_header(&headers) {
        BearerHeader::Token(token) => {
            return match state.authenticator.authenticate(token).await {
                Ok(_) => (StatusCode::OK, axum::Json(state.identity.clone())).into_response(),
                Err(_) => unauthorized("authentication required"),
            };
        }
        BearerHeader::Malformed(message) => return unauthorized(message),
        BearerHeader::Absent => {}
    }
    let Some(nonce) = query.as_deref().and_then(challenge_of) else {
        // Identity details stay behind the bearer; nothing else is served here.
        return unauthorized("missing Authorization header");
    };
    if challenge_len(nonce).is_none() {
        return bad_request("the challenge must be 16 to 64 bytes of hex or base64url");
    }
    match server_proof_bytes(&state.secret, nonce) {
        Some(proof) => (
            StatusCode::OK,
            axum::Json(ServerProof {
                proof: hex_encode(&proof),
            }),
        )
            .into_response(),
        None => internal_error(),
    }
}

/// The identity route is the one path the bearer gate does not answer itself: it
/// decides between the bearer identity and the unauthenticated challenge proof.
fn identity_path(request: &Request) -> bool {
    request.uri().path() == "/v3/identity"
}

async fn require_caller_secret(
    State(authenticator): State<Arc<dyn Authenticator>>,
    request: Request,
    next: Next,
) -> Response {
    if identity_path(&request) {
        return next.run(request).await;
    }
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

/// 401 with the shared JSON error body; the message matches the bearer extraction of
/// the v3 router.
fn unauthorized(message: &'static str) -> Response {
    error_response(StatusCode::UNAUTHORIZED, "unauthorized", message)
}

fn bad_request(message: &'static str) -> Response {
    error_response(StatusCode::BAD_REQUEST, "badRequest", message)
}

fn internal_error() -> Response {
    error_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "internal harness error",
    )
}

fn error_response(status: StatusCode, code: &'static str, message: &'static str) -> Response {
    (
        status,
        axum::Json(ErrorBody {
            code: code.to_owned(),
            message: message.to_owned(),
        }),
    )
        .into_response()
}
