//! Read-side taxonomy behavior matching the 7.2 REST terms controller and
//! WP_Term_Query. Visibility is resolved before any relationship is returned.
use super::{COLUMNS, FROM, Term, get, listing, post_types};
use crate::{
    auth::Role,
    data::{Data, Page, slug},
    error::{Fault, Result},
    posts,
    query::{self, Filter},
    rest::{Selection, contextual, embedded},
    web::{Ctx, Http, ok, paged},
};
use axum::{
    http::{Method, StatusCode},
    response::Response,
};
use serde_json::{Value, json};
use std::collections::{HashMap, hash_map::Entry};

fn check_post(c: &Ctx, tax: &str, id: i64) -> Result<()> {
    let post = posts::by_id(c.db, id).map_err(|err| {
        if err.0 == StatusCode::NOT_FOUND {
            Fault(
                StatusCode::BAD_REQUEST,
                "rest_post_invalid_id",
                "Invalid post ID.".into(),
            )
        } else {
            err
        }
    })?;
    if !post_types(c, tax).any(|kind| kind == post.kind) || !post.visible(c) {
        let status = if c.user.is_some() {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::UNAUTHORIZED
        };
        return Err(Fault(
            status,
            "rest_forbidden_context",
            "You cannot view terms for this post.".into(),
        ));
    }
    Ok(())
}

const POPULATED: &str = "EXISTS(
    SELECT 1 FROM wp_term_relationships r JOIN wp_posts p ON p.ID=r.object_id
    WHERE r.term_taxonomy_id=x.term_taxonomy_id AND p.post_status='publish'
)";

fn hide_empty(filter: &mut Filter, hierarchy: Option<&str>) {
    if let Some(tax) = hierarchy {
        // Start with assigned terms, then retain their ancestors. UNION also
        // terminates on a cycle. The result still reports *direct* counts.
        filter.one(
            &format!(
                "x.term_id IN (
            WITH RECURSIVE populated(id,tax) AS (
                SELECT x.term_id,x.taxonomy FROM wp_term_taxonomy x
                WHERE x.taxonomy=? AND {POPULATED}
                UNION
                SELECT child.parent,child.taxonomy FROM wp_term_taxonomy child
                JOIN populated ON child.term_id=populated.id AND child.taxonomy=populated.tax
                WHERE child.parent>0
            ) SELECT id FROM populated
        )"
            ),
            tax.to_owned(),
        );
    } else {
        filter.clause(POPULATED);
    }
}

fn slugs(q: &Data) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for raw in q.list("slug")? {
        // Imported slugs use decoded UTF-8. Normalize before explicit order
        // so the first occurrence of each stored slug defines its position.
        let value = slug(&percent_encoding::percent_decode_str(&raw).decode_utf8_lossy());
        if !out.contains(&value) {
            out.push(value);
        }
    }
    Ok(out)
}

pub(crate) fn listing_many(c: &Ctx, taxes: Vec<String>, q: &Data) -> Result<(i64, Vec<Term>)> {
    if taxes.is_empty() {
        return Ok((0, vec![]));
    }
    let hierarchy = match taxes.as_slice() {
        [tax] if c.registry.hierarchical(tax) => Some(tax.as_str()),
        _ => None,
    };
    let mut filter = Filter::default();
    let mut include = q.ids("include")?;
    let exclude = q.ids("exclude")?;
    // Unlike post collections, WP_Term_Query prioritizes a nonempty include.
    if include.is_empty() {
        filter.any("t.term_id NOT IN ({})", exclude);
    } else {
        filter.any("t.term_id IN ({})", include.clone());
    }
    let mut slugs = slugs(q)?;
    filter.any("t.slug IN ({})", slugs.clone());
    filter.search(q.text("search", ""), &["t.slug", "t.name"])?;
    if hierarchy.is_some() && q.has("parent") {
        let parent = q.number("parent", 0)?;
        if parent < 0 {
            return Err(Fault::bad("Expected a nonnegative parent."));
        }
        filter.one("x.parent=?", parent);
    }
    let nonempty = q.flag("hide_empty", false)?;
    let post = q.number("post", 0)?;
    if post != 0 {
        let [tax] = taxes.as_slice() else {
            return Err(Fault::bad("Expected one taxonomy."));
        };
        check_post(c, tax, post)?;
        // Object queries are already assigned. A readable draft can have
        // terms with no *published* posts, even when hide_empty is true.
        filter.one(
            "EXISTS(SELECT 1 FROM wp_term_relationships r
                    WHERE r.term_taxonomy_id=x.term_taxonomy_id AND r.object_id=?)",
            post,
        );
    } else if nonempty {
        hide_empty(&mut filter, hierarchy);
    }
    filter.any("x.taxonomy IN ({})", taxes);
    let direction = query::direction(q, "asc")?;
    if direction == "DESC" {
        include.reverse();
        slugs.reverse();
    }
    let order = match q.text("orderby", "name") {
        "include" => filter.explicit_order("t.term_id", include)?,
        "include_slugs" => filter.explicit_order("t.slug", slugs)?,
        mode => {
            let col = match mode {
                "id" => "t.term_id",
                "name" => "t.name COLLATE NOCASE",
                "slug" => "t.slug",
                "term_group" => "t.term_group",
                "description" => "x.description COLLATE NOCASE",
                "count" => "published_count",
                _ => return Err(Fault::bad("Invalid orderby.")),
            };
            format!("{col} {direction},t.term_id")
        }
    };
    filter.page(c.db, COLUMNS, FROM, &order, Page::new(q)?, Term::row)
}

pub(super) fn read(c: &Ctx, r: &Http, tax: &str, id: Option<i64>) -> Result<Response> {
    let q = &r.q;
    for key in ["context", "search", "orderby", "order"] {
        if q.0.get(key).is_some_and(|value| !value.is_string()) {
            return Err(Fault::bad(format!("Expected string {key}.")));
        }
    }
    if q.only("context", &["view", "embed", "edit"], "view")? == "edit" {
        c.require(Role::Editor)?;
    }
    let embed_up = Selection::from_query(q)?.relation("up");
    let mut parents = HashMap::new();
    let mut render = |term: Term| -> Result<Value> {
        let mut item = term.json(c);
        if embed_up && item["_links"].get("up").is_some() {
            // One-hop embeds only. Siblings on this page share a parent lookup.
            let parent = match parents.entry(term.parent) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    entry.insert(embedded("term", get(c.db, tax, term.parent)?.json(c)))
                }
            };
            item["_embedded"]["up"] = json!([parent]);
        }
        Ok(contextual(q, "term", item))
    };
    if let Some(id) = id {
        return Ok(ok(q.project(render(get(c.db, tax, id)?)?)?));
    }
    let (total, items) = listing(c, tax, q)?;
    let data = if r.method == Method::HEAD {
        vec![]
    } else {
        items.into_iter().map(render).collect::<Result<_>>()?
    };
    paged(q, Page::new(q)?, total, data)
}
