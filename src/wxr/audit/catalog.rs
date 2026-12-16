//! Export catalogs include entries that no published post currently uses.
//! Compare the source definitions, not only the relationships we can find.
use super::super::TERM_TAGS;
use super::{
    Checks, Element, Fault, Import, Result, WP, children, field, integer, lookup, meta, normalized,
    retained,
};
use crate::{db, posts, terms};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Default, Serialize)]
pub(super) struct Counts {
    source_authors: usize,
    checked_authors: usize,
    implicit_authors: usize,
    source_terms: usize,
    checked_terms: usize,
    terms_without_ids: usize,
    source_assignments: usize,
    implicit_categories: usize,
}

#[derive(Default, Serialize, PartialEq)]
pub(super) struct Differences {
    missing_authors: usize,
    shared_author_targets: usize,
    author_placeholder_changes: usize,
    author_profile_changes: usize,
    missing_terms: usize,
    shared_term_targets: usize,
    term_identifier_changes: usize,
    term_definition_changes: usize,
    term_parent_changes: usize,
    term_metadata_changes: usize,
    missing_term_links: usize,
    extra_term_links: usize,
    term_order_changes: usize,
    post_format_changes: usize,
}

fn unique(node: Element, keys: &[&'static str]) -> Result<()> {
    if keys.iter().any(|k| children(node, Some(WP), k).count() > 1) {
        return Err(Fault::bad("Ambiguous author or term definition."));
    }
    Ok(())
}

fn authors(state: &mut Import<'_>, root: Element, out: &mut Checks) -> Result<()> {
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    let mut targets = HashSet::new();
    let count = &mut out.catalog;
    let diff = &mut out.differences.catalog;
    // Check both explicit definitions and the placeholders created by the
    // importer for items with an undeclared creator or no creator at all.
    let mut check = |state: &Import<'_>,
                     login: &str,
                     display: &str,
                     email: &str|
     -> Result<Option<i64>> {
        let Some(id) = lookup(state, "author", login)? else {
            diff.missing_authors += 1;
            return Ok(None);
        };
        count.checked_authors += 1;
        if !targets.insert(id) {
            diff.shared_author_targets += 1;
        }
        let generated = format!(
            "wxr-{}",
            &crate::auth::digest(&format!("{}\0{login}", state.source))[..16]
        );
        // Compare the non-signing-in marker in SQL, never read credentials.
        let (placeholder,display_matches):(bool,bool)=state.db.query_row(
            "SELECT user_login=? AND user_email=? AND role='subscriber' AND user_pass='!disabled-wxr',display_name=?
             FROM wp_users WHERE ID=?",
            params![generated,format!("{generated}@example.invalid"),display,id],
            |r|Ok((r.get(0)?,r.get(1)?)))?;
        diff.author_placeholder_changes += usize::from(!placeholder);
        let mut query=state.db.prepare_cached(
            "SELECT meta_key,meta_value FROM wp_usermeta WHERE user_id=? AND meta_key IN ('wxr_login','wxr_email')
             ORDER BY umeta_id LIMIT 3")?;
        let identity = query
            .query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        diff.author_profile_changes += usize::from(
            !display_matches
                || identity
                    != [
                        ("wxr_login".to_owned(), login.to_owned()),
                        ("wxr_email".to_owned(), email.to_owned()),
                    ],
        );
        Ok(Some(id))
    };
    for n in children(root, Some(WP), "author") {
        unique(
            n,
            &[
                "author_id",
                "author_login",
                "author_display_name",
                "author_email",
            ],
        )?;
        let old = integer(n, "author_id")?;
        let login = field(n, "author_login");
        if login.is_empty() || !names.insert(login.clone()) || (old != 0 && !ids.insert(old)) {
            return Err(Fault::bad("Repeated or missing author identity."));
        }
        count.source_authors += 1;
        let label = field(n, "author_display_name");
        let display = if label.trim().is_empty() {
            &login
        } else {
            &label
        };
        if let Some(id) = check(state, &login, display, &field(n, "author_email"))?
            && old > 0
        {
            state.by_author_id.insert(old, id);
        }
    }
    for n in children(root, None, "item") {
        if children(n, Some(super::DC), "creator").count() > 1 {
            return Err(Fault::bad("Ambiguous creator."));
        }
        let login = super::value(n, Some(super::DC), "creator");
        let (login, display) = if login.is_empty() {
            ("wpr-unattributed", "Imported author")
        } else {
            (login.as_str(), login.as_str())
        };
        if names.insert(login.into()) {
            count.implicit_authors += 1;
            check(state, login, display, "")?;
        }
    }
    Ok(())
}

fn term_info(raw: &str, label: &str) -> (String, String) {
    let name = if label.is_empty() { raw } else { label };
    let mut slug = normalized(raw);
    if slug.is_empty() {
        slug = normalized(name)
    }
    if slug.is_empty() {
        slug = format!("term-{}", &crate::auth::digest(name)[..12])
    }
    (name.into(), slug)
}

pub(super) fn definitions(state: &mut Import<'_>, root: Element, out: &mut Checks) -> Result<()> {
    authors(state, root, out)?;
    let count = &mut out.catalog;
    let diff = &mut out.differences.catalog;
    let mut seen = HashSet::new();
    let mut targets = HashSet::new();
    for [tag, kind, slug_key, name_key, description_key, parent_key] in TERM_TAGS {
        for n in children(root, Some(WP), tag) {
            unique(
                n,
                &[
                    "term_id",
                    "term_taxonomy",
                    slug_key,
                    name_key,
                    description_key,
                    parent_key,
                ],
            )?;
            let taxonomy = if kind.is_empty() {
                field(n, "term_taxonomy")
            } else {
                kind.into()
            };
            let old = integer(n, "term_id")?;
            let (name, slug) = term_info(&field(n, slug_key), &field(n, name_key));
            count.source_terms += 1;
            let expected = terms::by_slug(state.db, &taxonomy, &slug)?;
            let id = if old == 0 {
                count.terms_without_ids += 1;
                expected
            } else {
                if !seen.insert(old) {
                    return Err(Fault::bad("Repeated term ID."));
                }
                lookup(state, "term", &old.to_string())?
            };
            let Some(id) = id else {
                diff.missing_terms += 1;
                continue;
            };
            if !targets.insert(id) {
                diff.shared_term_targets += 1
            }
            let row=state.db.query_row(
                "SELECT t.name,t.slug,x.description,x.parent FROM wp_terms t JOIN wp_term_taxonomy x ON x.term_id=t.term_id
                 WHERE t.term_id=? AND x.taxonomy=?",
                params![id,taxonomy],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,i64>(3)?))).optional()?;
            let Some((stored_name, stored_slug, description, parent)) = row else {
                diff.missing_terms += 1;
                continue;
            };
            count.checked_terms += 1;
            diff.term_identifier_changes +=
                usize::from(expected != Some(id) || stored_slug != slug);
            diff.term_definition_changes +=
                usize::from(stored_name != name || description != field(n, description_key));
            let parent_slug = normalized(&field(n, parent_key));
            let expected_parent = if parent_slug.is_empty() {
                Some(0)
            } else {
                terms::by_slug(state.db, &taxonomy, &parent_slug)?
            };
            diff.term_parent_changes +=
                usize::from(expected_parent != Some(parent) || id == parent);
            diff.term_metadata_changes +=
                usize::from(retained(state.db, "termmeta", id)? != meta(n, "termmeta"));
        }
    }
    Ok(())
}

