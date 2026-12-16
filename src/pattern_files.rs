//! Exchange the four data fields of a WordPress reusable block JSON file.
//! This is not an installer for block libraries; no JS/PHP/build steps are run.
use crate::{
    auth::{Actor, Role},
    blocks::{self, Block, patterns},
    data::{Data, positive},
    db,
    error::{Fault, Result},
    paths, posts, users,
    web::{Ctx, Http, created, ok},
    wxr,
};
use axum::{
    http::{HeaderValue, Method},
    response::Response,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

const LIMIT: usize = 1024 * 1024;
const IMPORT: &str = "wpr-pattern-import";
const EXPORT: &str = "wpr-pattern-export";
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Pattern {
    #[serde(rename = "__file")]
    marker: String,
    title: String,
    content: String,
    #[serde(default)]
    sync_status: String,
}

fn digest(parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    h.update(b"wordpress-rust:pattern-file:v1");
    for part in parts {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part);
    }
    hex::encode(h.finalize())
}

fn inspect(nodes: &[Block]) -> Result<usize> {
    let mut count = 0;
    for node in nodes {
        if let Block::Part { kind, inner, .. } = node {
            if matches!(
                kind.as_str(),
                "block" | "pattern" | "template-part" | "navigation"
            ) {
                return Err(Fault::bad(
                    "Detach referenced patterns, menus and template parts before exchanging a standalone pattern.",
                ));
            }
            count += 1 + inspect(inner)?;
        }
    }
    Ok(count)
}

impl Pattern {
    fn check(&self) -> Result<usize> {
        if self.marker != "wp_block"
            || self.title.trim().is_empty()
            || self.title.len() > 4096
            || self.title.chars().any(char::is_control)
            || self.content.trim().is_empty()
            || self.content.contains('\0')
            || !matches!(self.sync_status.as_str(), "" | "partial" | "unsynced")
        {
            return Err(Fault::bad(
                "Expected a named WordPress wp_block pattern with nonempty content and a known syncStatus.",
            ));
        }
        let count = inspect(&blocks::tree(&self.content)?)?;
        if count == 0 {
            return Err(Fault::bad("Expected serialized Gutenberg blocks."));
        }
        // Do not resolve foreign IDs against whatever happens to exist locally.
        // Retain raw source, not the scratch buffer emitted by the remapper.
        let (_, _, missing) = blocks::remap(&self.content, |_, _| Ok(None))?;
        if missing != 0 {
            return Err(Fault::bad(
                "Remove site-specific IDs or migrate related records using WXR or SQL.",
            ));
        }
        Ok(count)
    }
    fn file(&self) -> Result<Vec<u8>> {
        self.check()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(Fault::internal)?;
        if bytes.len() > LIMIT {
            return Err(Fault::bad("Pattern JSON exceeds one MiB."));
        }
        Ok(bytes)
    }
}

fn export(db: &Connection, id: i64, version: Option<i64>) -> Result<Pattern> {
    let p = posts::get(db, "wp_block", id)?;
    if p.protected || !matches!(p.status.as_str(), "publish" | "draft") {
        return Err(Fault::conflict(
            "Only unprotected published or draft patterns can be exported.",
        ));
    }
    if version.is_some_and(|v| v != p.version) {
        return Err(Fault::conflict(
            "Pattern changed. Refresh before exporting.",
        ));
    }
    let mode = patterns::sync_status(db, id)?
        .ok_or_else(|| Fault::conflict("Review imported sync data first."))?;
    let item = Pattern {
        marker: "wp_block".into(),
        title: p.title,
        content: p.content,
        sync_status: mode,
    };
    item.file()?;
    Ok(item)
}

