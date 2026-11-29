use crate::Ctx;
use crate::RequestIdentity;
use crate::error::HttpError;
use arca_harness_api::UserId;
use axum::body::Bytes;
use axum::extract::Request;
use axum::extract::{FromRef, FromRequest, FromRequestParts};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::Arc;

pub(crate) const MAX_BODY_BYTES: usize = 64 * 1024;

/// The user a request is attributed to: authenticated through the `Authorization: Bearer`
/// header on remote listeners, or taken from the provisioned service identity on the
/// per-user Unix socket.
pub(crate) struct AuthUser(pub UserId);

impl<S> FromRequestParts<S> for AuthUser
where
    Arc<Ctx>: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let ctx = Arc::<Ctx>::from_ref(state);
        let user = match &ctx.identity {
            RequestIdentity::Local(identity) => identity.user_id.clone(),
            RequestIdentity::Bearer(auth) => {
                let value = parts
                    .headers
                    .get(AUTHORIZATION)
                    .ok_or_else(|| HttpError::unauthorized("missing Authorization header"))?;
                let raw = value.to_str().map_err(|_| {
                    HttpError::unauthorized("Authorization header is not valid UTF-8")
                })?;
                let token = raw
                    .strip_prefix("Bearer ")
                    .filter(|token| !token.is_empty())
                    .ok_or_else(|| {
                        HttpError::unauthorized("Authorization header must be a Bearer token")
                    })?;
                auth.authenticate(token).await?
            }
        };
        Ok(AuthUser(user))
    }
}

/// JSON request body with the application/json content type, capped at 64 KiB. Extraction
/// failures become `badRequest` or `payloadTooLarge` `ErrorBody` responses.
pub(crate) struct Json<T>(pub T);

impl<S, T> FromRequest<S> for Json<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = HttpError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let content_type = req
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok());
        if !content_type.is_some_and(is_json_media_type) {
            return Err(HttpError::bad_request(
                "request body must use the application/json content type",
            ));
        }
        // A body over the router limit fails while reading; other read failures cannot
        // reach the client either way, so every rejection maps to the payload limit.
        let bytes = Bytes::from_request(req, state)
            .await
            .map_err(|_| HttpError::payload_too_large())?;
        serde_json::from_slice(&bytes)
            .map(Json)
            .map_err(|err| HttpError::bad_request(format!("request body is not valid JSON: {err}")))
    }
}

pub(crate) fn is_json_media_type(value: &str) -> bool {
    value
        .split(';')
        .next()
        .map(str::trim)
        .is_some_and(|media_type| media_type.eq_ignore_ascii_case("application/json"))
}

impl<T> IntoResponse for Json<T>
where
    T: Serialize,
{
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}
