use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, OptionalFromRequest, Request};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::borrow::Cow;

/// API error, rendered as `{ "error": { "code", "message" } }` with a matching status.
#[derive(Debug, thiserror::Error)]
#[error("{code}: {message}")]
pub struct ApiError {
    pub status: StatusCode,
    pub code: Cow<'static, str>,
    pub message: String,
    /// More fields of the error object, for a refusal the client acts on (`plan` of
    /// `consent_required`, `path` of `looks_like_codebase`).
    pub details: serde_json::Map<String, serde_json::Value>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        ApiError { status, code: code.into(), message: message.into(), details: Default::default() }
    }
    /// With an extra field on the error object.
    pub fn with(mut self, key: &str, value: impl Serialize) -> Self {
        self.details.insert(key.into(), serde_json::to_value(value).expect("error details serialize"));
        self
    }
    pub fn not_found(what: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", what)
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", message)
    }
}

impl From<vangogh_io::IoError> for ApiError {
    fn from(e: vangogh_io::IoError) -> Self {
        tracing::error!("{e}");
        ApiError::internal(e.to_string())
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        tracing::error!("{e}");
        ApiError::internal(e.to_string())
    }
}

/// A refused command or run request, with the status its code means. Codes that name no known
/// refusal (`internal`, `storage_error`, anything new) are the server's fault: 500, never a
/// "conflict" a client would retry.
impl From<vangogh_commands::CommandError> for ApiError {
    fn from(e: vangogh_commands::CommandError) -> Self {
        let status = match e.code.as_str() {
            "not_found" => StatusCode::NOT_FOUND,
            "invalid_args" | "invalid_request" | "invalid_path" | "unknown_command" | "cycle" | "no_op"
            | "no_match" => StatusCode::BAD_REQUEST,
            "policy" | "not_allowed" | "read_only" => StatusCode::FORBIDDEN,
            "journal_changed" | "damaged_revision" | "missing_revision" | "invalid_state" | "session_busy"
            | "too_many_runs" | "ai_paused" | "conflict" | "file_closed" | "direction_changed"
            | "direction_waiting" | "direction_expired" | "no_session" | "nothing_to_undo" | "nothing_to_redo"
            | "not_finished" => StatusCode::CONFLICT,
            "ai_unavailable" => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        ApiError { status, code: e.code.into(), message: e.message, details: Default::default() }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut error = self.details;
        error.insert("code".into(), json!(self.code));
        error.insert("message".into(), json!(self.message));
        (self.status, axum::Json(json!({ "error": error }))).into_response()
    }
}

/// `axum::Json`, except that a body it can't read (not JSON, the wrong shape, no JSON content
/// type) is answered like every other error — `{ error: { code: "invalid_request", message } }`
/// with axum's status (400, 415 or 422) — instead of plain text.
pub struct Json<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Json<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, ApiError> {
        let body = <axum::Json<T> as FromRequest<S>>::from_request(req, state).await;
        body.map(|axum::Json(v)| Json(v)).map_err(unreadable)
    }
}

/// An optional body (`Option<Json<T>>`): none without a JSON content type, as with `axum::Json`.
impl<T: DeserializeOwned, S: Send + Sync> OptionalFromRequest<S> for Json<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Option<Self>, ApiError> {
        let body = <axum::Json<T> as OptionalFromRequest<S>>::from_request(req, state).await;
        body.map(|b| b.map(|axum::Json(v)| Json(v))).map_err(unreadable)
    }
}

fn unreadable(e: JsonRejection) -> ApiError {
    ApiError { status: e.status(), code: "invalid_request".into(), message: e.body_text(), details: Default::default() }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_commands::CommandError;

    #[test]
    fn refusals_keep_their_status_and_server_faults_are_500() {
        let status = |code: &str| ApiError::from(CommandError::new(code, "x")).status.as_u16();
        assert_eq!([status("invalid_args"), status("policy"), status("not_found")], [400, 403, 404]);
        assert_eq!(status("not_allowed"), 403, "a system command a person sent");
        assert_eq!([status("invalid_state"), status("session_busy"), status("ai_paused")], [409, 409, 409]);
        assert_eq!([status("internal"), status("storage_error"), status("something_new")], [500, 500, 500]);
    }
}
