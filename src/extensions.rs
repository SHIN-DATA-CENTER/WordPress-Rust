//! A local, declarative extension registry. Never loads PHP, libraries, JS or
//! arbitrary callbacks. Each site owns its own registrations and activation.
mod block;
pub(crate) mod fleet;
mod release;
pub(crate) mod shortcode;
use crate::{
    auth::Role,
    data::{Data, esc},
    db,
    error::{Fault, Result},
    posts::Post,
    web::{Ctx, Http, ok},
};
use axum::response::Response;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    fmt::Write as _,
    path::Path,
};

const OPTION: &str = "_wpr_plugins_v1";
const MAX_MANIFEST: u64 = 128 * 1024;
type Fields = Map<String, Field>;
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Installed {
    active: bool,
    manifest: Manifest,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    api_version: u32,
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    post_types: Map<String, String>,
    #[serde(default)]
    taxonomies: Map<String, Taxonomy>,
    #[serde(default)]
    fields: Map<String, Fields>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    shortcodes: Map<String, shortcode::Definition>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    blocks: Map<String, block::Definition>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Taxonomy {
    pub label: String,
    pub types: Vec<String>,
    #[serde(default)]
    pub hierarchical: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub label: String,
    #[serde(rename = "type")]
    kind: Scalar,
    #[serde(default)]
    public: bool,
    #[serde(default)]
    display: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scalar {
    String,
    Integer,
    Number,
    Boolean,
}
#[derive(Default, Clone)]
pub struct Registry {
    pub types: Map<String, String>,
    pub taxonomies: Map<String, Taxonomy>,
    fields: Map<String, Fields>,
    shortcodes: Map<String, shortcode::Compiled>,
    blocks: Map<String, block::Compiled>,
    reserved: Set<String>,
    custom_notes: Set<String>,
}
pub(crate) fn id_ok(s: &str, max: usize) -> bool {
    s.len() <= max
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || matches!(x, b'-' | b'_'))
        && !s.starts_with("wp-")
        && !s.starts_with("wp_")
        && !s.starts_with("wpr_")
        && !matches!(s, "constructor" | "prototype" | "toString" | "valueOf")
}
fn route_ok(s: &str, max: usize) -> bool {
    id_ok(s, max)
        && !crate::rest::ENDPOINTS.contains(&s)
        && !matches!(
            s,
            "any"
                | "post"
                | "post_type"
                | "submit"
                | "elements"
                | "action"
                | "method"
                | "dataset"
                | "query"
                | "page"
                | "attachment"
                | "revision"
                | "category"
                | "post_tag"
                | "tag"
                | "sites"
                | "assets"
                | "feed"
                | "author"
                | "healthz"
                | "atom"
                | "rss"
                | "rss2"
                | "comment"
                | "taxonomy"
                | "type"
                | "plugin"
                | "custom_css"
                | "customize_changeset"
                | "nav_menu_item"
                | "nav_menu"
                | "oembed_cache"
                | "user_request"
                | "dashboard"
                | "editor"
                | "profile"
                | "custom_posts"
                | "custom_terms"
                | "status"
                | "id"
                | "title"
                | "name"
                | "label"
                | "url"
                | "slug"
                | "context"
                | "embed"
                | "meta"
                | "content"
                | "excerpt"
                | "format"
                | "version"
                | "autosave_id"
                | "password"
                | "sticky"
                | "parent"
                | "date"
                | "date_gmt"
                | "modified"
                | "modified_gmt"
                | "template"
                | "menu_order"
                | "featured_media"
                | "comment_status"
                | "ping_status"
                | "order"
                | "orderby"
                | "before"
                | "after"
                | "modified_before"
                | "modified_after"
                | "offset"
                | "per_page"
                | "exclude"
                | "include"
                | "author_exclude"
                | "mime_type"
                | "media_type"
                | "description"
                | "alt_text"
                | "caption"
                | "guid"
                | "link"
                | "revisions"
                | "autosaves"
                | "rest_base"
                | "rest_namespace"
                | "remove_password"
                | "tax_query"
                | "meta_query"
                | "data"
                | "options"
                | "rest_route"
        )
        && !s.ends_with("_exclude")
}
fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 200 && !s.chars().any(char::is_control)
}
fn installed(db: &Connection) -> Result<Vec<Installed>> {
    let raw = db::opt(db, OPTION, "[]")?;
    serde_json::from_str(&raw).map_err(|_| Fault::conflict("Invalid native extension registry."))
}
pub(crate) fn health_counts(db: &Connection) -> Result<(usize, usize)> {
    let entries = installed(db)?;
    Registry::parse(&entries)?;
    Ok((
        entries.iter().filter(|entry| entry.active).count(),
        entries.len(),
    ))
}

