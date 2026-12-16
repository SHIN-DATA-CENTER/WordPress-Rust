//! Public navigation is generated from a narrow set of *data*, never from
//! a stored HTML fragment. This also protects selected theme/header slots,
//! which are not passed through the article sanitizer after composition.
pub(super) mod pages;
use super::{Block, number, tree, yes};
use crate::{
    data::{esc, link},
    error::{Fault, Result},
    posts::Post,
    terms,
    web::Ctx,
};
use axum::http::StatusCode;
use rusqlite::OptionalExtension;
use serde_json::Value;
use std::fmt::Write as _;

const MAX_BYTES: usize = 128 * 1024;
const MAX_HTML: usize = 1024 * 1024;
const MAX_ITEMS: usize = 256;
const MAX_LEVEL: usize = 12;

// Block output in a post is later processed for shortcodes. Keep labels,
// fragments and query strings literal there as well as in the global header.
fn literal(value: &str) -> String {
    esc(value).replace('[', "&#91;").replace(']', "&#93;")
}

fn allowed(nodes: &[Block], level: usize, left: &mut usize) -> bool {
    nodes.iter().all(|node| match node {
        Block::Text(raw) => raw.trim().is_empty(),
        Block::Part { kind, inner, .. } => {
            if *left == 0 || level > MAX_LEVEL {
                return false;
            }
            *left -= 1;
            match kind.as_str() {
                "navigation-link" | "navigation-submenu" => allowed(inner, level + 1, left),
                "home-link" | "page-list" => inner.is_empty(),
                "navigation-overlay-close" => level == 1 && inner.is_empty(),
                _ => false,
            }
        }
    })
}

pub(crate) fn custom(url: &str) -> bool {
    if url.is_empty()
        || url.len() > 4096
        || url.starts_with("//")
        || url.contains('\\')
        || url.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return false;
    }
    url.starts_with(['/', '#'])
        || url.split_once("://").is_some_and(|(scheme, _)| {
            (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
                && link(url).is_ok()
        })
}

// Only the fields needed to resolve the current permalink and title. Unlike
// a normal post read, this never materializes each target's entire content.
fn published(c: &Ctx, id: i64) -> Result<Option<Post>> {
    Ok(c.db
        .query_row(
            "SELECT ID,post_type,post_author,post_date,post_name,post_title,post_parent
         FROM wp_posts WHERE ID=?1 AND post_status='publish'
         AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=?1)",
            [id],
            |r| {
                Ok(Post {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    author: r.get(2)?,
                    date: r.get(3)?,
                    slug: r.get(4)?,
                    title: r.get(5)?,
                    parent: r.get(6)?,
                    status: "publish".into(),
                    ..Post::default()
                })
            },
        )
        .optional()?)
}

struct Destination {
    label: String,
    href: Option<String>,
    new_tab: bool,
}
impl Destination {
    fn resolve(
        c: &Ctx,
        k: &str,
        a: &Value,
        ja: bool,
        overrides: &super::bindings::Overrides,
    ) -> Result<Option<Self>> {
        let entity = a["type"].as_str().unwrap_or_default();
        let id = number(&a["id"], 0);
        let kind = if k == "home-link" {
            "home"
        } else {
            a.as_object().map_or("custom", super::bindings::nav_kind)
        };
        let entity = if kind == "taxonomy" && entity == "tag" {
            "post_tag"
        } else {
            entity
        };
        let (href, fallback) = match kind {
            "home" if k == "home-link" => (
                Some(format!("{}/", c.base)),
                if ja { "ホーム" } else { "Home" }.to_owned(),
            ),
            "post-type" if id > 0 => {
                let Some(target) = published(c, id)? else {
                    return Ok(None);
                };
                if !c.registry.public(&target.kind) || (!entity.is_empty() && entity != target.kind)
                {
                    return Ok(None);
                }
                (Some(target.link(c)?), target.title)
            }
            "taxonomy"
                if id > 0
                    && (matches!(entity, "category" | "post_tag")
                        || c.registry.taxonomies.contains_key(entity)) =>
            {
                let term = match terms::get(c.db, entity, id) {
                    Ok(t) => t,
                    Err(Fault(StatusCode::NOT_FOUND, _, _)) => return Ok(None),
                    Err(e) => return Err(e),
                };
                (Some(term.archive_link(c)), term.name)
            }
            "post-type-archive" => {
                let Some(title) = c.registry.types.get(entity) else {
                    return Ok(None);
                };
                (Some(format!("{}/{entity}/", c.base)), title.clone())
            }
            "custom" => {
                let raw = overrides
                    .value(a, "url")
                    .filter(|value| custom(value))
                    .or_else(|| a["url"].as_str())
                    .unwrap_or_default();
                if raw.is_empty() && k == "navigation-submenu" {
                    (None, String::new())
                } else if custom(raw) {
                    (Some(raw.to_owned()), raw.to_owned())
                } else {
                    return Ok(None);
                }
            }
            _ => return Ok(None),
        };
        let label = a["label"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&fallback);
        if label.trim().is_empty() || label.len() > 2048 || label.chars().any(char::is_control) {
            return Ok(None);
        }
        Ok(Some(Self {
            label: literal(label),
            href,
            new_tab: yes(&a["opensInNewTab"]),
        }))
    }
    fn anchor(&self, out: &mut String, current: bool) {
        let active = if current {
            r#" aria-current="page""#
        } else {
            ""
        };
        if let Some(href) = &self.href {
            let target = if self.new_tab {
                r#" target="_blank" rel="noopener noreferrer""#
            } else {
                ""
            };
            write!(
                out,
                r#"<a href="{}" class="wp-block-navigation-item__content"{target}{active}>{}</a>"#,
                literal(href),
                self.label
            )
            .unwrap();
        }
    }
}

