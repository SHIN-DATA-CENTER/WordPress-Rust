//! Classic nav_menu_item records stay quarantined. Make a separate private
//! navigation block snapshot only from the new, originally public items.
use super::{Element, Import, children, field, integer, link, raw_meta, value};
use crate::{
    error::{Fault, Result},
    terms,
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use url::Url;

// Header rendering accepts <=256 blocks and <=128 KiB of source.
const MAX_ITEMS: usize = 256;
const MAX_BYTES: usize = 128 * 1024;
const MAX_MENUS: usize = 128;
const MAX_DEPTH: usize = 12;

#[derive(Default, Debug, Serialize)]
pub struct MenuReport {
    pub created_private: usize,
    pub converted_items: usize,
    pub nonpublic_items: usize,
    pub invalid_items: usize,
    pub unreachable_items: usize,
    pub existing_menu_items: usize,
    pub over_limit_items: usize,
    pub source_urls_retained: usize,
}

#[derive(Default)]
struct Menu<'a> {
    nodes: Vec<Element<'a>>,
    count: usize,
}

struct Item {
    external: i64,
    order: i64,
    attributes: String,
}

// All source IDs are resolved in this import's namespace, never by falling
// back to a coincident destination ID. No PHP or serialized object evaluation.
fn object_link(
    state: &Import,
    kind: &str,
    name: &str,
    external: i64,
) -> Result<Option<(i64, String, String)>> {
    if kind == "post_type" && state.registry.public(name) {
        let target = state.db.query_row(
            "SELECT p.ID,p.post_title FROM wxr_objects x JOIN wp_posts p ON p.ID=x.local_id
             WHERE x.source=? AND x.kind='post' AND x.external_id=? AND p.post_type=?
             AND p.post_status='publish' AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)",
            params![state.source, external.to_string(), name],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        ).optional()?;
        let key = if name == "page" { "page_id" } else { "p" };
        // The renderer resolves the current permalink using the mapped ID.
        return Ok(target.map(|(id, title)| (id, title, format!("{}/?{key}={id}", state.base))));
    }
    if kind == "taxonomy"
        && (matches!(name, "category" | "post_tag") || state.registry.taxonomies.contains_key(name))
    {
        let target = state.db.query_row(
            "SELECT t.term_id,t.name,t.slug,tt.parent FROM wxr_objects x JOIN wp_terms t ON t.term_id=x.local_id
             JOIN wp_term_taxonomy tt ON tt.term_id=t.term_id
             WHERE x.source=? AND x.kind='term' AND x.external_id=? AND tt.taxonomy=?",
            params![state.source, external.to_string(), name],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)),
        ).optional()?;
        return Ok(target.map(|(id, title, slug, parent)| {
            (
                id,
                title,
                format!(
                    "{}{}",
                    state.base,
                    terms::term_path(state.db, &state.registry, name, id, parent, &slug)
                ),
            )
        }));
    }
    Ok(None)
}

fn custom_url(state: &mut Import, raw: &str) -> Option<String> {
    if raw.is_empty()
        || raw.len() > 4096
        || raw.starts_with("//")
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    if raw.starts_with('#') {
        return Some(raw.to_owned());
    }
    let source = Url::parse(&state.source).ok()?;
    let input = if raw.starts_with('/') {
        source.join(raw).ok()?
    } else {
        if !raw.split_once("://").is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
        }) {
            return None;
        }
        Url::parse(raw).ok()?
    };
    link(input.as_str()).ok()?;
    if input.origin() == source.origin() {
        if input.path().trim_end_matches('/') == source.path().trim_end_matches('/')
            && input.query().is_none()
        {
            return Some(format!(
                "{}/{}",
                state.base,
                input
                    .fragment()
                    .map(|f| format!("#{f}"))
                    .unwrap_or_default()
            ));
        }
        if let Some(mapped) = state.links.rewrite(input.as_str(), &mut state.report) {
            return Some(mapped);
        }
        // Don't guess at redirects for custom paths or bind them to a same-name local post.
        state.report.classic_menus.source_urls_retained += 1;
    }
    Some(input.to_string())
}

