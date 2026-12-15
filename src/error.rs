use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::fmt::Display;

#[derive(Debug)]
pub struct Fault(pub StatusCode, pub &'static str, pub String);

pub type Result<T> = std::result::Result<T, Fault>;

impl Fault {
    pub fn bad(message: impl Into<String>) -> Self {
        Self(
            StatusCode::BAD_REQUEST,
            "rest_invalid_param",
            message.into(),
        )
    }
    pub fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "rest_no_route", "Not found.".into())
    }
    pub fn denied() -> Self {
        Self(
            StatusCode::FORBIDDEN,
            "rest_forbidden",
            "This action is not allowed.".into(),
        )
    }
    pub fn login() -> Self {
        Self(
            StatusCode::UNAUTHORIZED,
            "rest_not_logged_in",
            "Please sign in.".into(),
        )
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, "rest_conflict", message.into())
    }
    pub fn busy() -> Self {
        Self(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limit",
            "Please try again later.".into(),
        )
    }
    pub fn internal(reason: impl Display) -> Self {
        eprintln!("Server error: {reason}");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "The request could not be completed.".into(),
        )
    }
}
impl From<rusqlite::Error> for Fault {
    fn from(err: rusqlite::Error) -> Self {
        match err.sqlite_error_code() {
            Some(rusqlite::ErrorCode::ConstraintViolation) => {
                Self::conflict("A value conflicts with an existing record.")
            }
            Some(rusqlite::ErrorCode::DatabaseBusy) => Self::busy(),
            _ => Self::internal(err),
        }
    }
}
impl From<std::io::Error> for Fault {
    fn from(err: std::io::Error) -> Self {
        Self::internal(err)
    }
}
impl Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.1, self.2)
    }
}
impl std::error::Error for Fault {}
impl IntoResponse for Fault {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(json!({"code":self.1,"message":self.2,"data":{"status":self.0.as_u16()}})),
        )
            .into_response()
    }
}
