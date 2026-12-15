//! Native permalink templates based on wp-includes/link-template.php.
//! All paths are server-generated; no configuration value may supply a scheme or host.
use crate::{
    data::positive,
    db,
    error::{Fault, Result},
    posts::{self, Post},
    terms, users,
    web::Ctx,
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use rusqlite::{Connection, OptionalExtension, params};

const PATH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'/')
    .remove(b'.')
    .remove(b'~');
pub const TOKENS: &[&str] = &[
    "%year%",
    "%monthnum%",
    "%day%",
    "%hour%",
    "%minute%",
    "%second%",
    "%post_id%",
    "%postname%",
    "%category%",
    "%author%",
];
pub fn validate(s: &str) -> Result<()> {
    if s.is_empty() {
        return Ok(());
    }
    if !s.starts_with('/') || s.contains("//") || s.len() > 200 {
        return Err(Fault::bad("Invalid permalink path."));
    }
    let segments = s.trim_matches('/').split('/').collect::<Vec<_>>();
    if !matches!(segments.last(), Some(&"%postname%" | &"%post_id%")) {
        return Err(Fault::bad(
            "End the permalink with %postname% or %post_id%.",
        ));
    }
    if matches!(
        segments[0],
        "wp-json"
            | "sites"
            | "wp-admin"
            | "assets"
            | "wp-content"
            | "feed"
            | "category"
            | "tag"
            | "page"
            | "author"
    ) {
        return Err(Fault::bad("Reserved permalink prefix."));
    }
    for part in segments {
        if !TOKENS.contains(&part)
            && !part
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
        {
            return Err(Fault::bad("Use supported whole-segment permalink tags."));
        }
    }
    Ok(())
}
fn chain(db: &Connection, p: &Post) -> Result<Option<String>> {
    let mut path = vec![p.slug.clone()];
    let mut id = p.parent;
    while id != 0 {
        if path.len() >= 64 {
            return Err(Fault::conflict("Page hierarchy too deep."));
        }
        // Project links without reading entire ancestor article bodies.
        let parent:Option<(String,i64)>=db.query_row(
            "SELECT post_name,post_parent FROM wp_posts WHERE ID=? AND post_type='page' AND post_status='publish'",
            [id],|row|Ok((row.get(0)?,row.get(1)?))
        ).optional()?;
        let Some((slug, parent_id)) = parent else {
            return Ok(None);
        };
        path.push(slug);
        id = parent_id;
    }
    path.reverse();
    Ok(Some(path.join("/")))
}
fn category(db: &Connection, p: &Post) -> Result<String> {
    let id = terms::relationships(db, p.id, "category")?
        .into_iter()
        .min()
        .unwrap_or(positive(&db::opt(db, "default_category", "1")?)?);
    terms::ancestry(db, "category", id)
}
pub fn relative(c: &Ctx, p: &Post) -> Result<String> {
    if c.registry.types.contains_key(&p.kind) && p.status == "publish" {
        return Ok(format!("/{}/{}/", p.kind, p.slug));
    }
    if p.kind == "attachment" {
        return Ok(format!("/?attachment_id={}", p.id));
    }
    let structure = c.opt("permalink_structure", "/%postname%/")?;
    if p.status != "publish"
        || p.slug.is_empty()
        || structure.is_empty()
        || !matches!(p.kind.as_str(), "post" | "page")
    {
        return Ok(format!(
            "/?{}={}",
            if p.kind == "page" { "page_id" } else { "p" },
            p.id
        ));
    }
    if p.kind == "page" {
        if c.opt("show_on_front", "posts")? == "page"
            && c.opt("page_on_front", "0")? == p.id.to_string()
        {
            return Ok("/".into());
        }
        let Some(chain) = chain(c.db, p)? else {
            // Never flatten an invisible ancestor into an unrelated visible path.
            return Ok(format!("/?page_id={}", p.id));
        };
        return Ok(format!(
            "/{}{}",
            chain,
            if structure.ends_with('/') { "/" } else { "" }
        ));
    }
    validate(&structure)?;
    let dt = c.clock.zone.local(&p.date)?;
    let mut v = structure
        .replace("%postname%", &p.slug)
        .replace("%post_id%", &p.id.to_string());
    for (key, spec) in [
        ("%year%", "%Y"),
        ("%monthnum%", "%m"),
        ("%day%", "%d"),
        ("%hour%", "%H"),
        ("%minute%", "%M"),
        ("%second%", "%S"),
    ] {
        if v.contains(key) {
            v = v.replace(key, &dt.format(spec).to_string())
        }
    }
    if v.contains("%category%") {
        v = v.replace("%category%", &category(c.db, p)?)
    }
    if v.contains("%author%") {
        v = v.replace("%author%", &users::get(c.db, p.author)?.slug)
    }
    Ok(v)
}
pub(crate) fn archive_path(resource: &str, slug: &str) -> String {
    format!(
        "/{}/{}/",
        utf8_percent_encode(resource, PATH),
        utf8_percent_encode(slug, PATH)
    )
}
pub(crate) fn archive_url(c: &Ctx, resource: &str, slug: &str) -> String {
    format!("{}{}", c.base, archive_path(resource, slug))
}
pub fn link(c: &Ctx, p: &Post) -> Result<String> {
    let path = relative(c, p)?;
    if path.starts_with("/?") {
        return Ok(format!("{}{path}", c.base));
    }
    Ok(format!("{}{}", c.base, utf8_percent_encode(&path, PATH)))
}
pub fn remember(db: &Connection, id: i64, old: &str) -> Result<()> {
    if old.starts_with("/?") || old == "/" {
        return Ok(());
    }
    db.execute("INSERT INTO wp_postmeta(post_id,meta_key,meta_value) SELECT ?1,'_wpr_old_path',?2 WHERE NOT EXISTS(SELECT 1 FROM wp_postmeta WHERE post_id=?1 AND meta_key='_wpr_old_path' AND meta_value=?2)",params![id,old.trim_matches('/')])?;
    Ok(())
}
/// Capture old public URLs in the same transaction as a page move or removal.
/// A canonical path always takes precedence if it is reused later.
pub(crate) fn remember_descendants(c: &Ctx, p: &Post) -> Result<()> {
    if c.opt("permalink_structure", "/%postname%/")?.is_empty() {
        return Ok(());
    }
    let Some(prefix) = chain(c.db, p)? else {
        return Ok(());
    };
    c.db.execute(
        "WITH RECURSIVE children(id,path,depth) AS (
             SELECT ?1,?2,0 UNION ALL SELECT p.ID,children.path||'/'||p.post_name,depth+1
             FROM children JOIN wp_posts p ON p.post_parent=children.id
             WHERE p.post_type='page' AND p.post_status='publish' AND depth<63)
         INSERT INTO wp_postmeta(post_id,meta_key,meta_value)
         SELECT id,'_wpr_old_path',path FROM children WHERE depth>0 AND NOT EXISTS(
             SELECT 1 FROM wp_postmeta m WHERE m.post_id=children.id AND m.meta_key='_wpr_old_path' AND m.meta_value=children.path)",
        params![p.id,prefix])?;
    Ok(())
}

