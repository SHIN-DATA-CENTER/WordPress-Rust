//! Publish only supported operations and parameters for the core and active
//! native term collections. The shape of a resource is not permission to edit it.
use crate::{
    auth::Role,
    data::positive,
    error::{Fault, Result},
    terms,
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};

pub(super) fn taxonomy<'a>(c: &Ctx, ep: &'a str) -> Option<&'a str> {
    match ep {
        "categories" => Some("category"),
        "tags" => Some("post_tag"),
        _ => c.registry.taxonomies.contains_key(ep).then_some(ep),
    }
}
fn schema(tax: &str, hierarchical: bool) -> Value {
    let all = ["view", "embed", "edit"];
    let regular = ["view", "edit"];
    let mut fields = json!({
        "id":{"type":"integer","readonly":true,"context":all},
        "count":{"type":"integer","readonly":true,"context":regular},
        "description":{"type":"string","context":regular},
        "link":{"type":"string","format":"uri","readonly":true,"context":all},
        "name":{"type":"string","context":all,"maxLength":200},
        "slug":{"type":"string","context":all},
        "taxonomy":{"type":"string","readonly":true,"context":all,"enum":[tax]},
        "meta":{"type":"object","readonly":true,"context":regular,"properties":{}}
    });
    if hierarchical {
        fields["parent"] = json!({"type":"integer","minimum":0,"context":regular});
    }
    json!({"$schema":"http://json-schema.org/draft-04/schema#","title":tax,"type":"object","properties":fields})
}
fn describe(c: &Ctx, tax: &str, item: bool, help: bool) -> Value {
    let hierarchical = c.registry.hierarchical(tax);
    let batch = matches!(tax, "category" | "post_tag");
    let mut read =
        json!({"context":{"type":"string","enum":["view","embed","edit"],"default":"view"}});
    if !item {
        let filters = json!({
            "page":{"type":"integer","minimum":1,"maximum":1000000,"default":1},
            "per_page":{"type":"integer","minimum":1,"maximum":100,"default":10},
            "offset":{"type":"integer","minimum":0,"maximum":100000000},
            "search":{"type":"string"},
            "include":{"type":"array","items":{"type":"integer"},"default":[]},
            "exclude":{"type":"array","items":{"type":"integer"},"default":[]},
            "slug":{"type":"array","items":{"type":"string"}},
            "post":{"type":"integer","minimum":0},
            "hide_empty":{"type":"boolean","default":false},
            "order":{"type":"string","enum":["asc","desc"],"default":"asc"},
            "orderby":{"type":"string","enum":["id","include","name","slug","include_slugs","term_group","description","count"],"default":"name"}
        });
        read.as_object_mut()
            .unwrap()
            .extend(filters.as_object().unwrap().clone());
        if hierarchical {
            read["parent"] = json!({"type":"integer","minimum":0});
        }
    }
    let mut write = json!({
        "name":{"type":"string","required":!item,"maxLength":200},
        "slug":{"type":"string"},"description":{"type":"string"}
    });
    if hierarchical {
        write["parent"] = json!({"type":"integer","minimum":0});
    }
    let writes = if item {
        vec!["POST", "PUT", "PATCH"]
    } else {
        vec!["POST"]
    };
    let mut endpoints = vec![
        json!({"methods":["GET"],"args":read}),
        json!({"methods":writes,"args":write}),
    ];
    if item {
        endpoints.push(
            json!({"methods":["DELETE"],"args":{"force":{"type":"boolean","required":true}}}),
        );
    }
    if batch {
        for endpoint in &mut endpoints[1..] {
            endpoint["allow_batch"] = json!({"v1":true});
        }
    }
    let mut result = json!({"namespace":"wp/v2","methods":methods(item),"endpoints":endpoints});
    if !item {
        result["_links"] =
            json!({"self":[{"href":format!("{}/wp-json/wp/v2/{}",c.base,terms::route_name(tax))}]});
    }
    if help {
        result["schema"] = schema(tax, hierarchical)
    }
    result
}
fn methods(item: bool) -> &'static [&'static str] {
    if item {
        &["GET", "POST", "PUT", "PATCH", "DELETE"]
    } else {
        &["GET", "POST"]
    }
}
pub(super) fn register(c: &Ctx, tax: &str, help: bool, routes: &mut Value) {
    let base = format!("/wp/v2/{}", terms::route_name(tax));
    routes[&base] = describe(c, tax, false, help);
    routes[format!(r"{base}/(?P<id>[\d]+)")] = describe(c, tax, true, help);
}

fn permitted(c: &Ctx, r: &Http, tax: &str, id: Option<i64>) -> Result<Option<&'static str>> {
    if let Some(value) = id {
        match terms::get(c.db, tax, value) {
            Ok(_) => (),
            Err(e) if e.0 == StatusCode::NOT_FOUND => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    if !c.at_least(Role::Editor) {
        return Ok((r.q.text("context", "view") != "edit").then_some("GET"));
    }
    if let Some(id) = id {
        if tax == "category" && positive(&c.opt("default_category", "1")?)? == id {
            return Ok(Some("GET, POST, PUT, PATCH"));
        }
        return Ok(Some("GET, POST, PUT, PATCH, DELETE"));
    }
    Ok(Some("GET, POST"))
}

pub(super) fn route(c: &Ctx, r: &Http, tax: &str, parts: &[&str]) -> Result<Response> {
    let options = r.method == Method::OPTIONS;
    let id = match parts {
        [] => None,
        [id] if id.bytes().all(|v| v.is_ascii_digit()) && positive(id).is_ok() => {
            Some(positive(id)?)
        }
        _ if options => return Ok(ok(json!([]))),
        _ => return Err(Fault::not_found()),
    };
    let item = id.is_some();
    let mut response = if options {
        ok(r.q.project(describe(c, tax, item, true))?)
    } else {
        let method = if r.method == Method::HEAD {
            "GET"
        } else {
            r.method.as_str()
        };
        if !methods(item).contains(&method) {
            return Err(Fault::not_found());
        }
        terms::route(c, r, tax, parts)?
    };
    if let Some(allow) = permitted(c, r, tax, id)? {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static(allow));
    }
    Ok(response)
}
