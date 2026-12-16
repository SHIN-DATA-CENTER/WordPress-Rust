//! Per-theme site editor. Local packages are immutable; edits live in the
//! site's database. Only a fixed, non-executable template language is accepted.
mod working;
use crate::{
    auth::Role,
    blocks::{self, Block},
    data::{esc, iso, now, positive},
    db,
    error::{Fault, Result},
    themes::{self, Active},
    web::{Ctx, Http, collection, created, ok},
};
use axum::response::Response;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const VIEWS: &[(&str, &str)] = &[
    ("index", "Index"),
    ("front-page", "Front page"),
    ("home", "Posts page"),
    ("archive", "Archive"),
    ("category", "Category archives"),
    ("tag", "Tag archives"),
    ("taxonomy", "Custom taxonomy archives"),
    ("author", "Author archives"),
    ("date", "Date archives"),
    ("singular", "All singular content"),
    ("single", "Single post"),
    ("page", "Page"),
    ("privacy-policy", "Privacy policy"),
    ("search", "Search results"),
    ("attachment", "Media attachment"),
    ("404", "Not found"),
];
const PARTS: &[(&str, &str)] = &[("header", "Header"), ("footer", "Footer")];
const HISTORY: usize = 12;
fn slug(view: &str) -> &str {
    match view {
        "front" => "front-page",
        "privacyPolicy" => "privacy-policy",
        "notFound" => "404",
        x => x,
    }
}
fn view(slug: &str) -> &str {
    match slug {
        "front-page" => "front",
        "privacy-policy" => "privacyPolicy",
        "404" => "notFound",
        x => x,
    }
}
pub(crate) fn template_views() -> impl Iterator<Item = (&'static str, &'static str)> {
    VIEWS.iter().map(|&(file, _)| (file, view(file)))
}

/// Advertise the same set of templates and fixed areas editable by this
/// server, not additional layouts supported only by a PHP theme.
pub(crate) fn template_types() -> Value {
    Value::Array(
        VIEWS
            .iter()
            .map(|&(slug, title)| json!({"slug":slug,"title":title,"description":""}))
            .collect(),
    )
}

pub(crate) fn part_areas() -> Value {
    Value::Array(PARTS.iter().map(|&(area,label)|json!({"area":area,"label":label,"icon":area,"area_tag":area,"description":""})).collect())
}

