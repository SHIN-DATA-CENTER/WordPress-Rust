//! Public search handlers for posts/pages, terms and used post formats.
use super::{Selection, embedded};
use crate::{
    data::{Data, Page},
    error::{Fault, Result},
    posts, terms,
    web::{Ctx, Http, collection, paged},
};
use axum::response::Response;
use serde_json::{Value, json};

fn hit(c: &Ctx, kind: &str, subtype: &str, id: i64, title: &str, url: &str) -> Value {
    let api = format!("{}/wp-json/wp/v2", c.base);
    let (endpoint, about) = if kind == "term" {
        (terms::route_name(subtype), "taxonomies")
    } else {
        (posts::endpoint(subtype), "types")
    };
    json!({"id":id,"title":title,"url":url,"type":kind,"subtype":subtype,
        "_links":{"self":[{"href":format!("{api}/{endpoint}/{id}"),"embeddable":true}],
        "about":[{"href":format!("{api}/{about}/{subtype}")}],
        "collection":[{"href":format!("{api}/search")}]}})
}

fn subtypes(q: &Data, allowed: Vec<String>) -> Result<Vec<String>> {
    let requested = q.list("subtype")?;
    if requested.iter().any(|t| t != "any" && !allowed.contains(t)) {
        return Err(Fault::bad("Unknown search subtype."));
    }
    if requested.is_empty() || requested.iter().any(|t| t == "any") {
        return Ok(allowed);
    }
    Ok(requested)
}

pub(super) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    let query = &r.q;
    query.only("context", &["view", "embed"], "view")?;
    let page = Page::new(query)?;
    let select = Selection::from_query(query)?;
    let mut q = Data::default();
    for k in ["include", "exclude", "per_page", "page", "offset", "search"] {
        if let Some(v) = query.0.get(k) {
            q.set(k, v.clone());
        }
    }
    match query.text("type", "post") {
        "post" => {
            let kinds = subtypes(query, c.registry.public_types())?;
            q.set("subtype", json!(kinds));
            if !q.text("search", "").trim().is_empty() {
                q.set("orderby", "relevance");
            }
            let (total, items) = posts::listing_preview(c, "any", &q)?;
            let mut hits = Vec::with_capacity(items.len());
            for p in items {
                let mut item = hit(c, "post", &p.kind, p.id, &p.title, &p.link(c)?);
                if select.relation("self") {
                    item["_embedded"]["self"] =
                        json!([p.representation(c, false, &Selection::brief())?]);
                }
                hits.push(item);
            }
            paged(query, page, total, hits)
        }
        "term" => {
            let allowed = ["category".into(), "post_tag".into()]
                .into_iter()
                .chain(c.registry.taxonomies.keys().cloned())
                .collect();
            let (total, items) = terms::listing_many(c, subtypes(query, allowed)?, &q)?;
            let mut hits = Vec::with_capacity(items.len());
            for t in items {
                let resource = t.json(c);
                let mut item = hit(
                    c,
                    "term",
                    &t.tax,
                    t.id,
                    &t.name,
                    resource["link"].as_str().unwrap_or_default(),
                );
                if select.relation("self") {
                    item["_embedded"]["self"] = json!([embedded("term", resource)]);
                }
                hits.push(item);
            }
            paged(query, page, total, hits)
        }
        "post-format" => {
            subtypes(query, vec![])?;
            let search = q.text("search", "").to_lowercase();
            let mut st=c.db.prepare("SELECT DISTINCT post_format FROM wp_posts WHERE post_status='publish' AND post_type='post' AND post_format<>'standard' AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=wp_posts.ID)")?;
            let used = st
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            let mut hits = vec![];
            for &format in posts::FORMATS {
                if !used.iter().any(|v| v == format) || !format.contains(&search) {
                    continue;
                }
                let mut title = format.to_owned();
                title[..1].make_ascii_uppercase();
                hits.push(json!({"id":format,"title":title,"type":"post-format",
                    "url":format!("{}/?post_format={format}",c.base),"_links":{"collection":[{"href":format!("{}/wp-json/wp/v2/search",c.base)}]}}));
            }
            collection(query, hits)
        }
        _ => Err(Fault::bad("Unknown search type.")),
    }
}