fn import(c: &Ctx, bytes: &[u8], approval: Option<&str>) -> Result<Value> {
    let who = c.require(Role::Editor)?.id;
    if bytes.is_empty() || bytes.len() > LIMIT {
        return Err(Fault::bad("Select a pattern JSON file of up to one MiB."));
    }
    let mut item: Pattern = serde_json::from_slice(bytes).map_err(|_| {
        Fault::bad("Expected WordPress wp_block JSON with title, content and optional syncStatus.")
    })?;
    item.title = item.title.trim().to_owned();
    let count = item.check()?;
    let canonical = item.file()?;
    let proof = digest(&[c.base.as_bytes(), &who.to_be_bytes(), bytes]);
    if approval.is_some_and(|p| p != proof) {
        return Err(Fault::conflict(
            "The selected file, site or author changed. Review again.",
        ));
    }
    let key = format!("wpr_pattern_file:{}", digest(&[&canonical]));
    let entry = c.opt(&key, "")?;
    let existing = !entry.is_empty();
    let mut draft = None;
    if existing {
        let id = positive(&entry)?;
        let row = posts::get(c.db, "wp_block", id).map_err(|_| {
            Fault::conflict(
                "This file was imported previously. Its original draft is no longer available.",
            )
        })?;
        if row.status == "trash" {
            return Err(Fault::conflict(
                "This pattern was imported previously. Review the item in Trash.",
            ));
        }
        draft = Some(id);
    } else if approval.is_some() {
        let mut fields = Data::default();
        fields.set("status", "draft");
        fields.set("title", item.title.as_str());
        fields.set("content", item.content.as_str());
        if !item.sync_status.is_empty() {
            fields.set("meta", json!({"wp_pattern_sync_status":item.sync_status}));
        }
        let saved = posts::save(c, "wp_block", None, &fields)?;
        if saved.status != "draft"
            || saved.content != item.content
            || saved.author != who
            || patterns::sync_status(c.db, saved.id)?.as_deref() != Some(item.sync_status.as_str())
        {
            return Err(Fault::conflict("Draft verification failed."));
        }
        db::set(c.db, &key, &saved.id.to_string())?;
        draft = Some(saved.id);
    }
    Ok(
        json!({"dry_run":approval.is_none(),"existing":existing,"id":draft,
         "title":item.title,"syncStatus":item.sync_status,"blocks":count,
         "bytes":bytes.len(),"plan_sha256":proof}),
    )
}

fn descriptor(operation: &str) -> Value {
    let (method, args) = if operation == IMPORT {
        (
            "POST",
            json!({"json":{"type":"string","required":true},"apply":{"type":"string","required":false}}),
        )
    } else {
        (
            "GET",
            json!({"id":{"type":"integer","required":true},"version":{"type":"integer","required":true}}),
        )
    };
    json!({"namespace":"wp/v2","methods":[method],"endpoints":[{"methods":[method],"args":args}]})
}

pub(crate) fn register(c: &Ctx, routes: &mut Value) {
    if c.require(Role::Editor).is_ok_and(|a| !a.application) {
        routes[format!("/wp/v2/blocks/{IMPORT}")] = descriptor(IMPORT);
        routes[format!("/wp/v2/blocks/(?P<id>[\\d]+)/{EXPORT}")] = descriptor(EXPORT);
    }
}

pub(crate) fn handles(parts: &[&str]) -> bool {
    matches!(parts, [IMPORT] | [_, EXPORT])
}

