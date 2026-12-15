//! Native extensions to the comments controller. Optimistic comparison is
//! optional on ordinary WP writes, mandatory on the atomic moderation route.
use super::{Comment, get};
use crate::{
    auth::{self, Role},
    data::Data,
    db,
    error::{Fault, Result},
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const MAX_ITEMS: usize = 20;
pub(crate) fn token(item: &Comment) -> String {
    // Exact state comparison, not authentication. Never hash author email or URL.
    auth::digest(
        &json!([
            item.id,
            item.post,
            item.parent,
            item.user,
            item.kind,
            item.name,
            item.content,
            item.date,
            item.status
        ])
        .to_string(),
    )
}
fn compare(item: &Comment, revision: &str) -> Result<()> {
    if revision.len() != 64 || !revision.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(Fault::bad("Expected a comment version."));
    }
    if !auth::matches(&token(item), revision) {
        return Err(Fault::conflict(
            "This comment has changed. Reload before continuing.",
        ));
    }
    Ok(())
}
pub(super) fn check(data: &Data, key: &str, item: &Comment) -> Result<()> {
    if let Some(value) = data.0.get(key) {
        compare(item, value.as_str().unwrap_or_default())?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    id: i64,
    version: String,
}

pub(crate) fn describe() -> Value {
    json!({"namespace":"wp/v2","methods":["POST"],"endpoints":[{"methods":["POST"],"args":{
        "status":{"type":"string","enum":["approved","hold","spam","trash"],"required":true},
        "items":{"type":"array","minItems":1,"maxItems":MAX_ITEMS,"required":true,"items":{
            "type":"object","additionalProperties":false,"required":["id","version"],
            "properties":{"id":{"type":"integer","minimum":1},"version":{"type":"string","pattern":"^[a-f0-9]{64}$"}}
        }}
    }}]})
}

pub(crate) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    if r.method == Method::OPTIONS && !c.at_least(Role::Editor) {
        return Ok(ok(json!([])));
    }
    c.require(Role::Editor)?;
    let mut response = match r.method {
        Method::OPTIONS => ok(r.q.project(describe())?),
        Method::POST => moderate(c, &r.body)?,
        _ => return Err(Fault::not_found()),
    };
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST"));
    Ok(response)
}

fn moderate(c: &Ctx, body: &Data) -> Result<Response> {
    if body
        .0
        .keys()
        .any(|k| !matches!(k.as_str(), "items" | "status" | "_wpnonce"))
    {
        return Err(Fault::bad("Use items and status only."));
    }
    let target = body
        .0
        .get("status")
        .and_then(Value::as_str)
        .filter(|value| matches!(*value, "approved" | "hold" | "spam" | "trash"))
        .ok_or_else(|| Fault::bad("Expected a moderation status."))?;
    let raw = body
        .0
        .get("items")
        .and_then(Value::as_array)
        .filter(|items| (1..=MAX_ITEMS).contains(&items.len()))
        .ok_or_else(|| Fault::bad("Select between one and twenty comments."))?;
    let mut ids = BTreeSet::new();
    let mut batch = vec![];
    for value in raw {
        let item = Change::deserialize(value)
            .map_err(|_| Fault::bad("Expected comment ID and version."))?;
        if item.id <= 0 || !ids.insert(item.id) {
            return Err(Fault::bad("Use distinct positive comment IDs."));
        }
        batch.push(item);
    }
    db::atomic(c.db, || {
        let mut changed = vec![];
        for item in batch {
            let prior = get(c.db, item.id)?;
            compare(&prior, &item.version)?;
            if prior.status != target {
                changed.push(item.id);
            }
        }
        // All entries were matched via the discussion-only join. The write
        // transaction prevents an intervening moderation or deletion.
        for id in &changed {
            if c.db.execute(
                "UPDATE wp_comments SET comment_approved=? WHERE comment_ID=?",
                rusqlite::params![target, id],
            )? != 1
            {
                return Err(Fault::conflict(
                    "The comments changed. Reload before continuing.",
                ));
            }
        }
        Ok(ok(
            json!({"status":target,"updated":changed,"unchanged":ids.len()-changed.len()}),
        ))
    })
}
