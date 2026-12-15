//! Comments deliberately have different capabilities from posts. Separate
//! route support from actor-specific Allow and the controller's row checks.
use crate::{
    auth::Role,
    comments,
    data::Data,
    error::{Fault, Result},
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use serde_json::{Value, json};

const ITEM: &[&[&str]] = &[&["GET"], &["POST", "PUT", "PATCH"], &["DELETE"]];
const COLLECTION: &[&[&str]] = &[&["GET"], &["POST"]];
fn methods(item: bool) -> &'static [&'static [&'static str]] {
    if item { ITEM } else { COLLECTION }
}

fn args(item: bool, method: &str) -> Value {
    let mut value = json!({});
    if item {
        value["id"] = json!({"type":"integer","minimum":1,"required":true});
    }
    let state = json!({"type":"string","pattern":"^[a-f0-9]{64}$"});
    if item && method != "GET" {
        value["version"] = state.clone();
    }
    match method {
        "GET" => {
            value["context"] =
                json!({"type":"string","enum":["view","edit","embed"],"default":"view"});
            if !item {
                for key in [
                    "post",
                    "author",
                    "author_exclude",
                    "include",
                    "exclude",
                    "parent",
                    "parent_exclude",
                ] {
                    let min = if key.starts_with("parent") { 0 } else { 1 };
                    value[key] = json!({"type":"array","items":{"type":"integer","minimum":min},"maxItems":100});
                }
                value["page"] = json!({"type":"integer","minimum":1,"default":1});
                value["per_page"] =
                    json!({"type":"integer","minimum":1,"maximum":100,"default":10});
                value["offset"] = json!({"type":"integer","minimum":0});
                value["search"] = json!({"type":"string"});
                value["order"] = json!({"type":"string","enum":["asc","desc"],"default":"desc"});
                value["orderby"] = json!({"type":"string","enum":["date","date_gmt","id","include","post","parent","type"],"default":"date_gmt"});
                for key in ["before", "after"] {
                    value[key] = json!({"type":"string","format":"date-time"});
                }
                value["author_email"] = json!({"type":"string","format":"email"});
                value["status"] = json!({"type":"array","items":{"type":"string","enum":["approve","approved","hold","unapproved","trash","spam","all"]},"default":["approve"]});
                value["type"] = json!({"type":"string","enum":["comment","pingback","trackback"]});
            }
        }
        "DELETE" => value["force"] = json!({"type":"boolean","default":false}),
        _ => {
            value["content"] = json!({"type":"string","required":!item});
            value["status"] = json!({"type":"string","enum":["approve","approved","hold","unapproved","trash","spam"]});
            for key in ["date", "date_gmt"] {
                value[key] = json!({"type":"string","format":"date-time"});
            }
            if !item {
                value["post"] = json!({"type":"integer","minimum":1,"required":true});
                value["parent"] = json!({"type":"integer","minimum":0,"default":0});
                value["parent_version"] = state;
                value["type"] = json!({"type":"string","enum":["comment"]});
            }
        }
    }
    value
}

fn schema() -> Value {
    let all = ["view", "edit", "embed"];
    let regular = ["view", "edit"];
    let mut properties = json!({
        "id":{"type":"integer","readonly":true,"context":all},
        "author":{"type":"integer","readonly":true,"context":all},
        "author_name":{"type":"string","readonly":true,"context":all},
        "author_url":{"type":"string","readonly":true,"context":all},
        "author_email":{"type":"string","format":"email","readonly":true,"context":["edit"]},
        "version":{"type":"string","readonly":true,"context":["edit"]},
        "can_reply":{"type":"boolean","readonly":true,"context":["edit"]},
        "date":{"type":"string","format":"date-time","context":all},
        "date_gmt":{"type":"string","format":"date-time","context":regular},
        "post":{"type":"integer","context":regular},
        "parent":{"type":"integer","context":all},
        "link":{"type":"string","format":"uri","readonly":true,"context":all},
        "type":{"type":"string","readonly":true,"context":all},
        "status":{"type":"string","context":regular},
        "meta":{"type":"object","readonly":true,"context":regular}
    });
    properties["content"] = json!({"type":"object","context":all,"properties":{
        "raw":{"type":"string","context":["edit"]},
        "rendered":{"type":"string","context":all,"readonly":true}
    }});
    json!({"$schema":"http://json-schema.org/draft-04/schema#","title":"comment","type":"object","properties":properties})
}
fn resource(c: &Ctx, item: bool, help: bool) -> Value {
    let groups = methods(item);
    let mut description = json!({
        "namespace":"wp/v2",
        "methods":groups.iter().flat_map(|g|g.iter().copied()).collect::<Vec<_>>(),
        "endpoints":groups.iter().map(|g|json!({"methods":g,"args":args(item,g[0])})).collect::<Vec<_>>()
    });
    if !item {
        description["_links"] =
            json!({"self":[{"href":format!("{}/wp-json/wp/v2/comments",c.base)}]});
    }
    if help {
        description["schema"] = schema();
    }
    description
}
pub(super) fn register(c: &Ctx, help: bool, routes: &mut Value) {
    routes["/wp/v2/comments"] = resource(c, false, help);
    if c.at_least(Role::Editor) {
        routes["/wp/v2/comments/moderate"] = comments::moderation::describe();
    }
    routes[r"/wp/v2/comments/(?P<id>[\d]+)"] = resource(c, true, help);
}

fn readable_collection(c: &Ctx, q: &Data) -> bool {
    if c.at_least(Role::Editor) {
        return true;
    }
    if q.text("context", "view") == "edit"
        || q.has("author_email")
        || q.list("status").map_or(true, |values| {
            values
                .iter()
                .any(|s| !matches!(s.as_str(), "approve" | "approved"))
        })
    {
        return false;
    }
    c.at_least(Role::Contributor)
        || (q.text("type", "comment") == "comment"
            && ["author", "author_exclude"]
                .iter()
                .all(|key| q.list(key).is_ok_and(|items| items.is_empty())))
}
fn allow(c: &Ctx, r: &Http, id: Option<&str>) -> Result<&'static str> {
    if let Some(item) = id {
        if r.method == Method::OPTIONS {
            let Some(id) = item.parse::<i64>().ok().filter(|v| *v > 0) else {
                return Ok("");
            };
            if !comments::can_read(c, id)? {
                return Ok("");
            }
        }
        // Other successful requests already passed the item checks;
        // do not run a fallible query after committing a write.
        if c.at_least(Role::Editor) {
            return Ok("GET, POST, PUT, PATCH, DELETE");
        }
        if r.q.text("context", "view") == "edit" {
            return Ok("");
        }
        return Ok("GET");
    }
    Ok(match (readable_collection(c, &r.q), c.user.is_some()) {
        (true, true) => "GET, POST",
        (true, false) => "GET",
        (false, true) => "POST",
        (false, false) => "",
    })
}

pub(super) fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    if parts == ["moderate"] {
        return comments::moderation::route(c, r);
    }
    let options = r.method == Method::OPTIONS;
    let id = match parts {
        [] => None,
        [id] if !id.is_empty() && id.bytes().all(|v| v.is_ascii_digit()) => Some(*id),
        _ if options => return Ok(ok(json!([]))),
        _ => return Err(Fault::not_found()),
    };
    let item = id.is_some();
    let mut response = if options {
        ok(r.q.project(resource(c, item, true))?)
    } else {
        let method = if r.method == Method::HEAD {
            "GET"
        } else {
            r.method.as_str()
        };
        if !methods(item).iter().any(|g| g.contains(&method)) {
            return Err(Fault::not_found());
        }
        comments::route(c, r, parts)?
    };
    let allowed = allow(c, r, id)?;
    if !allowed.is_empty() {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static(allowed));
    }
    Ok(response)
}