// WordPress checks the first matching template at each level, consulting
// the site's edits before the package at that *same* level. Never treat
// query values as template names. Compound front routes are internal only.
fn candidates(view: &str, wordpress: bool) -> Vec<&str> {
    match view {
        "front-privacy" if wordpress => vec!["front", "privacyPolicy", "page", "singular", "index"],
        "front-privacy" | "privacyPolicy" if !wordpress => {
            vec!["privacyPolicy", "page", "singular", "single", "index"]
        }
        "privacyPolicy" => vec!["privacyPolicy", "page", "singular", "index"],
        "front-static" if wordpress => vec!["front", "page", "singular", "index"],
        "front" if wordpress => vec!["front", "home", "index"],
        "front" => vec!["front", "home", "archive", "index"],
        "home" | "search" if !wordpress => vec![view, "archive", "index"],
        "category" | "tag" | "taxonomy" | "author" | "date" => vec![view, "archive", "index"],
        "front-static" | "page" if !wordpress => vec!["page", "singular", "single", "index"],
        "page" | "single" => vec![view, "singular", "index"],
        "attachment" => vec![view, "single", "singular", "index"],
        "index" | "header" | "footer" => vec![view],
        _ => vec![view, "index"],
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Change {
    pub version: i64,
    pub author: i64,
    pub modified: String,
    pub raw: Option<String>,
}
impl Change {
    pub fn date(&self) -> Value {
        if self.modified.is_empty() {
            Value::Null
        } else {
            json!(iso(&self.modified))
        }
    }
}
pub(crate) fn selected(db: &Connection, theme: &str, key: &str) -> Result<Change> {
    let raw = db::opt(db, &format!("wpr_design:{theme}:{key}"), "")?;
    if raw.is_empty() {
        return Ok(Change::default());
    }
    serde_json::from_str(&raw).map_err(|_| Fault::conflict("Cannot read site design."))
}
pub(crate) fn history(db: &Connection, theme: &str, key: &str) -> Result<Vec<Change>> {
    let raw = db::opt(db, &format!("wpr_design_history:{theme}:{key}"), "[]")?;
    serde_json::from_str(&raw).map_err(|_| Fault::conflict("Cannot read site design revisions."))
}
/// Caller holds an immediate transaction. Recheck theme and revision before
/// saving so a stale browser cannot overwrite the newly selected theme.
pub(crate) fn save(
    c: &Ctx,
    r: &Http,
    theme: &str,
    key: &str,
    raw: Option<String>,
) -> Result<Change> {
    let actor = c.require(Role::Administrator)?;
    if themes::active(c.db)?.slug != theme {
        return Err(Fault::conflict("Active theme changed. Reload."));
    }
    let old = selected(c.db, theme, key)?;
    let expected = r
        .body
        .number("version", r.q.number("version", old.version)?)?;
    if old.version != expected {
        return Err(Fault::conflict("The design changed. Reload before saving."));
    }
    if raw == old.raw {
        return Ok(old);
    }
    let change = Change {
        version: old.version + 1,
        author: actor.id,
        modified: now(),
        raw,
    };
    let mut past = history(c.db, theme, key)?;
    if old.version > 0 {
        past.insert(0, old);
        past.truncate(HISTORY);
    }
    db::set(
        c.db,
        &format!("wpr_design_history:{theme}:{key}"),
        &serde_json::to_string(&past).map_err(Fault::internal)?,
    )?;
    db::set(
        c.db,
        &format!("wpr_design:{theme}:{key}"),
        &serde_json::to_string(&change).map_err(Fault::internal)?,
    )?;
    Ok(change)
}

/// A small explicit subset of core block templates. Unsupported dynamic
/// layouts must be reviewed with the offline converter, never evaluated.
fn translate(nodes: &[Block], out: &mut String) -> Result<()> {
    for node in nodes {
        match node {
            Block::Text(text) => out.push_str(text),
            Block::Part { kind, attrs, inner } => match kind.as_str() {
                "group" | "columns" | "column" | "paragraph" | "heading" | "list" | "list-item"
                | "separator" | "quote" | "spacer" | "details" => {
                    if attrs
                        .get("metadata")
                        .and_then(|m| m.get("bindings"))
                        .is_some()
                    {
                        return Err(Fault::bad("Site template bindings need a post context."));
                    }
                    translate(inner, out)?;
                }
                "template-part" if inner.is_empty() => match attrs["slug"].as_str() {
                    Some("header") => out.push_str("{{header}}"),
                    Some("footer") => out.push_str("{{footer}}"),
                    _ => {
                        return Err(Fault::bad(
                            "Only header and footer template parts are supported.",
                        ));
                    }
                },
                "site-logo" if inner.is_empty() => out.push_str(if attrs["isLink"] == false {
                    "{{siteLogoImage}}"
                } else {
                    "{{siteLogo}}"
                }),
                "site-title" if inner.is_empty() => out.push_str(if attrs["isLink"] == false {
                    "{{siteTitle}}"
                } else {
                    "{{siteLink}}"
                }),
                "site-tagline" if inner.is_empty() => out.push_str("{{siteDescription}}"),
                "navigation" | "page-list" if inner.is_empty() && attrs.get("ref").is_none() => {
                    out.push_str("<nav>{{navigation}}</nav>")
                }
                "loginout"
                    if inner.is_empty()
                        && attrs["displayLoginAsForm"] != true
                        && attrs["redirectToCurrent"] != true =>
                {
                    out.push_str("{{loginOut}}")
                }
                "search" if inner.is_empty() && attrs.get("query").is_none() => {
                    out.push_str("{{searchForm}}")
                }
                "post-content" if inner.is_empty() => out.push_str("{{content}}"),
                "query" if inner.is_empty() && attrs.get("query").is_none() => {
                    out.push_str("{{content}}")
                }
                "query-total" if inner.is_empty() => {
                    out.push_str(themes::listing::total_slot(attrs)?)
                }
                "query-pagination" => {
                    out.push_str(&themes::listing::navigation_slot(attrs, inner)?)
                }
                "query-title" if inner.is_empty() => {
                    out.push_str(&themes::archive::from_block(attrs)?)
                }
                "term-description"
                    if inner.is_empty() && attrs["metadata"].get("bindings").is_none() =>
                {
                    out.push_str("{{archiveDescription}}")
                }
                _ => {
                    return Err(Fault::bad(format!(
                        "Unsupported template block: {kind}. Use the offline converter for partial mappings."
                    )));
                }
            },
        }
        if out.len() > 65536 {
            return Err(Fault::bad("Template is too large."));
        }
    }
    Ok(())
}
pub(crate) fn supported(part: bool, key: &str) -> bool {
    choices(part).iter().any(|(id, _)| *id == key)
}
pub(crate) fn compile(raw: &str, part: bool) -> Result<String> {
    if raw.trim().is_empty() || raw.len() > 65536 {
        return Err(Fault::bad("Enter a nonempty template up to 64 KiB."));
    }
    let mut html = String::new();
    let source = if raw.contains("<!-- wp:") {
        if raw.contains("{{") || raw.contains("}}") {
            return Err(Fault::bad("Do not mix template slots and block markup."));
        }
        translate(&blocks::tree(raw)?, &mut html)?;
        html.as_str()
    } else {
        raw
    };
    let safe = themes::clean_template(source, part)?;
    if safe.trim().is_empty() {
        return Err(Fault::bad("No supported template content."));
    }
    Ok(safe)
}
pub fn resolve(db: &Connection, theme: &Active, kind: &str) -> Result<String> {
    resolve_assigned(db, theme, kind, None).map(|(layout, _)| layout)
}

pub(crate) fn resolve_assigned(
    db: &Connection,
    theme: &Active,
    kind: &str,
    assigned: Option<&str>,
) -> Result<(String, bool)> {
    let part = matches!(kind, "header" | "footer");
    for candidate in candidates(kind, theme.wordpress_hierarchy()) {
        // Front-page and privacy-policy precede the normal page lookup;
        // their absence still falls through to the assigned page template.
        if !matches!(candidate, "front" | "privacyPolicy")
            && let Some(layout) = assigned
        {
            return Ok((layout.to_owned(), true));
        }
        let change = selected(db, &theme.slug, slug(candidate))?;
        if let Some(raw) = change.raw
            && let Ok(layout) = compile(&raw, part)
        {
            return Ok((layout, false));
        }
        if let Some(layout) = theme.exact(candidate) {
            return Ok((layout.to_owned(), false));
        }
    }
    Err(Fault::conflict("Missing fallback layout."))
}
fn choices(part: bool) -> &'static [(&'static str, &'static str)] {
    if part { PARTS } else { VIEWS }
}
fn info(c: &Ctx, t: &Active, part: bool, key: &str) -> Result<Value> {
    let title = choices(part)
        .iter()
        .find(|(k, _)| *k == key)
        .ok_or_else(Fault::not_found)?
        .1;
    let change = selected(c.db, &t.slug, key)?;
    let route = if key == "front-page"
        && c.opt("show_on_front", "posts")? == "page"
        && t.wordpress_hierarchy()
    {
        "front-static"
    } else {
        view(key)
    };
    let layout = resolve(c.db, t, route)?;
    let source = if change.raw.is_some() {
        "custom"
    } else {
        "theme"
    };
    let id = format!("{}//{key}", t.slug);
    let ep = if part { "template-parts" } else { "templates" };
    let mut data = json!({
        "id":id,"slug":key,"theme":t.slug,"type":if part{"wp_template_part"}else{"wp_template"},
        "title":{"raw":title,"rendered":esc(title)},"source":source,"origin":"theme",
        "content":{"raw":change.raw.as_deref().unwrap_or(&layout),"rendered":layout},"status":"publish",
        "has_theme_file":t.exact(view(key)).is_some(),"is_custom":false,"author":change.author,
        "modified":change.date(),"version":change.version,"description":"","wpr_theme_revision":t.revision(),
        "_links":{"self":[{"href":format!("{}/wp-json/wp/v2/{ep}/{id}",c.base)}]}
    });
    if part {
        data["area"] = json!(key);
    }
    Ok(data)
}
pub(crate) fn address<'a>(
    theme: &str,
    part: bool,
    parts: &'a [&'a str],
) -> Option<(&'a str, &'a [&'a str])> {
    let (key, tail) = match parts {
        [name, "", key, tail @ ..] | [name, key, tail @ ..]
            if *name == theme && supported(part, key) =>
        {
            (*key, tail)
        }
        [key, tail @ ..] => (*key, tail),
        _ => return None,
    };
    supported(part, key).then_some((key, tail))
}
fn revision(item: &Change, parent: &str) -> Value {
    json!({"id":item.version,"author":item.author,"date":item.date(),
        "source":if item.raw.is_none(){"theme"}else{"custom"},
        "content":{"raw":item.raw},"parent":parent})
}
fn forget_revision(c: &Ctx, r: &Http, t: &Active, key: &str, id: &str) -> Result<Response> {
    if !r.q.flag("force", false)? {
        return Err(Fault::bad(
            "Specify force=true to permanently remove a template revision.",
        ));
    }
    let id = positive(id)?;
    db::atomic(c.db, || {
        let active = themes::active(c.db)?;
        if active.slug != t.slug || active.revision() != t.revision() {
            return Err(Fault::conflict("Active theme changed. Reload."));
        }
        let mut past = history(c.db, &t.slug, key)?;
        let i = past
            .iter()
            .position(|v| v.version == id)
            .ok_or_else(Fault::not_found)?;
        let previous = revision(&past.remove(i), &format!("{}//{key}", t.slug));
        db::set(
            c.db,
            &format!("wpr_design_history:{}:{key}", t.slug),
            &serde_json::to_string(&past).map_err(Fault::internal)?,
        )?;
        Ok(ok(json!({"deleted":true,"previous":previous})))
    })
}
pub fn route(c: &Ctx, r: &Http, part: bool, parts: &[&str]) -> Result<Response> {
    c.require(Role::Administrator)?;
    let theme = themes::active(c.db)?;
    if r.q.text("theme", &theme.slug) != theme.slug
        || r.body.text("theme", &theme.slug) != theme.slug
    {
        return Err(Fault::conflict("Only the active theme can be edited."));
    }
    if r.read() && parts.is_empty() {
        let mut data = Vec::new();
        for &(key, _) in choices(part) {
            if r.q.has("slug") && r.q.text("slug", "") != key
                || part && r.q.has("area") && r.q.text("area", "") != key
            {
                continue;
            }
            let item = info(c, &theme, part, key)?;
            if !r.q.has("source") || item["source"] == r.q.text("source", "") {
                data.push(item);
            }
        }
        return collection(&r.q, data);
    }
    let (key, actions) = match parts {
        [] if !r.is_delete() => (r.body.required("slug", 64)?, &[][..]),
        ["lookup"] if r.read() => (r.q.required("slug", 64)?, &[][..]),
        _ => address(&theme.slug, part, parts).ok_or_else(Fault::not_found)?,
    };
    if !choices(part).iter().any(|(k, _)| *k == key) {
        return Err(Fault::not_found());
    }
    if let ["autosaves", tail @ ..] = actions {
        return working::route(c, r, &theme, key, part, tail);
    }
    if let ["revisions", id] = actions
        && r.is_delete()
    {
        return forget_revision(c, r, &theme, key, id);
    }
    if r.read() {
        return match actions {
            [] => Ok(ok(r.q.project(info(c, &theme, part, key)?)?)),
            ["revisions"] | ["revisions", _] => {
                let parent = format!("{}//{key}", theme.slug);
                let revisions = history(c.db, &theme.slug, key)?
                    .iter()
                    .map(|v| revision(v, &parent))
                    .collect::<Vec<_>>();
                if let Some(id) = actions.get(1) {
                    let id = positive(id)?;
                    return Ok(ok(r.q.project(
                        revisions
                            .into_iter()
                            .find(|v| v["id"] == id)
                            .ok_or_else(Fault::not_found)?,
                    )?));
                }
                collection(&r.q, revisions)
            }
            _ => Err(Fault::not_found()),
        };
    }
    if actions == ["preview"] && !r.is_delete() {
        let normalized = compile(working::input(r)?, part)?;
        return Ok(ok(json!({"rendered":normalized,"saved":false})));
    }
    db::atomic(c.db, || {
        if r.is_delete() {
            if !actions.is_empty() || !r.q.flag("force", false)? {
                return Err(Fault::bad("Reset a template with force=true."));
            }
            let previous = info(c, &theme, part, key)?;
            if previous["source"] != "custom" {
                return Err(Fault::conflict("Nothing to reset."));
            }
            save(c, r, &theme.slug, key, None)?;
            return Ok(ok(json!({"deleted":true,"previous":previous})));
        }
        let raw = match actions {
            [] => {
                if r.body.text("slug", key) != key || r.body.text("status", "publish") != "publish"
                {
                    return Err(Fault::bad(
                        "Use a published override of the selected template.",
                    ));
                }
                Some(working::input(r)?.to_owned())
            }
            ["revisions", id, "restore"] => {
                let version = positive(id)?;
                history(c.db, &theme.slug, key)?
                    .into_iter()
                    .find(|v| v.version == version)
                    .ok_or_else(Fault::not_found)?
                    .raw
            }
            _ => return Err(Fault::not_found()),
        };
        if let Some(text) = &raw {
            compile(text, part)?;
        }
        if actions.is_empty() {
            working::consume(c, r, &theme, key)?;
        }
        save(c, r, &theme.slug, key, raw)?;
        let result = info(c, &theme, part, key)?;
        Ok(if parts.is_empty() {
            created(result)
        } else {
            ok(result)
        })
    })
}