fn parse(state: &mut Import, node: Element) -> Result<Option<(i64, Item)>> {
    let mut meta = HashMap::new();
    for (key, value) in raw_meta(node, "postmeta") {
        if matches!(
            key.as_str(),
            "_menu_item_type"
                | "_menu_item_object"
                | "_menu_item_object_id"
                | "_menu_item_url"
                | "_menu_item_menu_item_parent"
                | "_menu_item_target"
        ) && meta.insert(key, value).is_some()
        {
            return Ok(None);
        }
    }
    let get = |key: &str| meta.get(key).map(String::as_str).unwrap_or("");
    let parent = match get("_menu_item_menu_item_parent").trim() {
        "" => 0,
        v => match v.parse::<i64>() {
            Ok(n) if n >= 0 => n,
            _ => return Ok(None),
        },
    };
    let label = value(node, None, "title");
    let label = label.trim();
    let kind = get("_menu_item_type");
    let name = get("_menu_item_object");
    let (mut attrs, default_title) = match kind {
        "post_type" | "taxonomy" => {
            let Ok(external) = get("_menu_item_object_id").trim().parse::<i64>() else {
                return Ok(None);
            };
            let Some((id, title, url)) = object_link(state, kind, name, external)? else {
                return Ok(None);
            };
            (
                json!({"kind":kind.replace('_',"-"),"type":name,"id":id,"url":url}),
                title,
            )
        }
        "post_type_archive" if state.registry.types.contains_key(name) => (
            json!({"kind":"post-type-archive","type":name,"url":format!("{}/{name}/",state.base)}),
            state.registry.types[name].clone(),
        ),
        "custom" => {
            let Some(url) = custom_url(state, get("_menu_item_url")) else {
                return Ok(None);
            };
            (
                json!({"kind":"custom","type":"custom","url":url}),
                String::new(),
            )
        }
        _ => return Ok(None),
    };
    let label = if label.is_empty() {
        default_title.trim()
    } else {
        label
    };
    if label.is_empty() || label.len() > 2048 || label.chars().any(char::is_control) {
        return Ok(None);
    }
    attrs["label"] = Value::String(label.to_owned());
    if get("_menu_item_target") == "_blank" {
        attrs["opensInNewTab"] = Value::Bool(true);
    }
    let attributes = serde_json::to_string(&attrs)
        .map_err(Fault::internal)?
        .replace("--", r"\u002d\u002d")
        .replace('<', r"\u003c")
        .replace('>', r"\u003e")
        .replace('&', r"\u0026");
    Ok(Some((
        parent,
        Item {
            external: integer(node, "post_id")?,
            order: field(node, "menu_order").parse().unwrap_or(0),
            attributes,
        },
    )))
}

// Each external ID occurs once and has one parent. Starting at zero excludes
// cycles, orphans and descendants of rejected items; never promote those links.
fn write_level(
    children: &BTreeMap<i64, Vec<Item>>,
    parent: i64,
    depth: usize,
    out: &mut String,
) -> Option<usize> {
    let mut count = 0;
    for item in children.get(&parent)? {
        if depth > MAX_DEPTH {
            return None;
        }
        if children.contains_key(&item.external) {
            out.push_str("<!-- wp:navigation-submenu ");
            out.push_str(&item.attributes);
            out.push_str(" -->");
            count += write_level(children, item.external, depth + 1, out)?;
            out.push_str("<!-- /wp:navigation-submenu -->");
        } else {
            out.push_str("<!-- wp:navigation-link ");
            out.push_str(&item.attributes);
            out.push_str(" /-->");
        }
        if out.len() > MAX_BYTES {
            return None;
        }
        count += 1;
    }
    Some(count)
}

