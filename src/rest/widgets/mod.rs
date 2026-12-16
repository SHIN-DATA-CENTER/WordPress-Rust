//! One block-only sidebar and a private inactive tray. Native wp_block
//! pattern selection is independent: this handler never edits a pattern,
//! runs plugin code, or accepts serialized PHP widget settings.
mod contract;
mod state;

use crate::{
    auth::Role,
    db,
    error::{Fault, Result},
    web::{Ctx, Http, created, ok},
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use contract::Route::{self, *};
use serde::Deserialize;
use serde_json::{Value, json};
use state::Store;

pub(crate) use contract::{ROOTS, handles, register};

const ACTIVE: &str = "sidebar-1";
const INACTIVE: &str = "wp_inactive_widgets";

fn number(id: &str) -> Option<i64> {
    let raw = id.strip_prefix("block-")?;
    if raw.starts_with('0') || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}
fn area(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|v| matches!(*v, ACTIVE | INACTIVE))
        .ok_or_else(|| Fault::bad("Use sidebar-1 or wp_inactive_widgets."))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Instance {
    raw: Raw,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    content: String,
}

fn body(r: &Http) -> Result<Option<String>> {
    if r.body.has("form_data") || r.body.has("encoded") || r.body.has("hash") {
        return Err(Fault::bad(
            "Legacy forms and encoded widget data are not supported.",
        ));
    }
    if let Some(base) = r.body.0.get("id_base")
        && base != "block"
    {
        return Err(Fault::bad("Only block widgets can be saved."));
    }
    r.body
        .0
        .get("instance")
        .map(|data| {
            serde_json::from_value::<Instance>(data.clone())
                .map(|i| i.raw.content)
                .map_err(|_| Fault::bad("Use instance.raw.content without encoded widget data."))
        })
        .transpose()
}

pub(crate) fn markup(c: &Ctx) -> Result<String> {
    Store::content(c)
}

fn get(c: &Ctx, r: &Http, route: Route, key: &str) -> Result<Response> {
    let context = r.q.only("context", &["view", "edit", "embed"], "view")?;
    let edit = context == "edit";
    let root = format!("{}/wp-json/wp/v2/widget-types", c.base);
    let kind = json!({"id":"block","name":"Block","description":"Standalone block content.","is_multi":true,"classname":"widget_block",
        "_links":{"self":[{"href":format!("{root}/block")}],"collection":[{"href":root}]}});
    let state = Store::load(c)?;
    let result = match route {
        Types => json!([kind]),
        Type => kind,
        Areas => json!([state.area(c, ACTIVE), state.area(c, INACTIVE)]),
        Area => state.area(c, key),
        Widget => state.detail(c, number(key).ok_or_else(Fault::not_found)?, edit)?,
        WidgetList => {
            let filter = r.q.0.get("sidebar").map(area).transpose()?;
            let mut items = Vec::new();
            for zone in [ACTIVE, INACTIVE] {
                if filter.is_some_and(|f| f != zone) {
                    continue;
                }
                for id in state.ids(zone) {
                    items.push(state.detail(c, *id, edit)?);
                }
            }
            Value::Array(items)
        }
    };
    Ok(ok(r.q.project(result)?))
}

fn revision(r: &Http, current: i64) -> Result<()> {
    for value in [&r.body, &r.q] {
        if value.number("wpr_version", current)? != current {
            return Err(Fault::conflict(
                "The widget list changed. Refresh before editing.",
            ));
        }
    }
    Ok(())
}

fn change(c: &Ctx, r: &Http, route: Route, key: &str) -> Result<Response> {
    db::atomic(c.db, || {
        let old = Store::load(c)?;
        revision(r, old.version)?;
        let mut state = old.clone();
        if route == Area {
            let items = r
                .body
                .0
                .get("widgets")
                .ok_or_else(|| Fault::bad("An ordered list of widgets is required."))?;
            state.reorder(key, items)?;
            state.persist(c, &old)?;
            return Ok(ok(r.q.project(state.area(c, key))?));
        }
        let id = if route == WidgetList {
            let text = body(r)?.ok_or_else(|| Fault::bad("Provide instance.raw.content."))?;
            if r.body.has("id") || !r.body.has("id_base") {
                return Err(Fault::bad("Use id_base=block without an existing ID."));
            }
            let zone = r
                .body
                .0
                .get("sidebar")
                .map(area)
                .transpose()?
                .ok_or_else(|| Fault::bad("A sidebar is required."))?;
            state.add(zone, &text)?
        } else {
            let id = number(key).ok_or_else(Fault::not_found)?;
            if r.is_delete() {
                if r.q.flag("force", false)? {
                    let previous = old.detail(c, id, true)?;
                    state.delete(id)?;
                    state.persist(c, &old)?;
                    return Ok(ok(r.q.project(
                        json!({"deleted":true,"previous":previous,"wpr_version":state.version}),
                    )?));
                }
                state.edit(id, Some(INACTIVE), None)?;
            } else {
                let text = body(r)?;
                let zone = r.body.0.get("sidebar").map(area).transpose()?;
                if text.is_none() && zone.is_none() {
                    return Err(Fault::bad("Provide instance.raw.content or a sidebar."));
                }
                state.edit(id, zone, text.as_deref())?;
            }
            id
        };
        state.persist(c, &old)?;
        let output = r.q.project(state.detail(c, id, true)?)?;
        if route == WidgetList {
            let mut response = created(output);
            response.headers_mut().insert(
                header::LOCATION,
                HeaderValue::from_str(&format!("{}/wp-json/wp/v2/widgets/block-{id}", c.base))
                    .map_err(Fault::internal)?,
            );
            Ok(response)
        } else {
            Ok(ok(output))
        }
    })
}

pub(super) fn route(c: &Ctx, r: &Http, ep: &str, path: &[&str]) -> Result<Response> {
    c.require(Role::Administrator)?;
    let Some(route) = Route::parse(ep, path) else {
        return if r.method == Method::OPTIONS {
            Ok(ok(json!([])))
        } else {
            Err(Fault::not_found())
        };
    };
    let id = path.first().copied().unwrap_or_default();
    let mut response = if r.method == Method::OPTIONS {
        ok(r.q.project(route.describe(c, true))?)
    } else if r.read() {
        get(c, r, route, id)?
    } else if route.methods().contains(&r.method.as_str()) {
        change(c, r, route, id)?
    } else {
        return Err(Fault::not_found());
    };
    response.headers_mut().insert(
        header::ALLOW,
        HeaderValue::from_str(&route.methods().join(", ")).map_err(Fault::internal)?,
    );
    Ok(response)
}
