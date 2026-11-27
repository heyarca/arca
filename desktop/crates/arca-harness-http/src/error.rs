use arca_harness_api::{ErrorBody, HarnessError};
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

pub(crate) const CODE_BAD_REQUEST: &str = "badRequest";
pub(crate) const CODE_PAYLOAD_TOO_LARGE: &str = "payloadTooLarge";
pub(crate) const CODE_UNAUTHORIZED: &str = "unauthorized";

/// Every non-2xx response of the API carries one JSON `ErrorBody`.
pub(crate) struct HttpError {
    status: StatusCode,
    body: ErrorBody,
}

impl HttpError {
    pub(crate) fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            body: ErrorBody {
                code: code.to_owned(),
                message: message.into(),
            },
        }
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, CODE_BAD_REQUEST, message)
    }

    pub(crate) fn payload_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            CODE_PAYLOAD_TOO_LARGE,
            "request body exceeds the 64 KiB limit",
        )
    }

    pub(crate) fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, CODE_UNAUTHORIZED, message)
    }

    pub(crate) fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "notFound", "no route for this path")
    }
}

impl From<HarnessError> for HttpError {
    fn from(err: HarnessError) -> Self {
        let (code_number, code) = err.status_and_code();
        let status = StatusCode::from_u16(code_number).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let message = if status.is_server_error() {
            generic_server_message(code)
        } else {
            err.to_string()
        };
        Self::new(status, code, message)
    }
}

/// Server-class errors carry internal or upstream detail; the response keeps only the class.
fn generic_server_message(code: &str) -> String {
    match code {
        "unavailable" => "the orchestrator is unavailable".to_owned(),
        _ => "internal harness error".to_owned(),
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}
