//! WordPress collection filtering. Only known columns and operators become SQL.
use crate::{
    data::Data,
    error::{Fault, Result},
    query::{self, Filter},
    terms,
    web::Ctx,
};
use rusqlite::{Connection, params_from_iter, types::Value};
use std::collections::BTreeSet;

fn descendants(db: &Connection, tax: &str, ids: Vec<i64>) -> Result<Vec<i64>> {
    let marks = vec!["?"; ids.len()].join(",");
    let sql=format!("WITH RECURSIVE subtree(id) AS (
        SELECT term_id FROM wp_term_taxonomy WHERE taxonomy=? AND term_id IN ({marks})
        UNION SELECT x.term_id FROM wp_term_taxonomy x JOIN subtree ON x.parent=subtree.id WHERE x.taxonomy=?
        ) SELECT id FROM subtree LIMIT 1001");
    let mut all: BTreeSet<i64> = ids.iter().copied().collect();
    let args = std::iter::once(Value::Text(tax.into()))
        .chain(ids.into_iter().map(Value::Integer))
        .chain(std::iter::once(Value::Text(tax.into())));
    let mut st = db.prepare(&sql)?;
    for row in st.query_map(params_from_iter(args), |r| r.get::<_, i64>(0))? {
        all.insert(row?);
        if all.len() > 1000 {
            return Err(Fault::bad(
                "A taxonomy query expands to more than 1000 terms.",
            ));
        }
    }
    Ok(all.into_iter().collect())
}

fn taxonomy(c: &Ctx, q: &Data, tax: &str, exclude: bool) -> Result<Option<Filter>> {
    let mut key = terms::route_name(tax).to_owned();
    if exclude {
        key.push_str("_exclude");
    }
    let nested = format!("{key}[terms]");
    let op = format!("{key}[operator]");
    let children = format!("{key}[include_children]");
    if q.has(&key) && (q.has(&nested) || q.has(&op) || q.has(&children)) {
        return Err(Fault::bad(
            "Use simple or structured taxonomy filters, not both.",
        ));
    }
    let mut ids = q.ids(if q.has(&nested) { &nested } else { &key })?;
    // Don't silently widen a malformed query. The earlier Rust client
    // spelling IN remains an alias for the WordPress include operator OR.
    let prefix = format!("{key}[");
    if q.0.keys().any(|name| {
        name.starts_with(&prefix)
            && name != &nested
            && (name != &op || exclude)
            && (name != &children || !c.registry.hierarchical(tax))
    }) {
        return Err(Fault::bad("Unsupported taxonomy query field."));
    }
    let require_all = match q.0.get(&op) {
        None => false,
        Some(value) => match value.as_str() {
            Some("AND") => true,
            Some("OR" | "IN") => false,
            _ => return Err(Fault::bad("Invalid taxonomy inclusion operator.")),
        },
    };
    let expand = q.flag(&children, false)?;
    if ids.is_empty() {
        return Ok(None);
    }
    if expand {
        ids = descendants(c.db, tax, ids)?;
    }
    let mut clause = Filter::default();
    if !exclude && let Some(spec) = c.registry.taxonomies.get(tax) {
        clause.any("post_type IN ({})", spec.types.clone());
    }
    clause.terms(tax, ids, exclude, require_all);
    Ok(Some(clause))
}

pub(super) fn filters(f: &mut Filter, c: &Ctx, q: &Data, attachment: bool) -> Result<()> {
    for (k, sql) in [
        ("parent", "post_parent IN ({})"),
        ("parent_exclude", "post_parent NOT IN ({})"),
    ] {
        let ids = q
            .list(k)?
            .iter()
            .map(|raw| {
                raw.parse::<i64>()
                    .ok()
                    .filter(|v| *v >= 0)
                    .ok_or_else(|| Fault::bad("Expected nonnegative parent IDs."))
            })
            .collect::<Result<Vec<_>>>()?;
        f.any(sql, ids);
    }
    let allowed = ["post_title", "post_content", "post_excerpt"];
    let names = q.list("search_columns")?;
    let mut cols = Vec::new();
    for name in &names {
        if !allowed.contains(&name.as_str()) {
            return Err(Fault::bad("Invalid search_columns."));
        }
        if !cols.contains(&name.as_str()) {
            cols.push(name.as_str());
        }
    }
    if cols.is_empty() {
        cols.extend(allowed);
        if attachment {
            cols.push("(SELECT filename FROM media WHERE attachment=wp_posts.ID)");
        }
    }
    // WP_REST_Posts_Controller::get_items sets WP_Query's exact flag.
    // This is a scalar enum, not a column list or a phrase-search switch.
    let exact = match q.0.get("search_semantics") {
        None => false,
        Some(v) if v.as_str() == Some("exact") => true,
        _ => return Err(Fault::bad("Invalid search_semantics.")),
    };
    f.search_posts(q.text("search", ""), &cols, exact)?;
    let or = q.only("tax_relation", &["OR", "AND"], "AND")? == "OR";
    let mut group = Filter::default();
    for tax in ["category", "post_tag"]
        .into_iter()
        .chain(c.registry.taxonomies.keys().map(String::as_str))
    {
        for exclude in [false, true] {
            if let Some(clause) = taxonomy(c, q, tax, exclude)? {
                group.group(clause, false);
            }
        }
    }
    f.group(group, or);
    Ok(())
}

pub(super) fn order(f: &mut Filter, q: &Data) -> Result<String> {
    let dir = query::direction(q, "desc")?;
    let order = match q.text("orderby", "date") {
        "date" => "post_date",
        "modified" => "post_modified",
        "id" => "ID",
        "title" => "post_title COLLATE NOCASE",
        "slug" => "post_name",
        "author" => "post_author",
        "menu_order" => "menu_order",
        "parent" => "post_parent",
        "include" => return f.explicit_order("ID", q.ids("include")?),
        "include_slugs" => return f.explicit_order("post_name", q.list("slug")?),
        "relevance" => {
            let needle = q.required("search", 500)?;
            return Ok(f.relevance(needle, dir));
        }
        _ => return Err(Fault::bad("Invalid orderby.")),
    };
    Ok(format!("{order} {dir},ID {dir}"))
}