struct Menu<'a, 'b> {
    c: &'a Ctx<'b>,
    out: String,
    ja: bool,
    always: bool,
    work: &'a mut usize,
    overrides: &'a super::bindings::Overrides,
    links: usize,
}

impl Menu<'_, '_> {
    fn spend(&mut self, count: usize) -> Result<()> {
        *self.work = self
            .work
            .checked_sub(count)
            .ok_or_else(|| Fault::bad("Menu work limit reached."))?;
        self.links += count;
        if self.links > MAX_ITEMS || self.out.len() > MAX_HTML {
            return Err(Fault::bad("Menu size limit reached."));
        }
        Ok(())
    }
    fn items(&mut self, nodes: &[Block]) -> Result<()> {
        for node in nodes {
            let Block::Part { kind, attrs, inner } = node else {
                continue;
            };
            self.spend(1)?;
            if kind == "navigation-overlay-close" {
                continue;
            }
            if kind == "page-list" {
                self.pages(attrs, 0)?;
                continue;
            }
            let Some(dest) = Destination::resolve(self.c, kind, attrs, self.ja, self.overrides)?
            else {
                // Never promote children of an unavailable/private target.
                continue;
            };
            self.item(&dest, inner)?;
        }
        self.spend(0)
    }
    fn item(&mut self, dest: &Destination, inner: &[Block]) -> Result<()> {
        self.render_item(dest, !inner.is_empty(), None, |menu| menu.items(inner))
    }
    fn render_item(
        &mut self,
        dest: &Destination,
        nested: bool,
        page: Option<bool>,
        children: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let pos = self.out.len();
        if nested {
            self.out.push_str(if page.is_some() {
                r#"<li class="wp-block-navigation-item wp-block-page-list-item has-child wp-block-navigation-submenu">"#
            } else {
                r#"<li class="wp-block-navigation-item has-child wp-block-navigation-submenu">"#
            });
            dest.anchor(&mut self.out, page == Some(true));
            if self.always {
                if dest.href.is_none() {
                    write!(self.out, "<span>{}</span>", dest.label).unwrap();
                }
            } else if dest.href.is_some() {
                let hint = if self.ja {
                    format!("{} のサブメニュー", dest.label)
                } else {
                    format!("Submenu: {}", dest.label)
                };
                write!(self.out,r#"<details><summary aria-label="{hint}"><span aria-hidden="true">⌄</span></summary>"#).unwrap();
            } else {
                write!(self.out, "<details><summary>{}</summary>", dest.label).unwrap();
            }
            self.out
                .push_str(r#"<ul class="wp-block-navigation__submenu-container">"#);
            let contents = self.out.len();
            children(self)?;
            if self.out.len() > contents {
                self.out.push_str(if self.always {
                    "</ul></li>"
                } else {
                    "</ul></details></li>"
                });
                return Ok(());
            }
            self.out.truncate(pos);
        }
        if dest.href.is_some() {
            self.out.push_str(if page.is_some() {
                r#"<li class="wp-block-navigation-item wp-block-page-list-item">"#
            } else {
                r#"<li class="wp-block-navigation-item wp-block-navigation-link">"#
            });
            dest.anchor(&mut self.out, page == Some(true));
            self.out.push_str("</li>");
        }
        Ok(())
    }
}

fn bounded(result: Result<String>) -> Result<String> {
    match result {
        Err(Fault(StatusCode::BAD_REQUEST, _, _)) => Ok(String::new()),
        value => value,
    }
}

/// A full-screen JavaScript overlay is not available in this theme. A
/// single server-side disclosure keeps exactly one copy of the actual
/// links, operates from the keyboard, and requires no editor-supplied JS.
fn disclosure(menu: String, attrs: Option<&Value>, overlay: &str, ja: bool) -> String {
    if overlay == "never" || (attrs.is_none() && overlay != "always") {
        return menu;
    }
    let attrs = attrs.unwrap_or(&Value::Null);
    let (open, close) = if ja {
        ("メニューを開く", "メニューを閉じる")
    } else {
        ("Open menu", "Close menu")
    };
    let text = attrs["text"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 120 && !s.chars().any(char::is_control))
        .unwrap_or(close);
    let text = literal(text);
    let cross = r#"<span aria-hidden="true">×</span>"#;
    let close = match attrs["displayMode"].as_str() {
        Some("text") => text,
        Some("both") => format!("{cross} {text}"),
        _ => format!(r#"{cross}<span class="wpr-screen-reader">{text}</span>"#),
    };
    format!(
        r#"<details class="wpr-nav-disclosure"><summary><span class="wpr-nav-open">{open}</span><span class="wpr-nav-close">{close}</span></summary>{menu}</details>"#
    )
}

fn list(
    c: &Ctx,
    nodes: &[Block],
    work: &mut usize,
    always: bool,
    overrides: &super::bindings::Overrides,
    overlay: &str,
) -> Result<String> {
    let mut controls = nodes.iter().filter_map(|node| match node {
        Block::Part { kind, attrs, .. } if kind == "navigation-overlay-close" => Some(attrs),
        _ => None,
    });
    let control = controls.next();
    if controls.next().is_some() {
        return Ok(String::new());
    }
    let mut left = MAX_ITEMS;
    if !allowed(nodes, 1, &mut left) {
        return Ok(String::new());
    }
    let mut renderer = Menu {
        c,
        out: String::new(),
        ja: c.opt("WPLANG", "en_US")? == "ja",
        always,
        work,
        links: 0,
        overrides,
    };
    renderer.items(nodes)?;
    if renderer.out.is_empty() {
        return Ok(String::new());
    }
    let html = format!(
        r#"<ul class="wp-block-navigation__container">{}</ul>"#,
        renderer.out
    );
    Ok(disclosure(html, control, overlay, renderer.ja))
}

fn stored(c: &Ctx, id: i64, work: &mut usize, always: bool, overlay: &str) -> Result<String> {
    if id <= 0 || *work == 0 {
        return Ok(String::new());
    }
    let source: Option<String> =
        c.db.query_row(
            "SELECT post_content FROM wp_posts WHERE ID=?1 AND post_type='wp_navigation'
         AND post_status='publish' AND length(CAST(post_content AS BLOB))<=?2
         AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=?1)",
            rusqlite::params![id, MAX_BYTES],
            |r| r.get(0),
        )
        .optional()?;
    let Some(source) = source else {
        return Ok(String::new());
    };
    list(
        c,
        &tree(&source)?,
        work,
        always,
        &super::bindings::Overrides::default(),
        overlay,
    )
}

/// Resolve native menu references through the same public-only whitelist
/// and live permalink logic as the navigation block. Labels are escaped.
pub(crate) fn classic_destination(c: &Ctx, attrs: &Value) -> Result<Option<(String, String)>> {
    let dest = Destination::resolve(
        c,
        "navigation-link",
        attrs,
        false,
        &super::bindings::Overrides::default(),
    )?;
    Ok(dest.and_then(|d| d.href.map(|href| (href, d.label))))
}

pub(crate) fn classic_header(c: &Ctx, nodes: &[Block]) -> Result<Option<String>> {
    let mut work = MAX_ITEMS;
    let html = bounded(list(
        c,
        nodes,
        &mut work,
        false,
        &super::bindings::Overrides::default(),
        "",
    ))?;
    Ok((!html.is_empty()).then_some(html))
}

pub(super) fn header(c: &Ctx, id: i64) -> Result<Option<String>> {
    let mut work = MAX_ITEMS;
    let html = bounded(stored(c, id, &mut work, false, ""))?;
    Ok((!html.is_empty()).then_some(html))
}

pub(super) fn block(
    c: &Ctx,
    k: &str,
    a: &Value,
    inner: &[Block],
    work: &mut usize,
    overrides: &super::bindings::Overrides,
) -> Result<String> {
    let always = a["submenuVisibility"] == "always";
    if k == "navigation" {
        let overlay = a["overlayMenu"].as_str().unwrap_or_default();
        let menu = bounded(if a.get("ref").is_some() {
            stored(c, number(&a["ref"], 0), work, always, overlay)
        } else {
            list(c, inner, work, always, overrides, overlay)
        })?;
        if menu.is_empty() {
            return Ok(String::new());
        }
        let aria = if c.opt("WPLANG", "en_US")? == "ja" {
            "ナビゲーション"
        } else {
            "Navigation"
        };
        return Ok(format!(
            r#"<nav class="wp-block-navigation" aria-label="{aria}">{menu}</nav>"#
        ));
    }
    let ja = c.opt("WPLANG", "en_US")? == "ja";
    let Some(dest) = Destination::resolve(c, k, a, ja, overrides)? else {
        return Ok(String::new());
    };
    let mut left = MAX_ITEMS - 1;
    if inner.is_empty() {
        let mut out = String::new();
        dest.anchor(&mut out, false);
        return Ok(out);
    }
    if !allowed(inner, 2, &mut left) {
        return Ok(String::new());
    }
    let mut renderer = Menu {
        c,
        out: String::new(),
        ja,
        always,
        work,
        links: 1,
        overrides,
    };
    bounded(renderer.item(&dest, inner).map(|()| {
        if renderer.out.is_empty() {
            String::new()
        } else {
            format!(
                r#"<ul class="wp-block-navigation__container">{}</ul>"#,
                renderer.out
            )
        }
    }))
}
