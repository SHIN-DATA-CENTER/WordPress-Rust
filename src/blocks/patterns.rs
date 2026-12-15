//! Read-only local registry. No pattern directory request, package upload,
//! PHP interpretation or database write is involved in discovery.
use crate::{
    auth::Role,
    error::{Fault, Result},
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method},
    response::Response,
};
use serde_json::{Value, json};

struct Pattern {
    name: &'static str,
    title: &'static str,
    ja: &'static str,
    body: &'static str,
}
macro_rules! local {
    ($key:literal,$ja:literal) => {
        Pattern {
            name: concat!("core/query-", $key, "-posts"),
            title: include_str!(concat!(env!("OUT_DIR"), "/query-", $key, "-posts.txt")),
            ja: $ja,
            body: include_str!(concat!(env!("OUT_DIR"), "/query-", $key, "-posts.html")),
        }
    };
}
const QUERY: &[Pattern] = &[
    local!("standard", "標準"),
    local!("medium", "左に画像"),
    local!("small", "小さな画像とタイトル"),
    local!("grid", "グリッド"),
    local!("large-title", "大きなタイトル"),
    local!("offset", "オフセット"),
];
pub(super) fn source(name: &str) -> Option<&'static str> {
    QUERY.iter().find(|p| p.name == name).map(|p| p.body)
}

fn descriptor(kind: &str, help: bool) -> Value {
    let mut result = json!({"namespace":"wp/v2","methods":["GET"],"endpoints":[{"methods":["GET"],"args":{"context":{"type":"string","enum":["view","edit","embed"],"default":"view"}}}]});
    if help {
        let mut properties = json!({"name":{"type":"string","readonly":true},"description":{"type":"string","readonly":true}});
        let title = if kind == "categories" {
            properties["label"] = json!({"type":"string","readonly":true});
            "block-pattern-category"
        } else {
            for field in ["title", "content", "source"] {
                properties[field] = json!({"type":"string","readonly":true});
            }
            for field in [
                "categories",
                "block_types",
                "post_types",
                "template_types",
                "keywords",
            ] {
                properties[field] =
                    json!({"type":"array","items":{"type":"string"},"readonly":true});
            }
            properties["inserter"] = json!({"type":"boolean","readonly":true});
            "block-pattern"
        };
        result["schema"] = json!({"title":title,"type":"object","properties":properties});
    }
    result
}
pub(crate) fn register(help: bool, routes: &mut Value) {
    for kind in ["patterns", "categories"] {
        routes[format!("/wp/v2/block-patterns/{kind}")] = descriptor(kind, help);
    }
}
pub(crate) fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    let [kind @ ("categories" | "patterns")] = parts else {
        return Err(Fault::not_found());
    };
    if r.method == Method::OPTIONS {
        let mut result = ok(descriptor(kind, true));
        if c.at_least(Role::Contributor) {
            result
                .headers_mut()
                .insert("allow", HeaderValue::from_static("GET"));
        }
        return Ok(result);
    }
    if !r.read() {
        return Err(Fault::not_found());
    }
    c.require(Role::Contributor)?;
    r.q.only("context", &["view", "edit", "embed"], "view")?;
    let ja = c.clock.japanese;
    let entries = if *kind == "categories" {
        json!([{"name":"query","label":if ja{"投稿"}else{"Posts"},"description":if ja{"最新の投稿を一覧やグリッドで表示します。"}else{"Display recent posts in a list or grid."}}])
    } else {
        Value::Array(QUERY.iter().map(|p|json!({
            "name":p.name,"title":if ja{p.ja}else{p.title},"content":p.body,
            "source":"core","categories":["query"],"block_types":["core/query"],
            "keywords":[],"post_types":[],"template_types":[],"inserter":true,"description":""
        })).collect())
    };
    Ok(ok(r.q.project(entries)?))
}
