//! The WordPress collection and item are read-only. Only the explicitly
//! namespaced sibling endpoint can switch the two locally installed builds.
use super::{Ctx, Fault, HeaderValue, Http, Response, Result, Role, Value, json, ok};
use crate::themes;
use axum::http::Method;

const ITEM: &str = "/wp/v2/themes/(?P<stylesheet>[a-z][a-z0-9-]{0,47})";
const REVISIONS: &str = "wpr-revisions";
const ROLLBACK: &str = "wpr-rollback";
fn interactive(c: &Ctx) -> bool {
    c.user
        .as_ref()
        .is_some_and(|a| !a.application && a.role == Role::Administrator)
}
fn schema(kind: &str, help: bool) -> Value {
    let methods = if kind == ROLLBACK {
        json!(["POST"])
    } else {
        json!(["GET"])
    };
    let mut out = json!({"namespace":"wp/v2","methods":methods});
    if help {
        let args = match kind {
            ROLLBACK => json!({
                "revision":{"type":"string","required":true,"pattern":"^[a-fA-F0-9]{64}$"},
                "restore_revision":{"type":"string","required":true,"pattern":"^[a-fA-F0-9]{64}$"},
                "active":{"type":"boolean","required":true}}),
            "collection" => {
                json!({"status":{"type":"array","items":{"type":"string","enum":["active","inactive"]}}})
            }
            _ => json!({}),
        };
        out["endpoints"] = json!([{"methods":methods,"args":args}]);
    }
    out
}
pub(super) fn register(c: &Ctx, help: bool, routes: &mut Value) {
    routes["/wp/v2/themes"] = schema("collection", help);
    routes[ITEM] = schema("item", help);
    if interactive(c) {
        for action in [REVISIONS, ROLLBACK] {
            routes[format!("{ITEM}/{action}")] = schema(action, help);
        }
    }
}

pub(super) fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    let kind = match parts {
        [] => "collection",
        [slug] if themes::valid_slug(slug) => "item",
        [slug, action @ (REVISIONS | ROLLBACK)] if themes::valid_slug(slug) => {
            c.require(Role::Administrator)?;
            if !interactive(c) {
                return Err(Fault::denied());
            }
            *action
        }
        _ => return Err(Fault::not_found()),
    };
    if r.method == Method::OPTIONS {
        let mut out = ok(schema(kind, true));
        out.headers_mut().insert(
            "allow",
            HeaderValue::from_static(if kind == ROLLBACK { "POST" } else { "GET" }),
        );
        return Ok(out);
    }
    if kind == ROLLBACK {
        if r.method != Method::POST {
            return Err(Fault::denied());
        }
        let d = &r.body;
        if d.0.keys().any(|k| {
            !matches!(
                k.as_str(),
                "revision" | "restore_revision" | "active" | "_wpnonce"
            )
        }) {
            return Err(Fault::bad("Unexpected rollback field."));
        }
        let active =
            d.0.get("active")
                .and_then(Value::as_bool)
                .ok_or_else(|| Fault::bad("Confirm whether this package is active."))?;
        let next = d.required("restore_revision", 64)?;
        themes::checked_rollback(c.db, parts[0], d.required("revision", 64)?, next, active)?;
        return Ok(ok(
            json!({"stylesheet":parts[0],"revision":next.to_ascii_lowercase(),"active":active}),
        ));
    }
    if !r.read() {
        return Err(Fault::denied());
    }
    if kind == REVISIONS {
        return Ok(ok(r.q.project(themes::history(c.db, parts[0])?)?));
    }
    c.require(Role::Contributor)?;
    let admin = c.at_least(Role::Administrator);
    let statuses = if kind == "collection" {
        let status = r.q.list("status")?;
        if status.is_empty() && r.q.has("status")
            || status
                .iter()
                .any(|v| !matches!(v.as_str(), "active" | "inactive"))
        {
            return Err(Fault::bad("Invalid theme status."));
        }
        if !admin && status != ["active"] {
            return Err(Fault::denied());
        }
        status
    } else {
        Vec::new()
    };
    let mut items = themes::catalog_for(c.db, !admin || statuses == ["active"])?;
    if !admin {
        items.retain(|item| item["status"] == "active");
        for item in &mut items {
            if let Some(obj) = item.as_object_mut() {
                obj.remove("wpr_revision");
            }
        }
    }
    if let [slug] = parts {
        let item = items
            .into_iter()
            .find(|item| item["stylesheet"] == *slug)
            .ok_or_else(|| {
                if admin {
                    Fault::not_found()
                } else {
                    Fault::denied()
                }
            })?;
        return Ok(ok(r.q.project(item)?));
    }
    if !statuses.is_empty() {
        items.retain(|it| statuses.iter().any(|s| it["status"] == *s));
    }
    let total = HeaderValue::from_str(&items.len().to_string()).map_err(Fault::internal)?;
    let mut out = ok(r.q.project(Value::Array(items))?);
    out.headers_mut().insert("x-wp-total", total);
    out.headers_mut()
        .insert("x-wp-totalpages", HeaderValue::from_static("1"));
    Ok(out)
}