pub(super) fn relationships(
    state: &Import<'_>,
    out: &mut Checks,
    item: Element,
    id: i64,
    kind: &str,
    format: &str,
) -> Result<()> {
    let count = &mut out.catalog;
    let diff = &mut out.differences.catalog;
    let mut expected = HashMap::new();
    let mut positions = HashMap::new();
    let mut expected_format = String::from("standard");
    let mut category = false;
    for node in children(item, None, "category") {
        let tax = node.attribute("domain").unwrap_or("category");
        let raw = node.attribute("nicename").unwrap_or("");
        let (_, slug) = term_info(raw, node.text().unwrap_or(raw));
        category |= tax == "category";
        if tax == "post_format"
            && kind == "post"
            && let Some(name) = posts::formats::slug_type(raw)
        {
            expected_format = name.into()
        }
        if let Some(term) = terms::by_slug(state.db, tax, &slug)? {
            let position = positions.entry(tax.to_owned()).or_insert(0_i64);
            expected.entry((tax.to_owned(), term)).or_insert_with(|| {
                let rank = *position;
                *position += 1;
                rank
            });
        } else {
            diff.missing_term_links += 1
        }
        count.source_assignments += 1;
    }
    if kind == "post" && !category {
        let fallback = db::opt(state.db, "default_category", "1")?
            .parse::<i64>()
            .map_err(Fault::internal)?;
        count.implicit_categories += 1;
        expected.insert(("category".into(), fallback), 0);
    }
    if kind == "post" {
        diff.post_format_changes += usize::from(format != expected_format)
    }
    let mut query=state.db.prepare_cached(
        "SELECT x.taxonomy,x.term_id,r.term_order FROM wp_term_relationships r JOIN wp_term_taxonomy x USING(term_taxonomy_id) WHERE r.object_id=?")?;
    let mut actual = query
        .query_map([id], |r| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, i64>(1)?),
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    for (key, rank) in expected {
        match actual.remove(&key) {
            None => diff.missing_term_links += 1,
            Some(stored) if stored != rank => diff.term_order_changes += 1,
            Some(_) => {}
        }
    }
    diff.extra_term_links += actual.len();
    Ok(())
}