pub(crate) fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    let who = c.require(Role::Editor)?;
    if who.application {
        return Err(Fault::denied());
    }
    let (kind, id) = match parts {
        [IMPORT] => (IMPORT, None),
        [id, EXPORT] => (EXPORT, Some(positive(id)?)),
        _ => return Err(Fault::not_found()),
    };
    if r.method == Method::OPTIONS {
        let mut result = ok(descriptor(kind));
        result.headers_mut().insert(
            "allow",
            HeaderValue::from_static(if id.is_some() { "GET" } else { "POST" }),
        );
        return Ok(result);
    }
    if let Some(id) = id {
        if !r.read() {
            return Err(Fault::denied());
        }
        let version = positive(r.q.text("version", ""))?;
        let pattern = db::atomic(c.db, || export(c.db, id, Some(version)))?;
        return Ok(ok(serde_json::to_value(pattern).map_err(Fault::internal)?));
    }
    if r.method != Method::POST {
        return Err(Fault::denied());
    }
    if r.body
        .0
        .keys()
        .any(|k| !matches!(k.as_str(), "json" | "apply" | "_wpnonce"))
    {
        return Err(Fault::bad("Unexpected pattern import field."));
    }
    let raw = r
        .body
        .0
        .get("json")
        .and_then(Value::as_str)
        .ok_or_else(|| Fault::bad("Select pattern JSON."))?;
    let approval = r.body.has("apply").then(|| r.body.text("apply", ""));
    let report = db::atomic(c.db, || {
        if crate::network::archived(c.db)? || users::get(c.db, who.id)?.role < Role::Editor {
            return Err(Fault::denied());
        }
        import(c, raw.as_bytes(), approval)
    })?;
    Ok(if approval.is_some() && report["existing"] == false {
        created(report)
    } else {
        ok(report)
    })
}

fn filename(name: &str) -> Result<&Path> {
    let p = Path::new(name);
    if p.file_name()
        .and_then(|s| s.to_str())
        .is_none_or(|n| !paths::component(n) || !n.to_ascii_lowercase().ends_with(".json"))
    {
        return Err(Fault::bad("Use a direct pattern .json file name."));
    }
    Ok(p)
}

pub fn command(db: &Connection, base: &str, root: &Path, args: &[String]) -> Result<()> {
    let raw = args.iter().map(String::as_str).collect::<Vec<_>>();
    if crate::network::archived(db)? {
        return Err(Fault::conflict("Site is archived."));
    }
    if let ["export", id, file] = raw.as_slice() {
        let id = positive(id)?;
        let p = filename(file)?;
        let parent = paths::ordinary(
            p.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new(".")),
        )?;
        let target = parent.join(
            p.file_name()
                .ok_or_else(|| Fault::bad("Missing output name."))?,
        );
        let bytes = db::atomic(db, || export(db, id, None))?.file()?;
        paths::write_new(&target, &bytes)?;
        println!(
            "{}",
            json!({"id":id,"bytes":bytes.len(),"sha256":hex::encode(Sha256::digest(&bytes))})
        );
        return Ok(());
    }
    let ["import", file, "--author", who, rest @ ..] = raw.as_slice() else {
        return Err(Fault::bad(
            "Use pattern export ID NEW_FILE.json or pattern import FILE.json --author ADMIN_ID [--dry-run | --apply PLAN_SHA256].",
        ));
    };
    let approval = match rest {
        [] | ["--dry-run"] => None,
        ["--apply", digest] => Some(*digest),
        _ => return Err(Fault::bad("Use --dry-run or --apply PLAN_SHA256.")),
    };
    let id = positive(who)?;
    let path = paths::ordinary(filename(file)?)?;
    if !path.is_file() {
        return Err(Fault::bad("Select a regular local file."));
    }
    let bytes = wxr::limited_read(&path, LIMIT as u64)?;
    let result = db::atomic(db, || {
        let account = users::get(db, id)?;
        if account.role != Role::Administrator || crate::accounts::imported_byline(db, id)? {
            return Err(Fault::denied());
        }
        let ctx = Ctx {
            db,
            root,
            base: base.to_owned(),
            prefix: String::new(),
            cookie: String::new(),
            post_access: None,
            registry: crate::extensions::Registry::load(db)?,
            clock: crate::clock::Clock::load(db)?,
            user: Some(Actor {
                id,
                name: account.name,
                role: account.role,
                nonce: String::new(),
                hash: String::new(),
                application: false,
            }),
        };
        import(&ctx, &bytes, approval)
    })?;
    println!(
        "{}",
        serde_json::to_string_pretty(&result).map_err(Fault::internal)?
    );
    Ok(())
}
