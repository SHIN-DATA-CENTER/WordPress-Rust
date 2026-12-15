//! Public XML responses share conditional-read behavior, never credentials.
use crate::{
    error::{Fault, Result},
    web::{Http, content},
};
use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};

pub(super) fn respond(r: &Http, mime: &'static str, text: String) -> Result<Response> {
    let tag = format!("\"{}\"", hex::encode(Sha256::digest(text.as_bytes())));
    let fresh = r.header("if-none-match").split(',').any(|candidate| {
        let value = candidate.trim();
        value == "*" || value.strip_prefix("W/").unwrap_or(value) == tag
    });
    let mut result = if fresh {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        content(mime, text)
    };
    let headers = result.headers_mut();
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&tag).map_err(Fault::internal)?,
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    Ok(result)
}
