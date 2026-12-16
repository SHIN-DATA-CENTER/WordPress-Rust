//! Kept separate from the native JSON transfer endpoint. This is a
//! download only: no ZIP extraction, package installation or code execution.
use super::{Ctx, Fault, HeaderValue, Http, Response, Result, Role, Value, json, ok};
use crate::{themes, web::content};
use axum::http::{Method, StatusCode, header};

pub(super) const PATH: &str = "/wp-block-editor/v1/export";
pub(super) fn describe() -> Value {
    json!({"namespace":"wp-block-editor/v1","methods":["GET"],"endpoints":[{"methods":["GET"],"args":{}}],
        "wpr_content_type":"application/zip","wpr_projection":true})
}

pub(super) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    if !r.read() {
        return Err(Fault::not_found());
    }
    let allowed = c.at_least(Role::Administrator);
    let mut response = if r.method == Method::OPTIONS {
        ok(r.q.project(describe())?)
    } else {
        if !allowed {
            return Err(Fault(
                if c.user.is_some() {
                    StatusCode::FORBIDDEN
                } else {
                    StatusCode::UNAUTHORIZED
                },
                "rest_cannot_export_templates",
                "You need permission to export site templates.".into(),
            ));
        }
        if ["_fields", "_embed", "_envelope", "_jsonp"]
            .iter()
            .any(|key| r.q.has(key))
        {
            return Err(Fault::bad(
                "JSON response options cannot be applied to an archive.",
            ));
        }
        let (name, bytes) = themes::portable::export(c)?;
        let length = HeaderValue::from(bytes.len());
        let mut reply = content("application/zip", bytes);
        let headers = reply.headers_mut();
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&format!("attachment; filename={name}"))
                .map_err(Fault::internal)?,
        );
        headers.insert(header::CONTENT_LENGTH, length);
        reply
    };
    if allowed {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
    }
    Ok(response)
}
