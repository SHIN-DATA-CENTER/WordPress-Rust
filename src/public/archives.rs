//! Additional archive routes after exact page, post and historical URL matches.
//! See wp-includes/class-wp-rewrite.php and get_search_link() in link-template.php.
use super::{
    Ctx, Data, Fault, Http, Response, Result, archive, dates, positive, posts, search_order,
};
use rusqlite::OptionalExtension;

pub(super) fn split_paging<'a>(root: &'a str, q: &mut Data) -> Result<&'a str> {
    if let Some((prefix, tail)) = root.rsplit_once("/page/")
        && tail.bytes().all(|b| b.is_ascii_digit())
    {
        let n = positive(tail).map_err(|_| Fault::not_found())?;
        q.set("page", n);
        return Ok(prefix);
    }
    Ok(root)
}

// At this point web::dispatch has already decoded UTF-8 and percent escapes.
// Core's get_search_link leaves slashes in the path and encodes spaces as +.
// Rebuild links from normalized query arguments; never echo a path as an href.
pub(super) fn search(root: &str) -> Result<Option<String>> {
    let Some(text) = root.strip_prefix("search/") else {
        return Ok(None);
    };
    if text.is_empty() || text.len() > 500 || text.chars().any(char::is_control) {
        return Err(Fault::not_found());
    }
    Ok(Some(text.replace('+', " ")))
}

pub(super) fn author_info(c: &Ctx, slug: &str) -> Result<(i64, String)> {
    c.db.query_row(
        "SELECT ID,display_name FROM wp_users WHERE user_nicename=?",
        [slug],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(Fault::not_found)
}

pub(super) fn author(c: &Ctx, q: &mut Data, slug: &str) -> Result<Response> {
    let (id, name) = author_info(c, slug)?;
    q.set("author", id);
    if posts::listing_preview(c, "any", q)?.0 == 0 {
        return Err(Fault::not_found());
    }
    archive(
        c,
        q,
        &name,
        "any",
        &crate::permalink::archive_path("author", slug),
        "author",
        None,
    )
}

pub(super) fn fallback(c: &Ctx, r: &Http, q: &mut Data, path: &str) -> Result<Response> {
    let base = split_paging(path, q)?;
    if let Some(text) = search(base)? {
        let kind = if r.q.has("post_type") {
            let kind = r.q.text("post_type", "");
            if !c.registry.public(kind) {
                return Err(Fault::not_found());
            }
            q.set("post_type", kind);
            kind
        } else {
            "any"
        };
        q.set("search", text.as_str());
        search_order(q, &r.q);
        return archive(c, q, &format!("Search: {text}"), kind, "/", "search", None);
    }
    if let Some(slug) = base.strip_prefix("author/").filter(|s| !s.contains('/')) {
        return author(c, q, slug);
    }
    if let Some(name) = c.registry.types.get(base) {
        return archive(c, q, name, base, &format!("/{base}/"), "archive", None);
    }
    let parts = base.split('/').collect::<Vec<_>>();
    dates::range(c, q, &parts)?;
    if r.q.has("s") {
        q.set("search", r.q.text("s", ""));
        search_order(q, &r.q);
    }
    archive(c, q, base, "post", &format!("/{base}/"), "date", None)
}
