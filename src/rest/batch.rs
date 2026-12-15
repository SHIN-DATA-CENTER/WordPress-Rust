//! Bounded WordPress /batch/v1 writes. Subrequests never originate an HTTP
//! request or choose a new site, identity, credentials or method override.
//! Validation is a preflight, NOT a transaction across the batch.
use super::{post_routes::Resource, post_schema, transport};
use crate::{
    data::{Data, positive},
    error::{Fault, Result},
    web::{Ctx, Http, ok},
};
use axum::{
    body::{Body, HttpBody},
    http::{HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::{StreamExt, stream};
use serde_json::{Map, Value, json};

const MAX_REQUESTS: usize = 25;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_COLLECTED: u64 = 16 * 1024 * 1024;
const WRITE: &[&str] = &["POST", "PUT", "PATCH", "DELETE"];

pub(super) fn describe() -> Value {
    json!({
        "namespace":"","methods":["POST"],"endpoints":[{
            "methods":["POST"],"args":{
                "validation":{"type":"string","enum":["normal","require-all-validate"],"default":"normal"},
                "requests":{"required":true,"type":"array","maxItems":MAX_REQUESTS,"items":{
                    "type":"object","properties":{
                        "method":{"type":"string","enum":WRITE,"default":"POST"},
                        "path":{"type":"string","required":true},
                        "body":{"type":"object","additionalProperties":true},
                        "headers":{"type":"object","description":"Only JSON Accept or Content-Type metadata is supported."}
                    }
                }}
            }
        }]
    })
}

pub(super) fn term_endpoints(item: bool) -> Value {
    let mut entries = vec![json!({"methods":["GET"]})];
    if item {
        entries.push(json!({"methods":["POST","PUT","PATCH"],"allow_batch":{"v1":true}}));
        entries.push(json!({"methods":["DELETE"],"allow_batch":{"v1":true},"args":{"force":{"type":"boolean","required":true}}}));
    } else {
        entries.push(json!({"methods":["POST"],"allow_batch":{"v1":true},"args":{"name":{"type":"string","required":true}}}));
    }
    Value::Array(entries)
}
pub(super) fn term_options(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    if parts.len() > 1 || parts.first().is_some_and(|id| positive(id).is_err()) {
        return Ok(ok(json!([])));
    }
    let item = !parts.is_empty();
    let methods = if item {
        super::methods("categories")
    } else {
        vec!["GET", "POST"]
    };
    let mut response = ok(r.q.project(
        json!({"namespace":"wp/v2","methods":methods,"endpoints":term_endpoints(item)}),
    )?);
    let allow = if c.at_least(crate::auth::Role::Editor) {
        methods.join(", ")
    } else {
        "GET".to_owned()
    };
    response.headers_mut().insert(
        header::ALLOW,
        HeaderValue::from_str(&allow).map_err(Fault::internal)?,
    );
    Ok(response)
}

fn unsupported() -> Fault {
    Fault(
        StatusCode::BAD_REQUEST,
        "rest_batch_not_allowed",
        "Use local posts, pages, categories or tags writes in batches.".into(),
    )
}
fn invalid() -> Fault {
    Fault::bad("Invalid batch parameters.")
}

// Reject a malformed outer array before executing anything, even in normal mode.
fn shape(value: &Value) -> Result<&Map<String, Value>> {
    let row = value.as_object().ok_or_else(invalid)?;
    if row
        .keys()
        .any(|k| !matches!(k.as_str(), "method" | "path" | "body" | "headers"))
        || !row.get("path").is_some_and(Value::is_string)
        || row
            .get("method")
            .is_some_and(|v| !v.as_str().is_some_and(|s| WRITE.contains(&s)))
        || row.get("body").is_some_and(|v| !v.is_object())
        || row.get("headers").is_some_and(|v| !v.is_object())
    {
        return Err(invalid());
    }
    Ok(row)
}
fn metadata(row: &Map<String, Value>) -> Result<()> {
    if let Some(headers) = row.get("headers").and_then(Value::as_object) {
        for (key, value) in headers {
            if !(key.eq_ignore_ascii_case("accept") || key.eq_ignore_ascii_case("content-type")) {
                return Err(unsupported());
            }
            let item = |v: &Value| {
                v.as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("application/json"))
            };
            if !item(value)
                && !value
                    .as_array()
                    .is_some_and(|a| !a.is_empty() && a.iter().all(item))
            {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

fn post_data(c: &Ctx, kind: &str, item: bool, d: &Data) -> Result<()> {
    let args = post_schema::arguments(
        kind,
        if item {
            Resource::Item
        } else {
            Resource::Collection
        },
        "POST",
    );
    for (key, value) in &d.0 {
        // No credential fields or ID overrides in a subrequest. Use the normal
        // individual routes for passwords and extension-specific metadata.
        if matches!(key.as_str(), "password" | "id" | "meta") {
            return Err(unsupported());
        }
        let attr = args.get(key).ok_or_else(unsupported)?;
        if let Some(choices) = attr["enum"].as_array()
            && !choices.contains(value)
        {
            return Err(invalid());
        }
        match attr["type"].as_str() {
            Some("string") if value.is_string() => {}
            Some("integer") => {
                d.number(key, 0)?;
            }
            Some("boolean") => {
                d.flag(key, false)?;
            }
            Some("array") if value.is_array() => {
                d.ids(key)?;
            }
            None if matches!(key.as_str(), "title" | "content" | "excerpt")
                && (value.is_string() || value.get("raw").is_some_and(Value::is_string)) => {}
            _ => return Err(invalid()),
        }
    }
    let title = d.text("title", "").trim();
    let content = d.text("content", "");
    let excerpt = d.text("excerpt", "");
    if (!item && title.is_empty() && content.is_empty() && excerpt.is_empty())
        || title.len() > 4096
        || excerpt.len() > 100_000
        || d.text("template", "").len() > 100
    {
        return Err(invalid());
    }
    c.clock.zone.requested(d)?;
    Ok(())
}

fn term_data(ep: &str, item: bool, d: &Data) -> Result<()> {
    for (key, value) in &d.0 {
        match key.as_str() {
            "name" | "description" | "slug" if value.is_string() => {}
            "parent" if ep == "categories" && d.number(key, 0)? >= 0 => {}
            _ => return Err(invalid()),
        }
    }
    if !item || d.has("name") {
        d.required("name", 200)?;
    }
    if d.has("slug") && crate::data::slug(d.text("slug", "")).is_empty() {
        return Err(invalid());
    }
    Ok(())
}

fn deletion(ep: &str, query: &mut Data, data: &Data) -> Result<()> {
    for (k, v) in &data.0 {
        if query.has(k) {
            return Err(invalid());
        }
        query.set(k, v.clone());
    }
    let term = matches!(ep, "categories" | "tags");
    if query
        .0
        .keys()
        .any(|k| k != "force" && (term || k != "version"))
        || (!query.flag("force", false)? && term)
        || query.has("version") && query.number("version", 0)? < 1
    {
        return Err(invalid());
    }
    Ok(())
}

fn prepare(c: &Ctx, row: &Map<String, Value>) -> Result<Http> {
    metadata(row)?;
    let method = Method::from_bytes(
        row.get("method")
            .and_then(Value::as_str)
            .unwrap_or("POST")
            .as_bytes(),
    )
    .map_err(|_| invalid())?;
    let path = row["path"].as_str().ok_or_else(invalid)?;
    if path.len() > 4096 || path.contains(['#', '\\']) || path.chars().any(char::is_control) {
        return Err(invalid());
    }
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let path = path.strip_suffix('/').unwrap_or(path);
    let mut parts = path
        .strip_prefix("/wp/v2/")
        .ok_or_else(unsupported)?
        .split('/');
    let ep = parts.next().unwrap_or_default();
    if !matches!(ep, "posts" | "pages" | "categories" | "tags") {
        return Err(unsupported());
    }
    let item = parts.next();
    if parts.next().is_some() || (item.is_none() && method != Method::POST) {
        return Err(unsupported());
    }
    if let Some(id) = item {
        if !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid());
        }
        positive(id)?;
    }
    let mut q = Data::default();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if q.has(&key) {
            return Err(invalid());
        }
        q.set(&key, value.into_owned());
    }
    let body = Data(
        row.get("body")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
    );
    if method == Method::DELETE {
        deletion(ep, &mut q, &body)?;
    } else {
        if !q.0.is_empty() || body.0.is_empty() {
            return Err(invalid());
        }
        match ep {
            "posts" | "pages" => post_data(
                c,
                if ep == "posts" { "post" } else { "page" },
                item.is_some(),
                &body,
            )?,
            _ => term_data(ep, item.is_some(), &body)?,
        }
    }
    Ok(Http {
        method,
        path: format!("/wp-json{path}"),
        q,
        body,
        headers: Default::default(),
        raw: Default::default(),
        multipart: None,
    })
}

fn assemble(c: &Ctx, prepared: Vec<Result<Http>>, strict: bool) -> Response {
    let failed = strict && prepared.iter().any(Result::is_err);
    let mut chunks = vec![Body::from(if failed {
        r#"{"failed":"validation","responses":["#
    } else {
        r#"{"responses":["#
    })];
    let mut size = 0u64;
    for (i, next) in prepared.into_iter().enumerate() {
        if i != 0 {
            chunks.push(Body::from(","));
        }
        let response = match next {
            Err(f) => f.into_response(),
            Ok(_) if failed => {
                chunks.push(Body::from("null"));
                continue;
            }
            Ok(_) if size >= MAX_COLLECTED => Fault(
                StatusCode::PAYLOAD_TOO_LARGE,
                "rest_batch_limit",
                "Not run: split the response across smaller batches.".into(),
            )
            .into_response(),
            Ok(r) => super::endpoint(c, &r).unwrap_or_else(IntoResponse::into_response),
        };
        // Keep the complete final receipt even if it crosses the limit. Do
        // not execute further writes whose receipts cannot be returned.
        size = size.saturating_add(response.body().size_hint().exact().unwrap_or(MAX_COLLECTED));
        chunks.push(transport::envelope(response).into_body());
    }
    chunks.push(Body::from("]}"));
    let mut result = Response::new(Body::from_stream(
        stream::iter(chunks).flat_map(Body::into_data_stream),
    ));
    *result.status_mut() = StatusCode::MULTI_STATUS;
    result.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    result
}

pub(super) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    if r.method == Method::OPTIONS {
        let mut response = ok(r.q.project(describe())?);
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("POST"));
        return Ok(response);
    }
    if r.method != Method::POST {
        return Err(Fault::not_found());
    }
    c.actor()?;
    if r.raw.len() > MAX_BYTES {
        return Err(Fault(
            StatusCode::PAYLOAD_TOO_LARGE,
            "rest_batch_limit",
            "Batch JSON exceeds 2 MiB.".into(),
        ));
    }
    if r.body
        .0
        .keys()
        .any(|key| !matches!(key.as_str(), "validation" | "requests" | "_wpnonce"))
    {
        return Err(invalid());
    }
    let strict = match r.body.0.get("validation") {
        None => false,
        Some(Value::String(s)) if s == "normal" => false,
        Some(Value::String(s)) if s == "require-all-validate" => true,
        _ => return Err(invalid()),
    };
    let requests = r
        .body
        .0
        .get("requests")
        .and_then(Value::as_array)
        .filter(|list| list.len() <= MAX_REQUESTS)
        .ok_or_else(invalid)?;
    let rows = requests.iter().map(shape).collect::<Result<Vec<_>>>()?;
    let prepared = rows.into_iter().map(|row| prepare(c, row)).collect();
    Ok(assemble(c, prepared, strict))
}
