//! REST transport features that do not change endpoint authorization or JSON views.
use crate::{
    data::Page,
    error::{Fault, Result},
    web::{Ctx, Http},
};
use axum::{
    body::{Body, Bytes},
    http::{HeaderValue, Method, header},
    response::Response,
};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use url::form_urlencoded;

pub(crate) fn wants_envelope(r: &Http) -> bool {
    if !r.q.has("_envelope") || r.method == Method::HEAD {
        return false;
    }
    let path = r
        .path
        .strip_prefix("/sites/")
        .and_then(|tail| tail.split_once('/'))
        .map_or(r.path.as_str(), |(_, inner)| {
            &r.path[r.path.len() - inner.len() - 1..]
        });
    path == "/wp-json" || path.starts_with("/wp-json/") || (path == "/" && r.q.has("rest_route"))
}

// Deliberately narrower than PHP: only POST can tunnel a write, never GET.
// This is called after origin checks and before credential/nonce checks.
pub(crate) fn override_method(r: &mut Http) -> Result<()> {
    if !r.is_rest() {
        return Ok(());
    }
    let by_query = r.q.has("_method");
    let by_header = r.headers.contains_key("x-http-method-override");
    if !by_query && !by_header {
        return Ok(());
    }
    if r.method != Method::POST
        || (by_query && by_header)
        || r.headers.get_all("x-http-method-override").iter().count() > 1
    {
        return Err(Fault::bad(
            "Pass one REST method override on a POST request.",
        ));
    }
    let requested = if by_query {
        r.q.text("_method", "")
    } else {
        r.header("x-http-method-override")
    };
    r.method = match requested.to_ascii_uppercase().as_str() {
        "PATCH" => Method::PATCH,
        "PUT" => Method::PUT,
        "DELETE" => Method::DELETE,
        _ => return Err(Fault::bad("Expected PUT, PATCH or DELETE.")),
    };
    Ok(())
}

fn filter_key(c: &Ctx, key: &str) -> bool {
    // Build pagination URLs from a positive list. Never echo an arbitrary
    // query string, authentication parameter, nonce or password into Link.
    let basic_key = key
        .strip_suffix("[terms]")
        .or_else(|| key.strip_suffix("[include_children]"))
        .or_else(|| key.strip_suffix("[operator]"))
        .unwrap_or(key);
    let tax = basic_key.strip_suffix("_exclude").unwrap_or(basic_key);
    if matches!(tax, "categories" | "tags") || c.registry.taxonomies.contains_key(tax) {
        return true;
    }
    matches!(
        key,
        "_fields"
            | "_embed"
            | "_envelope"
            | "per_page"
            | "context"
            | "search"
            | "search_columns"
            | "search_semantics"
            | "orderby"
            | "order"
            | "include"
            | "exclude"
            | "after"
            | "before"
            | "modified_after"
            | "modified_before"
            | "author"
            | "author_exclude"
            | "parent"
            | "parent_exclude"
            | "post"
            | "status"
            | "slug"
            | "sticky"
            | "menu_order"
            | "mime_type"
            | "media_type"
            | "categories"
            | "tags"
            | "categories_exclude"
            | "tags_exclude"
            | "roles"
            | "capabilities"
            | "has_published_posts"
            | "who"
            | "type"
            | "subtype"
            | "hide_empty"
            | "tax_relation"
            | "format"
    )
}
pub(super) fn pagination(c: &Ctx, r: &Http, response: &mut Response) -> Result<()> {
    // Don't echo address filters into Link headers, and don't supply a
    // URL silently dropping that constraint. Totals remain available.
    let path = r.path.trim_end_matches('/');
    let private_search = path == "/wp-json/wp/v2/users"
        && r.q.has("search")
        && r.q
            .list("search_columns")?
            .iter()
            .any(|name| matches!(name.as_str(), "email" | "username"));
    if !r.read() || (path == "/wp-json/wp/v2/comments" && r.q.has("author_email")) || private_search
    {
        return Ok(());
    }
    let Some(total) = response
        .headers()
        .get("x-wp-total")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok())
    else {
        return Ok(());
    };
    let page = Page::new(&r.q)?;
    let Some(path) = r.path.strip_prefix("/wp-json/") else {
        return Ok(());
    };
    if !path
        .bytes()
        .all(|ch| ch.is_ascii_alphanumeric() || b"-_./".contains(&ch))
    {
        return Ok(());
    }
    let use_offset = r.q.has("offset");
    let mut links = vec![];
    for (rel, enabled, step) in [
        ("prev", page.offset > 0, -1),
        ("next", page.offset + page.size < total, 1),
    ] {
        if !enabled {
            continue;
        }
        let mut params = form_urlencoded::Serializer::new(String::new());
        for (key, value) in &r.q.0 {
            let ability_filter = path.trim_end_matches('/') == "wp-abilities/v1/abilities"
                && super::abilities::link_key(key);
            let sticky_filter =
                path.trim_end_matches('/') == "wp/v2/posts" && key == "ignore_sticky";
            if !ability_filter && !sticky_filter && !filter_key(c, key) {
                continue;
            }
            match value {
                Value::String(s) => {
                    params.append_pair(key, s);
                }
                Value::Array(items) => {
                    for s in items.iter().filter_map(Value::as_str) {
                        params.append_pair(&format!("{key}[]"), s);
                    }
                }
                _ => {}
            }
        }
        if use_offset {
            params.append_pair(
                "offset",
                &(page.offset + page.size * step).max(0).to_string(),
            );
        } else {
            params.append_pair("page", &(page.n + step).to_string());
        }
        links.push(format!(
            r#"<{}/wp-json/{path}?{}>; rel="{rel}""#,
            c.base,
            params.finish()
        ));
    }
    let value = links.join(", ");
    if !links.is_empty() && value.len() <= 8192 {
        response.headers_mut().insert(
            header::LINK,
            HeaderValue::from_str(&value).map_err(Fault::internal)?,
        );
    }
    Ok(())
}

pub(crate) fn envelope(response: Response) -> Response {
    if response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_none_or(|v| !v.starts_with("application/json"))
    {
        return response;
    }
    let mut headers = serde_json::Map::new();
    for name in [
        "X-WP-Total",
        "X-WP-TotalPages",
        "Link",
        "Allow",
        "Location",
        "Retry-After",
    ] {
        if let Some(v) = response.headers().get(name).and_then(|v| v.to_str().ok()) {
            let value = if name.starts_with("X-WP-") {
                v.parse::<u64>().map_or(json!(v), |n| json!(n))
            } else {
                json!(v)
            };
            headers.insert(name.to_owned(), value);
        }
    }
    // Keep the already-authorized JSON as a stream. In particular, do not
    // deserialize and allocate a second copy of an article collection.
    let prefix = format!(
        r#"{{"status":{},"headers":{},"body":"#,
        response.status().as_u16(),
        Value::Object(headers)
    );
    let start = stream::once(async move { Ok::<Bytes, axum::Error>(Bytes::from(prefix)) });
    let end = stream::once(async { Ok::<Bytes, axum::Error>(Bytes::from_static(b"}")) });
    let mut result = Response::new(Body::from_stream(
        start
            .chain(response.into_body().into_data_stream())
            .chain(end),
    ));
    result.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    result
}
