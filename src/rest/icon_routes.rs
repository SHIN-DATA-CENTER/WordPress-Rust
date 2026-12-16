//! Read-only WP_REST_Icons_Controller / WP_REST_Icon_Collections_Controller.
//! Registration is independent of permission; only a public collection may be read.
use super::{Ctx, Fault, HeaderValue, Http, Response, Result, Role, Value, json, ok};
use crate::{data::Page, icons};
use axum::http::{Method, StatusCode, header};

#[derive(Clone, Copy, PartialEq)]
enum Route {
    Icons,
    Scoped,
    Icon,
    Collections,
    Collection,
}
use Route::*;

const PATHS: [(&str, Route); 5] = [
    ("/wp/v2/icons", Icons),
    (
        "/wp/v2/icons/(?P<collection>[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?)",
        Scoped,
    ),
    (
        "/wp/v2/icons/(?P<name>[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?/[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?)",
        Icon,
    ),
    ("/wp/v2/icon-collections", Collections),
    (
        "/wp/v2/icon-collections/(?P<slug>[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?)",
        Collection,
    ),
];

fn slug(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['-', '_'])
        && !s.ends_with(['-', '_'])
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
fn identify(ep: &str, parts: &[&str]) -> Option<Route> {
    if !parts.iter().all(|p| slug(p)) {
        return None;
    }
    match (ep, parts) {
        ("icons", []) => Some(Icons),
        ("icons", [_]) => Some(Scoped),
        ("icons", [_, _]) => Some(Icon),
        ("icon-collections", []) => Some(Collections),
        ("icon-collections", [_]) => Some(Collection),
        _ => None,
    }
}

fn descriptor(route: Route, help: bool) -> Value {
    let mut args =
        json!({"context":{"type":"string","enum":["view","edit","embed"],"default":"view"}});
    if matches!(route, Icons | Scoped | Collections) {
        args["search"] = json!({"type":"string"});
        args["page"] = json!({"type":"integer","minimum":1,"default":1});
        args["per_page"] = json!({"type":"integer","minimum":1,"maximum":100,"default":10});
    }
    match route {
        Icon => args["name"] = json!({"type":"string","required":true}),
        Icons | Scoped => {
            args["collection"] = json!({"type":"string","required":route==Scoped,"pattern":"^[a-z0-9]([a-z0-9_-]*[a-z0-9])?$"})
        }
        Collection => args["slug"] = json!({"type":"string","required":true}),
        Collections => {}
    }
    let mut data = json!({"namespace":"wp/v2","methods":["GET"],"endpoints":[{"methods":["GET"],"args":args}]});
    if help {
        let collection = matches!(route, Collections | Collection);
        let (title, keys) = if collection {
            ("icon-collection", "slug label description")
        } else {
            ("icon", "name label content collection")
        };
        let mut schema = json!({"$schema":"http://json-schema.org/draft-04/schema#","title":title,"type":"object","properties":{}});
        for key in keys.split_whitespace() {
            schema["properties"][key] =
                json!({"type":"string","readonly":true,"context":["view","edit","embed"]});
        }
        if !collection {
            schema["properties"]["keywords"] = json!({"type":"array","items":{"type":"string"},"readonly":true,"context":["view","edit","embed"]});
        }
        data["schema"] = schema;
    }
    data
}

pub(super) fn register(help: bool, routes: &mut Value) {
    for (path, route) in PATHS {
        routes[path] = descriptor(route, help);
    }
}

fn collection() -> Value {
    json!({"slug":"core","label":"WordPress","description":"Default icon collection."})
}

fn missing_collection() -> Fault {
    Fault(
        StatusCode::NOT_FOUND,
        "rest_icon_collection_not_found",
        "Icon collection not found.".into(),
    )
}

fn available(route: Route, parts: &[&str]) -> bool {
    match route {
        Collections | Icons => true,
        Collection | Scoped => parts[0] == "core",
        Icon => icons::find(&parts.join("/")).is_some(),
    }
}

fn read(r: &Http, route: Route, parts: &[&str]) -> Result<Value> {
    r.q.only("context", &["view", "edit", "embed"], "view")?;
    // 7.2 inherits page/per_page validation but returns the full registered list.
    if matches!(route, Collections | Icons | Scoped) {
        Page::new(&r.q)?;
    }
    match route {
        Collections => Ok(Value::Array(vec![collection()])),
        Collection if available(route, parts) => Ok(collection()),
        Collection => Err(missing_collection()),
        Icon => icons::find(&parts.join("/")).cloned().ok_or_else(|| {
            Fault(
                StatusCode::NOT_FOUND,
                "rest_icon_not_found",
                "Icon not found.".into(),
            )
        }),
        Icons | Scoped => {
            let collection =
                r.q.text("collection", parts.first().copied().unwrap_or("core"));
            if !slug(collection) {
                return Err(Fault::bad("Invalid icon collection."));
            }
            if collection != "core" || !available(route, parts) {
                return Err(missing_collection());
            }
            let text = r.q.text("search", "");
            if text.len() > 500 {
                return Err(Fault::bad("Search query too long."));
            }
            let text = text.to_ascii_lowercase();
            let matches = |v: &Value| {
                v.as_str()
                    .is_some_and(|s| s.to_ascii_lowercase().contains(&text))
            };
            let list = icons::PUBLIC
                .iter()
                .filter(|icon| {
                    text.is_empty()
                        || text == "0"
                        || matches(&icon["name"])
                        || matches(&icon["label"])
                        || icon["keywords"]
                            .as_array()
                            .is_some_and(|words| words.iter().any(matches))
                })
                .cloned()
                .collect();
            Ok(Value::Array(list))
        }
    }
}

pub(super) fn route(c: &Ctx, r: &Http, ep: &str, parts: &[&str]) -> Result<Response> {
    let options = r.method == Method::OPTIONS;
    let Some(route) = identify(ep, parts) else {
        return if options {
            Ok(ok(json!([])))
        } else {
            Err(Fault::not_found())
        };
    };
    let can_read = c.at_least(Role::Contributor);
    let data = if options {
        descriptor(route, true)
    } else {
        if !r.read() {
            return Err(Fault::not_found());
        }
        if !can_read {
            let status = if c.user.is_none() {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::FORBIDDEN
            };
            return Err(Fault(
                status,
                "rest_cannot_view",
                "Editing permission is required to view the icon library.".into(),
            ));
        }
        read(r, route, parts)?
    };
    let mut response = ok(r.q.project(data)?);
    if can_read && (!options || available(route, parts)) {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
    }
    Ok(response)
}