fn snapshot(state: &mut Import, term_id: i64, menu: Menu) -> Result<()> {
    if menu.count > MAX_ITEMS {
        state.report.classic_menus.over_limit_items += menu.count;
        return Ok(());
    }
    let term = terms::get(state.db, "nav_menu", term_id)?;
    if state.db.query_row(
        "SELECT EXISTS(SELECT 1 FROM wxr_objects WHERE source=? AND kind='classic-menu' AND external_id=?)",
        params![state.source, term.slug],
        |r| r.get::<_, bool>(0),
    )? {
        // This marker deliberately survives deletion, unpublishing and local edits.
        state.report.classic_menus.existing_menu_items += menu.count;
        return Ok(());
    }
    // A destination may already have a nav_menu term of the same slug.
    // Prefer this source's label rather than renaming a different site's menu.
    let title = children(menu.nodes[0], None, "category")
        .find(|c| c.attribute("domain") == Some("nav_menu"))
        .and_then(|c| c.text())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&term.name);
    if title.len() > 2048 || title.chars().any(char::is_control) {
        state.report.classic_menus.invalid_items += menu.count;
        return Ok(());
    }
    let mut children: BTreeMap<i64, Vec<Item>> = BTreeMap::new();
    let mut valid = 0;
    for node in menu.nodes {
        if let Some((parent, item)) = parse(state, node)? {
            children.entry(parent).or_default().push(item);
            valid += 1;
        } else {
            state.report.classic_menus.invalid_items += 1;
        }
    }
    for group in children.values_mut() {
        group.sort_by_key(|item| (item.order, item.external));
    }
    let Some(roots) = children.get(&0) else {
        state.report.classic_menus.unreachable_items += valid;
        return Ok(());
    };
    let mut content = String::new();
    let Some(count) = write_level(&children, 0, 1, &mut content) else {
        state.report.classic_menus.over_limit_items += valid;
        return Ok(());
    };
    let first = state
        .mapped("post", &roots[0].external.to_string())?
        .ok_or_else(Fault::not_found)?;
    let author: i64 = state.db.query_row(
        "SELECT post_author FROM wp_posts WHERE ID=?",
        [first],
        |r| r.get(0),
    )?;
    let slug = state.allocate_slug("wp_navigation", 0, 0, title, &term.slug)?;
    state.db.execute(
        "INSERT INTO wp_posts(post_author,post_content,post_title,post_status,post_name,post_type,comment_status,ping_status)
        VALUES(?,?,?,'private',?,'wp_navigation','closed','closed')",
        params![author, content, title, slug],
    )?;
    let id = state.db.last_insert_rowid();
    state.remember("classic-menu", &term.slug, id)?;
    state.report.classic_menus.created_private += 1;
    state.report.classic_menus.converted_items += count;
    state.report.classic_menus.unreachable_items += valid - count;
    Ok(())
}

pub(super) fn convert(state: &mut Import, pending: &[Element]) -> Result<()> {
    let mut menus: BTreeMap<i64, Menu> = BTreeMap::new();
    for &node in pending {
        if field(node, "post_type") != "nav_menu_item" {
            continue;
        }
        if field(node, "status") != "publish" || !field(node, "post_password").is_empty() {
            state.report.classic_menus.nonpublic_items += 1;
            continue;
        }
        let id = state
            .mapped("post", &integer(node, "post_id")?.to_string())?
            .ok_or_else(Fault::not_found)?;
        let terms = terms::relationships(state.db, id, "nav_menu")?;
        let [term] = terms.as_slice() else {
            state.report.classic_menus.invalid_items += 1;
            continue;
        };
        if menus.len() >= MAX_MENUS && !menus.contains_key(term) {
            state.report.classic_menus.over_limit_items += 1;
            continue;
        }
        let menu = menus.entry(*term).or_default();
        menu.count += 1;
        if menu.count <= MAX_ITEMS {
            menu.nodes.push(node);
        }
    }
    for (id, menu) in menus {
        snapshot(state, id, menu)?;
    }
    Ok(())
}
