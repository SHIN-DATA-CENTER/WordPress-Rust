//! Public route descriptions are not authorization for an editor preview.
use crate::{
    auth::Role,
    blocks,
    error::{Fault, Result},
    posts,
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq)]
enum Route {
    Types,
    Namespace,
    Type,
    Render,
}
const PATHS: [(&str, Route); 4] = [
    ("/wp/v2/block-types", Route::Types),
    (
        "/wp/v2/block-types/(?P<namespace>[a-zA-Z0-9_-]+)",
        Route::Namespace,
    ),
    (
        "/wp/v2/block-types/(?P<namespace>[a-zA-Z0-9_-]+)/(?P<name>[a-zA-Z0-9_-]+)",
        Route::Type,
    ),
    (
        "/wp/v2/block-renderer/(?P<name>[a-z0-9-]+/[a-z0-9-]+)",
        Route::Render,
    ),
];
fn schema(render: bool) -> Value {
    if render {
        return json!({"$schema":"http://json-schema.org/schema#","title":"rendered-block",
        "type":"object","properties":{"rendered":{"type":"string","required":true,"context":["edit"]}}});
    }
    let mut fields = json!({});
    for (kind, names) in [
        ("string", "name title description textdomain wpr_post_type"),
        ("integer", "api_version"),
        ("boolean", "is_dynamic"),
        ("array", "keywords uses_context styles variations"),
        ("object", "attributes supports provides_context selectors"),
    ] {
        for name in names.split_whitespace() {
            fields[name] = json!({"type":kind,"readonly":true,"context":["view","edit"]});
        }
    }
    for (field, types) in [
        ("category", json!(["string", "null"])),
        ("icon", json!(["string", "object", "null"])),
        ("parent", json!(["array", "null"])),
        ("ancestor", json!(["array", "null"])),
        ("allowed_blocks", json!(["array", "null"])),
        ("example", json!(["object", "null"])),
    ] {
        fields[field] = json!({"type":types,"readonly":true,"context":["view","edit"]});
    }
    json!({"$schema":"http://json-schema.org/schema#","title":"block-type","type":"object","properties":fields})
}
fn descriptor(route: Route, help: bool) -> Value {
    let render = route == Route::Render;
    let methods = if render {
        json!(["GET", "POST"])
    } else {
        json!(["GET"])
    };
    let mut args = json!({"context":{"type":"string","enum":["view","edit"],"default":"view"}});
    if matches!(route, Route::Namespace | Route::Type) {
        args["namespace"] = json!({"type":"string","required":true});
    }
    if matches!(route, Route::Type | Route::Render) {
        args["name"] = json!({"type":"string","required":true});
    }
    if render {
        args["attributes"] = json!({"type":"object","default":{}});
        args["post_id"] = json!({"type":"integer","minimum":0});
    }
    let mut data = json!({"namespace":"wp/v2","methods":methods,"endpoints":[{"methods":methods,"args":args}]});
    if help {
        data["schema"] = schema(render);
    }
    data
}
pub(super) fn register(help: bool, routes: &mut Value) {
    for (path, kind) in PATHS {
        routes[path] = descriptor(kind, help);
    }
}

fn identify(endpoint: &str, parts: &[&str]) -> Option<Route> {
    let valid = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    };
    match (endpoint, parts) {
        ("block-types", []) => Some(Route::Types),
        ("block-types", [ns]) if valid(ns) => Some(Route::Namespace),
        ("block-types", [ns, name]) if valid(ns) && valid(name) => Some(Route::Type),
        ("block-renderer", [ns, name])
            if [ns, name].iter().all(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            }) =>
        {
            Some(Route::Render)
        }
        _ => None,
    }
}

fn permission(c: &Ctx, r: &Http, route: Route, parts: &[&str]) -> Result<bool> {
    if !c.at_least(Role::Contributor) {
        return Ok(false);
    }
    let [ns, name] = parts else {
        return Ok(route == Route::Types
            || parts == ["core"]
            || !c.registry.block_types(parts.first().copied()).is_empty());
    };
    let key = format!("{ns}/{name}");
    let extension = c.registry.block(&key);
    let known = if *ns == "core" {
        blocks::registered(&key, name, route == Route::Render)
    } else {
        extension.is_some()
    };
    if !known || route != Route::Render {
        return Ok(known);
    }
    let id = r.q.number("post_id", 0)?;
    if id <= 0 {
        return Ok(id == 0 && extension.is_none());
    }
    let post = match posts::by_id(c.db, id) {
        Ok(post) => post,
        Err(e) if e.0 == StatusCode::NOT_FOUND => return Ok(false),
        Err(e) => return Err(e),
    };
    Ok(post.editable(c.actor()?)
        && extension.is_none_or(|meta| {
            meta["wpr_post_type"] == post.kind && post.visible(c) && post.unlocked(c)
        }))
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
    let render = route == Route::Render;
    let mut response = if options {
        ok(r.q.project(descriptor(route, true))?)
    } else {
        if !(r.read() || render && r.method == Method::POST) {
            return Err(Fault::not_found());
        }
        c.require(Role::Contributor)?;
        r.q.only("context", &["view", "edit"], "view")?;
        r.body.only("context", &["view", "edit"], "view")?;
        if render && r.body.number("post_id", r.q.number("post_id", 0)?)? < 0 {
            return Err(Fault::bad("Expected a non-negative post ID."));
        }
        blocks::route(c, r, ep, parts)?
    };
    if !options || permission(c, r, route, parts)? {
        response.headers_mut().insert(
            header::ALLOW,
            HeaderValue::from_static(if render { "GET, POST" } else { "GET" }),
        );
    }
    Ok(response)
}