/// The caller sends a canonical redirect only to a freshly constructed local permalink.
pub fn resolve(c: &Ctx, path: &str) -> Result<Option<(Post, bool)>> {
    let path = path.trim_matches('/');
    let tail = path.rsplit('/').next().unwrap_or("");
    let mut candidates = vec![];
    if let Some((kind, name)) = path.split_once('/')
        && c.registry.types.contains_key(kind)
        && !name.contains('/')
    {
        if let Some(id)=c.db.query_row("SELECT ID FROM wp_posts WHERE post_type=? AND post_name=? AND post_status='publish'",rusqlite::params![kind,name],|r|r.get::<_,i64>(0)).optional()? {
            return Ok(Some((posts::get(c.db,kind,id)?,false)));
        }
        let old=c.db.query_row("SELECT p.ID FROM wp_postmeta m JOIN wp_posts p ON p.ID=m.post_id WHERE m.meta_key='_wpr_old_path' AND m.meta_value=? AND p.post_status='publish' AND p.post_type=? ORDER BY m.meta_id DESC LIMIT 1",rusqlite::params![path,kind],|r|r.get::<_,i64>(0)).optional()?;
        return old
            .map(|id| Ok((posts::get(c.db, kind, id)?, true)))
            .transpose();
    }
    if let Some(page) = posts::page_by_path(c.db, path)? {
        let redirect = relative(c, &page)?.trim_matches('/') != path;
        return Ok(Some((page, redirect)));
    }
    if let Ok(id) = positive(tail)
        && let Ok(p) = posts::get(c.db, "post", id)
        && p.status == "publish"
    {
        candidates.push(p)
    }
    if let Ok(p) = posts::by_slug(c.db, tail) {
        candidates.push(p)
    }
    for p in &candidates {
        if relative(c, p)?.trim_matches('/') == path {
            return Ok(Some((p.clone(), false)));
        }
    }
    if !path.contains('/')
        && let Some(p) = candidates.into_iter().find(|p| p.slug == path)
    {
        return Ok(Some((p, true)));
    }
    let old=c.db.query_row("SELECT p.ID FROM wp_postmeta m JOIN wp_posts p ON p.ID=m.post_id WHERE m.meta_key='_wpr_old_path' AND m.meta_value=? AND p.post_status='publish' AND p.post_type IN ('post','page') ORDER BY m.meta_id DESC LIMIT 1",[path],|r|r.get::<_,i64>(0)).optional()?;
    old.map(|id| Ok((posts::by_id(c.db, id)?, true)))
        .transpose()
}