impl Registry {
    pub fn load(db: &Connection) -> Result<Self> {
        Self::parse(&installed(db)?)
    }
    fn parse(entries: &[Installed]) -> Result<Self> {
        let mut result = Registry::default();
        let mut plugins = Set::new();
        let mut shortcodes = Set::new();
        let mut blocks = Set::new();
        let mut names = Set::new();
        for entry in entries {
            let m = &entry.manifest;
            if m.api_version != 1
                || !id_ok(&m.id, 64)
                || !label(&m.name)
                || !label(&m.version)
                || !plugins.insert(&m.id)
                || m.post_types.is_empty()
                    && m.taxonomies.is_empty()
                    && m.fields.is_empty()
                    && m.shortcodes.is_empty()
                    && m.blocks.is_empty()
            {
                return Err(Fault::bad(
                    "Invalid, empty, duplicate or unsupported extension manifest.",
                ));
            }
            let known = |t: &str| matches!(t, "post" | "page") || m.post_types.contains_key(t);
            for (id, title) in &m.post_types {
                if !route_ok(id, 20) || !label(title) || !result.reserved.insert(id.clone()) {
                    return Err(Fault::bad("Invalid or conflicting post type."));
                }
                if entry.active {
                    result.types.insert(id.clone(), title.clone());
                }
            }
            for (id, tax) in &m.taxonomies {
                if !route_ok(id, 32)
                    || !label(&tax.label)
                    || !result.reserved.insert(id.clone())
                    || tax.types.is_empty()
                    || tax.types.len() > 16
                    || !tax.types.iter().all(|kind| known(kind))
                    || tax.types.iter().collect::<Set<_>>().len() != tax.types.len()
                {
                    return Err(Fault::bad("Invalid, unbound or conflicting taxonomy."));
                }
                if entry.active {
                    result.taxonomies.insert(id.clone(), tax.clone());
                }
            }
            for (name, def) in &m.blocks {
                if !blocks.insert(name) || blocks.len() > 64 {
                    return Err(Fault::bad(
                        "Duplicate or excessive native block registrations.",
                    ));
                }
                let compiled = def.compile(m, name)?;
                if entry.active {
                    result.blocks.insert(name.clone(), compiled);
                }
            }
            for (name, def) in &m.shortcodes {
                if !shortcodes.insert(name) || shortcodes.len() > 64 {
                    return Err(Fault::bad(
                        "Duplicate tag or too many shortcode registrations.",
                    ));
                }
                let compiled = def.compile(m, name)?;
                if entry.active {
                    result.shortcodes.insert(name.clone(), compiled);
                }
            }
            for (kind, fields) in &m.fields {
                if fields.contains_key("footnotes") {
                    result.custom_notes.insert(kind.clone());
                }
                if !known(kind) || fields.is_empty() {
                    return Err(Fault::bad("Invalid field registration."));
                }
                for (id, field) in fields {
                    if !id_ok(id, 64)
                        || !label(&field.label)
                        || field.display && !field.public
                        || !names.insert((kind, id))
                    {
                        return Err(Fault::bad(
                            "Invalid field, duplicate key or display of private data.",
                        ));
                    }
                    if entry.active {
                        result
                            .fields
                            .entry(kind.clone())
                            .or_default()
                            .insert(id.clone(), field.clone());
                    }
                }
            }
        }
        if plugins.len() > 32 || result.reserved.len() > 48 || names.len() > 128 {
            return Err(Fault::bad("Too many native extension registrations."));
        }
        Ok(result)
    }
    pub fn public(&self, kind: &str) -> bool {
        matches!(kind, "post" | "page") || self.types.contains_key(kind)
    }
    // A pre-existing explicit extension field must not be reinterpreted as
    // core metadata, particularly when marked private.
    pub(crate) fn core_notes(&self, kind: &str) -> bool {
        self.public(kind) && !self.custom_notes.contains(kind)
    }
    pub fn public_types(&self) -> Vec<String> {
        ["post".to_owned(), "page".to_owned()]
            .into_iter()
            .chain(self.types.keys().cloned())
            .collect()
    }
    pub fn reserved(&self, name: &str) -> bool {
        self.reserved.contains(name)
    }
    pub fn taxes<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.taxonomies
            .iter()
            .filter(move |(_, t)| t.types.iter().any(|s| s == kind))
            .map(|(id, _)| id.as_str())
    }
    pub fn hierarchical(&self, tax: &str) -> bool {
        tax == "category" || self.taxonomies.get(tax).is_some_and(|t| t.hierarchical)
    }
    pub fn schema(&self, kind: &str, can_edit: bool) -> Value {
        let mut schema = json!({});
        if let Some(fields) = self.fields.get(kind) {
            for (key, f) in fields {
                if can_edit || f.public {
                    schema[key] = json!(f)
                }
            }
        }
        schema
    }
    pub fn values(&self, db: &Connection, p: &Post, edit: bool) -> Result<Value> {
        let mut result = json!({});
        let Some(fields) = self.fields.get(&p.kind) else {
            return Ok(result);
        };
        let keys = fields
            .iter()
            .filter(|(_, field)| edit || field.public)
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>();
        if keys.is_empty() {
            return Ok(result);
        }
        let holders = vec!["?"; keys.len()].join(",");
        // A single-valued registration cannot safely reinterpret an imported
        // multi-value key. Keep such records in storage, out of the response.
        let mut st=db.prepare(&format!("SELECT meta_key,min(meta_value) FROM wp_postmeta WHERE post_id=? AND meta_key IN ({holders}) GROUP BY meta_key HAVING count(*)=1 AND max(length(CAST(meta_value AS BLOB)))<=65536"))?;
        let mut args = vec![rusqlite::types::Value::Integer(p.id)];
        args.extend(
            keys.into_iter()
                .map(|s| rusqlite::types::Value::Text(s.to_owned())),
        );
        let mut rows = st.query(rusqlite::params_from_iter(args))?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if let Some(value) = fields[&id].decode(&row.get::<_, String>(1)?) {
                result[id] = value;
            }
        }
        Ok(result)
    }
    /// WordPress core/post-meta bindings cannot opt into editor-only fields.
    pub fn bind(&self, c: &Ctx, p: &Post, key: &str) -> Result<Option<String>> {
        let Some(field) = self
            .fields
            .get(&p.kind)
            .and_then(|fields| fields.get(key))
            .filter(|f| f.public)
        else {
            return Ok(None);
        };
        if !p.visible(c) || !p.unlocked(c) {
            return Ok(None);
        }
        let mut stmt=c.db.prepare_cached("SELECT min(meta_value) FROM wp_postmeta WHERE post_id=? AND meta_key=? HAVING count(*)=1 AND max(length(CAST(meta_value AS BLOB)))<=65536")?;
        let mut rows = stmt.query(params![p.id, key])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let value = field.decode(&row.get::<_, String>(0)?);
        Ok(value.map(|v| {
            v.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string())
        }))
    }
    pub fn display(&self, db: &Connection, p: &Post) -> Result<String> {
        let Some(fields) = self.fields.get(&p.kind) else {
            return Ok(String::new());
        };
        if !fields.values().any(|f| f.display) {
            return Ok(String::new());
        }
        let values = self.values(db, p, false)?;
        let mut out = String::new();
        for (key, field) in fields {
            if field.display
                && let Some(value) = values.get(key)
            {
                let text = value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string());
                write!(out, "<dt>{}</dt><dd>{}</dd>", esc(&field.label), esc(&text)).unwrap();
            }
        }
        Ok(if out.is_empty() {
            out
        } else {
            format!(r#"<dl class="registered-fields">{out}</dl>"#)
        })
    }
    pub fn update(&self, db: &Connection, p: &Post, d: &Data) -> Result<()> {
        for tax in self.taxes(&p.kind) {
            if d.has(tax) {
                crate::terms::assign(db, p.id, tax, &d.ids(tax)?)?;
            }
        }
        let Some(meta) = d.0.get("meta") else {
            return Ok(());
        };
        let changes = meta
            .as_object()
            .ok_or_else(|| Fault::bad("Expected an object of registered fields."))?;
        for (key, value) in changes {
            if key == crate::blocks::patterns::SYNC && p.kind == "wp_block" {
                crate::blocks::patterns::set_sync_status(db, p.id, value)?;
                continue;
            }
            if key == "footnotes" && self.core_notes(&p.kind) {
                crate::footnotes::save(db, p, d)?;
                continue;
            }
            let f = self
                .fields
                .get(&p.kind)
                .and_then(|v| v.get(key))
                .ok_or_else(|| Fault::bad("Unregistered custom field."))?;
            let count: i64 = db.query_row(
                "SELECT count(*) FROM wp_postmeta WHERE post_id=? AND meta_key=?",
                params![p.id, key],
                |r| r.get(0),
            )?;
            if count > 1 {
                return Err(Fault::conflict(
                    "This imported field has multiple values. Resolve them offline first.",
                ));
            }
            if value.is_null() {
                db.execute(
                    "DELETE FROM wp_postmeta WHERE post_id=? AND meta_key=?",
                    params![p.id, key],
                )?;
            } else {
                let stored = f.encode(value)?;
                if count == 0 {
                    db.execute(
                        "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(?,?,?)",
                        params![p.id, key, stored],
                    )?;
                } else {
                    db.execute(
                        "UPDATE wp_postmeta SET meta_value=? WHERE post_id=? AND meta_key=?",
                        params![stored, p.id, key],
                    )?;
                }
            }
        }
        Ok(())
    }
}
impl Field {
    fn encode(&self, value: &Value) -> Result<String> {
        let v = match self.kind {
            Scalar::String => value
                .as_str()
                .filter(|s| s.len() <= 65536 && !s.contains('\0'))
                .map(str::to_owned),
            Scalar::Integer => value.as_i64().map(|i| i.to_string()),
            Scalar::Number => value
                .as_f64()
                .filter(|v| v.is_finite())
                .map(|v| v.to_string()),
            Scalar::Boolean => value
                .as_bool()
                .map(|v| if v { "1".into() } else { "0".into() }),
        };
        v.ok_or_else(|| Fault::bad("Custom field does not match its registered scalar type."))
    }
    fn decode(&self, raw: &str) -> Option<Value> {
        if raw.len() > 65536 || raw.contains('\0') {
            return None;
        }
        Some(match self.kind {
            Scalar::String => json!(raw),
            Scalar::Integer => json!(raw.parse::<i64>().ok()?),
            Scalar::Number => json!(raw.parse::<f64>().ok().filter(|v| v.is_finite())?),
            Scalar::Boolean => match raw {
                "1" | "true" => json!(true),
                "" | "0" | "false" => json!(false),
                _ => return None,
            },
        })
    }
}
fn validated_registry(entries: &[Installed]) -> Result<String> {
    Registry::parse(entries)?;
    let raw = serde_json::to_string(entries).map_err(Fault::internal)?;
    if raw.len() > 1024 * 1024 {
        return Err(Fault::bad("Extension registry too large."));
    }
    Ok(raw)
}
fn persist(db: &Connection, entries: &[Installed]) -> Result<()> {
    db::set(db, OPTION, &validated_registry(entries)?)
}
fn decode_manifest(raw: &[u8]) -> Result<Manifest> {
    if raw.len() > MAX_MANIFEST as usize {
        return Err(Fault::bad("Extension manifest is too large."));
    }
    serde_json::from_slice(raw)
        .map_err(|_| Fault::bad("Expected a native v1 plugin manifest, not a script or ZIP."))
}

