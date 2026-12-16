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
#[derive(Default)]
pub(super) struct ThemeCache(Option<std::collections::BTreeMap<String, String>>);
impl ThemeCache {
    pub(super) fn source(&mut self, c: &Ctx, name: &str) -> Result<Option<&str>> {
        let Some((prefix, slug)) = name.split_once('/') else {
            return Ok(None);
        };
        if prefix == "core" {
            return Ok(QUERY.iter().find(|p| p.name == name).map(|p| p.body));
        }
        if !crate::themes::valid_slug(prefix) || !crate::themes::valid_slug(slug) {
            return Ok(None);
        }
        if self.0.is_none() {
            let theme = crate::themes::active(c.db)?;
            self.0 = Some(
                theme
                    .ready_starters(c)?
                    .into_iter()
                    .map(|(entry, body)| (format!("{}/{}", theme.slug, entry.slug), body))
                    .collect(),
            );
        }
        Ok(self
            .0
            .as_ref()
            .and_then(|entries| entries.get(name))
            .map(String::as_str))
    }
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
    let mut entries = if *kind == "categories" {
        json!([{"name":"query","label":if ja{"投稿"}else{"Posts"},"description":if ja{"最新の投稿を一覧やグリッドで表示します。"}else{"Display recent posts in a list or grid."}}])
    } else {
        Value::Array(QUERY.iter().map(|p|json!({
            "name":p.name,"title":if ja{p.ja}else{p.title},"content":p.body,
            "source":"core","categories":["query"],"block_types":["core/query"],
            "keywords":[],"post_types":[],"template_types":[],"inserter":true,"description":""
        })).collect())
    };
    let theme = crate::themes::active(c.db)?;
    let starters = theme.ready_starters(c)?;
    if let Value::Array(list) = &mut entries
        && !starters.is_empty()
    {
        if *kind == "categories" {
            if starters.iter().any(|(s, _)| s.images().next().is_none()) {
                list.push(json!({"name":"text","label":if ja{"テキスト"}else{"Text"},"description":if ja{"有効なテーマの本文パターン。"}else{"Text starters from the active theme."}}));
            }
            if starters.iter().any(|(s, _)| s.images().next().is_some()) {
                list.push(json!({"name":"gallery","label":if ja{"ギャラリー"}else{"Gallery"},"description":if ja{"承認済みの画像を使ったパターン。"}else{"Starters with reviewed local images."}}));
            }
        } else {
            list.extend(starters.into_iter().map(|(item,body)|json!({
                "name":format!("{}/{}",theme.slug,item.slug),"title":item.title,"content":body,
                "source":"theme","categories":[if item.images().next().is_some(){"gallery"}else{"text"}],"block_types":[],"keywords":[],
                "post_types":[],"template_types":[],"inserter":true,"description":""
            })));
        }
    }
    Ok(ok(r.q.project(entries)?))
}

// The 7.2 blocks controller exposes this single-valued meta at the top
// level for reads. An absent value is the normal, fully synced setting.
pub(crate) const SYNC: &str = "wp_pattern_sync_status";
pub(crate) fn sync_status(db: &rusqlite::Connection, id: i64) -> Result<Option<String>> {
    let (count, known): (usize, Option<String>) = db.query_row(
        "SELECT COUNT(*),MIN(CASE WHEN meta_value IN ('','partial','unsynced') THEN meta_value END)
         FROM wp_postmeta WHERE post_id=? AND meta_key=?",
        rusqlite::params![id, SYNC],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(match count {
        0 => Some(String::new()),
        1 => known,
        _ => None,
    })
}
pub(crate) fn set_sync_status(db: &rusqlite::Connection, id: i64, value: &Value) -> Result<()> {
    let next = match value {
        Value::Null => "",
        Value::String(raw) if matches!(raw.as_str(), "unsynced" | "partial") => raw,
        _ => {
            return Err(Fault::bad(
                "Set wp_pattern_sync_status to unsynced or partial, or send null to reset.",
            ));
        }
    };
    let Some(previous) = sync_status(db, id)? else {
        return Err(Fault::conflict(
            "Resolve duplicate or unknown pattern synchronization metadata before changing this setting.",
        ));
    };
    if previous == next {
        return Ok(());
    }
    db.execute(
        "DELETE FROM wp_postmeta WHERE post_id=? AND meta_key=?",
        rusqlite::params![id, SYNC],
    )?;
    if !next.is_empty() {
        db.execute(
            "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(?,?,?)",
            rusqlite::params![id, SYNC, next],
        )?;
    }
    Ok(())
}
