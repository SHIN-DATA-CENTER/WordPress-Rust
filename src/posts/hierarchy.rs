//! Page path lookup, name allocation and reparenting for the native post store.
use super::{Post, by_id};
use crate::{
    data::slug,
    error::{Fault, Result},
    web::Ctx,
};
use rusqlite::{Connection, OptionalExtension, params};

/// A single, unqualified slug may have several equally valid child pages.
/// Keep the native root post/page first, allow a unique historical shorthand,
/// and never choose an arbitrary cousin when the name is ambiguous.
pub fn by_slug(db: &Connection, name: &str) -> Result<Post> {
    let mut query = db.prepare_cached(
        "SELECT ID,post_type='page' AND post_parent<>0 AS nested FROM wp_posts
         WHERE post_name=? AND post_type IN ('post','page') AND post_status='publish'
         ORDER BY nested,ID LIMIT 2",
    )?;
    let matches = query
        .query_map([name], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    match matches.as_slice() {
        [(id, false), ..] | [(id, true)] => by_id(db, *id),
        _ => Err(Fault::not_found()),
    }
}

/// Follow the whole public chain, never just the final segment. Handles
/// forward-mapped IDs and repeated slugs at different depths in O(depth).
pub(crate) fn page_by_path(db: &Connection, path: &str) -> Result<Option<Post>> {
    let mut parent = 0;
    let mut query = db.prepare_cached(
        "SELECT ID FROM wp_posts WHERE post_type='page' AND post_status='publish'
         AND post_parent=? AND post_name=?",
    )?;
    for (depth, part) in path.trim_matches('/').split('/').enumerate() {
        if part.is_empty() || depth >= 64 {
            return Ok(None);
        }
        let Some(id) = query
            .query_row(params![parent, part], |row| row.get::<_, i64>(0))
            .optional()?
        else {
            return Ok(None);
        };
        parent = id;
    }
    Ok(Some(by_id(db, parent)?))
}

pub fn unique_slug(db: &Connection, desired: &str, id: i64) -> Result<String> {
    unique_slug_registered(
        db,
        &crate::extensions::Registry::load(db)?,
        "post",
        0,
        desired,
        id,
    )
}
pub(crate) fn unique_slug_registered(
    db: &Connection,
    registry: &crate::extensions::Registry,
    kind: &str,
    parent: i64,
    desired: &str,
    id: i64,
) -> Result<String> {
    let mut root = slug(desired);
    if root.is_empty() {
        root = "untitled".into()
    }
    let reserved = [
        "wp-json",
        "wp-admin",
        "sites",
        "assets",
        "feed",
        "category",
        "tag",
        "comments",
        "author",
        "page",
        "search",
        "healthz",
        "wp-content",
    ];
    // Pages share names with siblings (and sibling attachments), not cousins.
    // Root pages and posts still share an unprefixed route on native sites.
    let query = match kind {
        "page" => {
            "SELECT EXISTS(SELECT 1 FROM wp_posts WHERE post_name=?1 AND ID<>?2 AND (
            (post_type IN ('page','attachment') AND post_parent=?3) OR
            (?3=0 AND post_type='post')))"
        }
        "post" => {
            "SELECT EXISTS(SELECT 1 FROM wp_posts WHERE post_name=?1 AND ID<>?2 AND
            (post_type IN ('post','attachment') OR (post_type='page' AND post_parent=?3)))"
        }
        _ => "SELECT EXISTS(SELECT 1 FROM wp_posts WHERE post_name=?1 AND ID<>?2 )",
    };
    let archive_roots = if kind == "post" || kind == "page" && parent == 0 {
        Some(crate::terms::bases::reserved_roots(db)?)
    } else {
        None
    };
    let mut occupied = db.prepare_cached(query)?;
    for i in 1..=10000 {
        let s = if i == 1 {
            root.clone()
        } else {
            format!("{root}-{i}")
        };
        if reserved.contains(&s.as_str())
            || registry.reserved(&s)
            || archive_roots
                .as_ref()
                .is_some_and(|roots| roots.contains(&s))
        {
            continue;
        }
        let taken = if matches!(kind, "post" | "page") {
            occupied.query_row(
                params![s, id, if kind == "page" { parent } else { 0 }],
                |row| row.get::<_, bool>(0),
            )?
        } else {
            occupied.query_row(params![s, id], |row| row.get::<_, bool>(0))?
        };
        if !taken {
            return Ok(s);
        }
    }
    Err(Fault::conflict("Could not allocate a unique slug."))
}
/// The caller deletes the parent first in the same transaction. Its old name
/// is then available for a child. Resolve collisions one sibling at a time.
pub(super) fn promote(c: &Ctx, old: &Post) -> Result<()> {
    let mut query = c.db.prepare(
        "SELECT ID,post_name FROM wp_posts WHERE post_parent=? AND post_type='page' ORDER BY ID",
    )?;
    let children = query
        .query_map([old.id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, name) in children {
        let slug = unique_slug_registered(c.db, &c.registry, "page", old.parent, &name, id)?;
        c.db.execute("UPDATE wp_posts SET post_parent=?,post_name=?,version=version+1,post_modified=CURRENT_TIMESTAMP WHERE ID=?",params![old.parent,slug,id])?;
    }
    c.db.execute(
        "UPDATE wp_posts SET post_parent=?,version=version+1 WHERE post_parent=?",
        params![old.parent, old.id],
    )?;
    Ok(())
}