fn read_manifest(path: &Path) -> Result<Vec<u8>> {
    let file = crate::paths::ordinary(path)?;
    if !file.is_file() {
        return Err(Fault::bad("Expected a regular, local manifest file."));
    }
    crate::wxr::limited_read(&file, MAX_MANIFEST)
}

/// Build an isolated registry to compare stored markup. Never install it.
pub(crate) fn check_manifest(path: &Path) -> Result<Registry> {
    let manifest = decode_manifest(&read_manifest(path)?)?;
    Registry::parse(&[Installed {
        active: true,
        manifest,
    }])
}
pub fn install(db: &Connection, raw: &[u8]) -> Result<()> {
    let manifest = decode_manifest(raw)?;
    db::atomic(db, || {
        let mut entries = installed(db)?;
        let archives = crate::terms::bases::reserved_roots(db)?;
        for slug in manifest.post_types.keys().chain(manifest.taxonomies.keys()) {
            if crate::classic::ROUTES.contains(&slug.as_str()) {
                return Err(Fault::conflict("This route is used by classic menus."));
            }
            if crate::fonts::ROOTS.contains(&slug.as_str()) {
                return Err(Fault::conflict("This route is used by the font library."));
            }
            if crate::rest::views::ROOTS.contains(&slug.as_str()) {
                return Err(Fault::conflict("This route is used by DataViews."));
            }
            if crate::rest::widgets::ROOTS.contains(&slug.as_str()) {
                return Err(Fault::conflict(
                    "This route is used by the block widget editor.",
                ));
            }
            if archives.contains(slug) || db.query_row("SELECT EXISTS(SELECT 1 FROM wp_posts WHERE post_name=? AND post_type IN ('post','page'))",[slug],|r|r.get::<_,bool>(0))? ||
                db::opt(db,"permalink_structure","")?.trim_matches('/').split('/').next()==Some(slug.as_str()){
                return Err(Fault::conflict("Route conflicts with an existing post, page, archive or permalink prefix."));
            }
        }
        entries.push(Installed {
            active: false,
            manifest,
        });
        persist(db, &entries)
    })
}
fn describe(p: &Installed) -> Value {
    json!({"plugin":p.manifest.id,"name":p.manifest.name,"version":p.manifest.version,"status":if p.active{"active"}else{"inactive"},"post_types":p.manifest.post_types,"taxonomies":p.manifest.taxonomies,"fields":p.manifest.fields,"shortcodes":p.manifest.shortcodes,"blocks":p.manifest.blocks})
}
fn toggle(db: &Connection, id: &str, active: bool, expected: Option<&str>) -> Result<Value> {
    db::atomic(db, || {
        let mut entries = installed(db)?;
        let item = entries
            .iter_mut()
            .find(|p| p.manifest.id == id)
            .ok_or_else(Fault::not_found)?;
        if let Some(reviewed) = expected
            && reviewed != crate::auth::digest(&describe(item).to_string())
        {
            return Err(Fault::conflict(
                "The plugin or its activation changed. Reload, review and retry.",
            ));
        }
        item.active = active;
        let result = describe(item);
        persist(db, &entries)?;
        Ok(result)
    })
}
fn public_metadata(c: &Ctx, mut value: Value) -> Value {
    // The digest binds a reviewed manifest AND activation state. The same
    // manifest with the same state can legitimately reproduce this digest.
    value["wpr_revision"] = json!(crate::auth::digest(&value.to_string()));
    value["network_only"] = json!(false);
    value["_links"] = json!({"self":[{"href":format!("{}/wp-json/wp/v2/plugins/{}",c.base,value["plugin"].as_str().unwrap_or_default())}]});
    value
}
pub fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    c.require(Role::Administrator)?;
    r.q.only("context", &["view", "edit"], "view")?;
    let result = match parts {
        [] if r.read() => {
            let statuses = r.q.list("status")?;
            if statuses
                .iter()
                .any(|v| !matches!(v.as_str(), "active" | "inactive" | "any"))
                || (statuses.len() > 1 && statuses.iter().any(|v| v == "any"))
            {
                return Err(Fault::bad("Invalid plugin status."));
            }
            // As in the pinned controller, string matching is case sensitive.
            // Only the native id/name/version correspond to searchable headers.
            let term = r.q.text("search", "");
            let items = installed(c.db)?
                .iter()
                .filter(|p| {
                    statuses.is_empty()
                        || statuses
                            .iter()
                            .any(|s| s == "any" || p.active == (s == "active"))
                })
                .filter(|p| {
                    [&p.manifest.id, &p.manifest.name, &p.manifest.version]
                        .iter()
                        .any(|s| s.contains(term))
                })
                .map(|p| public_metadata(c, describe(p)))
                .collect::<Vec<_>>();
            json!(items)
        }
        [key] if r.read() => installed(c.db)?
            .iter()
            .find(|p| p.manifest.id == *key)
            .map(|p| public_metadata(c, describe(p)))
            .ok_or_else(Fault::not_found)?,
        [key] if !r.is_delete() => {
            let expected = if r.body.has("wpr_revision") {
                let digest = r.body.required("wpr_revision", 64)?;
                if digest.len() != 64
                    || !digest
                        .bytes()
                        .all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase())
                {
                    return Err(Fault::bad("Invalid manifest revision."));
                }
                Some(digest)
            } else {
                None
            };
            public_metadata(
                c,
                toggle(
                    c.db,
                    key,
                    r.body.only("status", &["active", "inactive"], "")? == "active",
                    expected,
                )?,
            )
        }
        _ => return Err(Fault::not_found()),
    };
    Ok(ok(r.q.project(result)?))
}
pub fn command(db: &Connection, args: &[String]) -> Result<()> {
    match args {
        [sub, ..] if matches!(sub.as_str(), "update" | "history" | "rollback") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&release::command(db, args)?)
                    .map_err(Fault::internal)?
            );
        }
        [sub] if sub == "list" => println!(
            "{}",
            serde_json::to_string_pretty(&installed(db)?.iter().map(describe).collect::<Vec<_>>())
                .map_err(Fault::internal)?
        ),
        [sub, path] if sub == "install" => {
            install(db, &read_manifest(Path::new(path))?)?;
            println!("Installed inactive. Inspect with plugin list before activating.");
        }
        [sub, id] if matches!(sub.as_str(), "activate" | "deactivate") => {
            println!("{}", toggle(db, id, sub == "activate", None)?)
        }
        _ => {
            return Err(Fault::bad(
                "Use plugin list | plugin install MANIFEST.json | plugin activate ID | plugin deactivate ID | plugin history ID | plugin update ID FILE.json [--apply PLAN_SHA256] | plugin rollback ID [--apply PLAN_SHA256].",
            ));
        }
    }
    Ok(())
}
