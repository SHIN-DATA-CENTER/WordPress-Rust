//! One builder and resolver for taxonomy archives in public HTML, feeds,
//! generated navigation, REST and sitemaps. Slugs in this store are unique
//! per taxonomy, so the older flat leaf URL is still an unambiguous alias.
use super::{Connection, Ctx, Data, Fault, Result, Term, bases, by_slug, get, params, route_name};
use crate::{extensions::Registry, permalink};

/// Return the root-to-leaf chain. Never cross taxonomy boundaries, including
/// when an imported parent is dangling. A bound also stops corrupt cycles.
pub(crate) fn ancestry(db: &Connection, tax: &str, id: i64) -> Result<String> {
    let mut stmt = db.prepare_cached(
        "WITH RECURSIVE family(slug,parent,depth) AS (
            SELECT t.slug,x.parent,0 FROM wp_term_taxonomy x JOIN wp_terms t USING(term_id)
              WHERE x.taxonomy=?1 AND x.term_id=?2
            UNION ALL
            SELECT t.slug,x.parent,f.depth+1 FROM family f
              JOIN wp_term_taxonomy x ON x.term_id=f.parent AND x.taxonomy=?1
              JOIN wp_terms t ON t.term_id=x.term_id
              WHERE f.parent>0 AND f.depth<64
        ) SELECT slug,parent FROM family ORDER BY depth DESC",
    )?;
    let mut rows = stmt.query(params![tax, id])?;
    let mut chain = String::new();
    while let Some(row) = rows.next()? {
        let slug: String = row.get(0)?;
        if chain.is_empty() && row.get::<_, i64>(1)? != 0 {
            return Err(Fault::conflict("Incomplete or cyclic taxonomy hierarchy."));
        }
        if slug.is_empty() || slug.contains('/') || matches!(slug.as_str(), "." | "..") {
            return Err(Fault::conflict("Invalid taxonomy path component."));
        }
        if !chain.is_empty() {
            chain.push('/');
        }
        chain.push_str(&slug);
    }
    if chain.is_empty() {
        return Err(Fault::not_found());
    }
    Ok(chain)
}

pub(crate) fn term_path(
    db: &Connection,
    registry: &Registry,
    tax: &str,
    id: i64,
    parent: i64,
    leaf: &str,
) -> String {
    // A malformed imported tree cannot manufacture a different parent's URL.
    // The exact unique leaf remains usable even if the full chain is invalid.
    let path = if parent > 0 && registry.hierarchical(tax) {
        ancestry(db, tax, id).ok()
    } else {
        None
    };
    permalink::archive_path(&bases::prefix(db, tax), path.as_deref().unwrap_or(leaf))
}

impl Term {
    pub(crate) fn archive_path(&self, c: &Ctx) -> String {
        term_path(
            c.db,
            &c.registry,
            &self.tax,
            self.id,
            self.parent,
            &self.slug,
        )
    }

    pub(crate) fn archive_link(&self, c: &Ctx) -> String {
        format!("{}{}", c.base, self.archive_path(c))
    }

    /// Public archives include descendants; REST's direct categories=ID
    /// filter remains exact unless the caller requests include_children.
    pub(crate) fn archive_filter(&self, c: &Ctx, q: &mut Data) -> &'static str {
        let key = route_name(&self.tax);
        if c.registry.hierarchical(&self.tax) {
            q.set(&format!("{key}[terms]"), self.id);
            q.set(&format!("{key}[include_children]"), true);
        } else {
            q.set(key, self.id);
        }
        if c.registry.taxonomies.contains_key(&self.tax) {
            "any"
        } else {
            "post"
        }
    }
}

pub(crate) fn by_archive_slug(c: &Ctx, tax: &str, raw: &str) -> Result<Option<Term>> {
    let path = raw.trim_matches('/');
    let Some(leaf) = path.rsplit('/').next().filter(|slug| !slug.is_empty()) else {
        return Ok(None);
    };
    let Some(id) = by_slug(c.db, tax, leaf)? else {
        return Ok(None);
    };
    if path != leaf
        && (!c.registry.hierarchical(tax) || !ancestry(c.db, tax, id).is_ok_and(|v| v == path))
    {
        return Ok(None);
    }
    get(c.db, tax, id).map(Some)
}

/// Prefer a complete real term path, even if its last two slugs happen
/// to be page/N. Otherwise accept page/N as an archive pagination suffix.
pub(crate) fn archive_at(c: &Ctx, root: &str) -> Result<Option<(Term, Option<i64>)>> {
    let Some((base, tail)) = root.split_once('/') else {
        return Ok(None);
    };
    let (tax, tail) = match base {
        "category" => ("category", tail),
        "tag" => ("post_tag", tail),
        other if c.registry.taxonomies.contains_key(other) => (other, tail),
        _ => match bases::custom(c.db, root)? {
            Some(found) => found,
            None => return Ok(None),
        },
    };
    if let Some(term) = by_archive_slug(c, tax, tail)? {
        return Ok(Some((term, None)));
    }
    if let Some((before, n)) = tail.rsplit_once("/page/")
        && let Ok(page) = n.parse::<i64>()
        && page > 0
        && let Some(term) = by_archive_slug(c, tax, before)?
    {
        return Ok(Some((term, Some(page))));
    }
    Err(Fault::not_found())
}
