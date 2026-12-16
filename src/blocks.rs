//! Bounded reader for WordPress comment-delimited block markup. Never processes PHP.
pub(crate) mod accordion;
mod archives;
mod author;
mod bindings;
mod breadcrumbs;
mod cards;
pub(crate) mod controls;
pub(crate) mod conversation;
mod latest;
mod linked;
mod math;
pub(crate) mod menus;
pub(crate) mod patterns;
mod query_loop;
pub(crate) use query_loop::ListingDisplay;
mod reading;
mod tabs;
mod term_lists;
mod term_query;
use crate::{
    auth::Role,
    data::{Data, esc},
    error::{Fault, Result},
    media,
    posts::{self, Post},
    terms,
    web::{Ctx, Http, ok},
};
use axum::response::Response;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)<!--\s*(/?)wp:([A-Za-z0-9_-]+(?:/[A-Za-z0-9_-]+)?)\s*(.*?)-->").unwrap()
});
#[derive(Debug)]
pub(crate) enum Block {
    Text(String),
    Part {
        kind: String,
        attrs: Value,
        inner: Vec<Block>,
    },
}
pub(crate) fn tree(markup: &str) -> Result<Vec<Block>> {
    let mut stack: Vec<(String, Value, Vec<Block>)> = vec![];
    let mut kids = vec![];
    let mut pos = 0;
    for (index, cap) in BLOCK.captures_iter(markup).enumerate() {
        if index >= 16_384 {
            return Err(Fault::bad("Too many blocks."));
        }
        let token = cap.get(0).unwrap();
        if token.start() != pos {
            kids.push(Block::Text(markup[pos..token.start()].into()))
        }
        pos = token.end();
        let kind = cap[2].trim_start_matches("core/").to_owned();
        if &cap[1] == "/" {
            let Some((expected, attrs, mut parent)) = stack.pop() else {
                return Err(Fault::bad("Unmatched closing block."));
            };
            if expected != kind {
                return Err(Fault::bad("Mismatched closing block."));
            }
            parent.push(Block::Part {
                kind,
                attrs,
                inner: kids,
            });
            kids = parent;
            continue;
        }
        let raw = cap[3].trim();
        let leaf = raw.ends_with('/');
        let raw = raw.trim_end_matches('/').trim();
        let attrs = if raw.is_empty() {
            json!({})
        } else {
            serde_json::from_str(raw).map_err(|_| Fault::bad("Malformed block attributes."))?
        };
        if !attrs.is_object() {
            return Err(Fault::bad("Block attributes must be an object."));
        }
        if leaf {
            kids.push(Block::Part {
                kind,
                attrs,
                inner: vec![],
            })
        } else {
            if stack.len() >= 64 {
                return Err(Fault::bad("Too many nested blocks."));
            }
            stack.push((kind, attrs, std::mem::take(&mut kids)));
        }
    }
    if !stack.is_empty() {
        return Err(Fault::bad("Unclosed block."));
    }
    if pos < markup.len() {
        kids.push(Block::Text(markup[pos..].into()))
    }
    Ok(kids)
}

/// 7.2 permits Page Break inside Post Content. A serialized article can
/// therefore carry one outer post-content delimiter *across* page boundaries.
/// Treat only top-level, unbound, label-only wrappers around explicit break
/// blocks as transparent; never open a query/template, reference or arbitrary
/// incomplete tree. The persisted source, IDs and revision hashes are untouched.
pub(crate) fn article_source(raw: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if !raw.contains("post-content") || (!raw.contains("nextpage") && !raw.contains("<!--more")) {
        return Cow::Borrowed(raw);
    }
    if tree(raw).is_err() {
        return Cow::Borrowed(raw);
    }
    let mut depth = 0usize;
    let mut opening = None;
    let mut boundary = false;
    let mut start = 0;
    let mut output = String::new();
    for cap in BLOCK.captures_iter(raw) {
        let token = cap.get(0).unwrap();
        let kind = cap[2].strip_prefix("core/").unwrap_or(&cap[2]);
        if &cap[1] == "/" {
            depth -= 1;
            if depth == 0
                && let Some((at, end)) = opening.take()
                && boundary
            {
                output.push_str(&raw[start..at]);
                output.push_str(&raw[end..token.start()]);
                start = token.end();
            }
            continue;
        }
        let attrs = cap[3].trim();
        if depth == 1 && matches!(kind, "nextpage" | "more") {
            boundary = true;
        }
        if attrs.ends_with('/') {
            continue;
        }
        if depth == 0 {
            boundary = false;
            if kind == "post-content" && transparent(attrs) {
                opening = Some((token.start(), token.end()));
            }
        }
        depth += 1;
    }
    if start == 0 {
        return Cow::Borrowed(raw);
    }
    output.push_str(&raw[start..]);
    Cow::Owned(output)
}

fn transparent(raw: &str) -> bool {
    if raw.is_empty() {
        return true;
    }
    let Ok(Value::Object(fields)) = serde_json::from_str(raw) else {
        return false;
    };
    fields.iter().all(|(name, attr)| {
        name == "metadata"
            && attr.as_object().is_some_and(|meta| {
                meta.iter()
                    .all(|(key, value)| key == "name" && value.is_string())
            })
    })
}

const DYNAMIC: &[&str] = &[
    "block",
    "pattern",
    "embed",
    "accordion",
    "tabs",
    "playlist",
    "playlist-track",
    "social-links",
    "social-link",
    "navigation",
    "navigation-link",
    "navigation-submenu",
    "home-link",
    "site-title",
    "site-logo",
    "site-tagline",
    "search",
    "icon",
    "loginout",
    "post-title",
    "post-date",
    "post-time-to-read",
    "footnotes",
    "breadcrumbs",
    "post-author",
    "post-author-name",
    "post-author-biography",
    "avatar",
    "post-navigation-link",
    "post-comments-link",
    "comments",
    "comments-title",
    "comment-template",
    "comments-pagination",
    "post-comments-form",
    "post-featured-image",
    "post-excerpt",
    "post-terms",
    "post-content",
    "post-comments-count",
    "read-more",
    "latest-posts",
    "rss",
    "page-list",
    "tag-cloud",
    "categories",
    "terms-query",
    "term-template",
    "term-name",
    "term-count",
    "term-description",
    "archives",
    "calendar",
    "latest-comments",
    "query",
    "query-title",
    "post-template",
    "query-no-results",
    "query-total",
    "query-pagination",
    "query-pagination-numbers",
    "query-pagination-previous",
    "query-pagination-next",
];
static METADATA: LazyLock<Vec<Value>> = LazyLock::new(|| {
    let mut all: Vec<Value> =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/block-types.json")))
            .expect("pinned block metadata");
    all.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    all
});
pub(crate) fn registered(key: &str, name: &str, render: bool) -> bool {
    METADATA.iter().any(|v| v["name"] == key) && (!render || DYNAMIC.contains(&name))
}

fn meta(source: &Value) -> Value {
    let n = source["name"].as_str().unwrap_or_default();
    let name = n.strip_prefix("core/").unwrap_or(n);
    let mut result = json!({
        "name":n,"api_version":source["apiVersion"],"title":source["title"],
        "description":source.get("description").cloned().unwrap_or(json!("")),
        "category":source["category"],"icon":source["icon"],"parent":source["parent"],
        "attributes":source.get("attributes").cloned().unwrap_or(json!({})),
        "supports":source.get("supports").cloned().unwrap_or(json!({})),
        "keywords":source.get("keywords").cloned().unwrap_or(json!([])),
        "is_dynamic":DYNAMIC.contains(&name),
        "uses_context":source.get("usesContext").cloned().unwrap_or(json!([])),
        "provides_context":source.get("providesContext").cloned().unwrap_or(json!({})),
        "styles":source.get("styles").cloned().unwrap_or(json!([])),
        "textdomain":"default"
    });
    for (key, api_key) in [
        ("allowedBlocks", "allowed_blocks"),
        ("ancestor", "ancestor"),
        ("variations", "variations"),
        ("example", "example"),
        ("selectors", "selectors"),
    ] {
        if let Some(v) = source.get(key) {
            result[api_key] = v.clone();
        }
    }
    result
}
fn number(v: &Value, default: i64) -> i64 {
    v.as_i64()
        .or_else(|| v.as_str()?.parse().ok())
        .unwrap_or(default)
}
fn yes(v: &Value) -> bool {
    matches!(v, Value::Bool(true)) || matches!(v.as_str(), Some("true" | "1"))
}
fn link(url: &str, text: &str) -> String {
    format!("<a href=\"{}\">{}</a>", esc(url), esc(text))
}
fn ids(v: &Value) -> Vec<i64> {
    let id = |item: &Value| number(item.get("id").unwrap_or(item), 0);
    match v.as_array() {
        Some(items) => items.iter().map(id).filter(|i| *i > 0).take(50).collect(),
        None => [id(v)].into_iter().filter(|i| *i > 0).collect(),
    }
}
struct Renderer<'a, 'b> {
    c: &'a Ctx<'b>,
    out: String,
    refs: Vec<i64>,
    remaining: usize,
    operations: usize,
    recent_feeds: usize,
    shortcode_budget: usize,
    pages: query_loop::Request,
    reading: reading::Cache,
    cards: cards::Cache,
    note_lists: std::collections::HashSet<i64>,
    fragments: controls::Fragments,
    comments: Option<conversation::Slots>,
    starters: patterns::ThemeCache,
    overrides: bindings::Overrides,
    inside_row: bool,
    term_scope: Option<term_query::Scope>,
}
impl<'a, 'b> Renderer<'a, 'b> {
    fn new(c: &'a Ctx<'b>) -> Self {
        Self {
            c,
            out: String::new(),
            refs: vec![],
            remaining: 6 * 1024 * 1024,
            operations: 512,
            recent_feeds: 8,
            shortcode_budget: crate::extensions::shortcode::LIMIT,
            pages: query_loop::Request::default(),
            reading: reading::Cache::default(),
            cards: cards::Cache::default(),
            note_lists: std::collections::HashSet::new(),
            fragments: controls::Fragments::default(),
            comments: None,
            starters: patterns::ThemeCache::default(),
            overrides: bindings::Overrides::default(),
            inside_row: false,
            term_scope: None,
        }
    }
    fn reserve(&mut self, s: &str) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(s.len())
            .ok_or_else(|| Fault::bad("Expanded content limit reached."))?;
        Ok(())
    }
    // The placeholder is short; the expansion must also count towards the budget.
    fn native_fragment(&mut self, html: String) -> Result<String> {
        self.reserve(&html)?;
        Ok(self.fragments.insert(html))
    }
    fn add(&mut self, s: &str) -> Result<()> {
        self.reserve(s)?;
        self.out.push_str(s);
        Ok(())
    }
    fn render(
        &mut self,
        list: &[Block],
        post: &Post,
        rows: Option<&query_loop::Loop>,
        depth: usize,
    ) -> Result<()> {
        if depth > 80 {
            return Err(Fault::bad("Block context too deep."));
        }
        for item in list {
            match item {
                Block::Text(raw) => {
                    // Expand against this row before losing its context to a
                    // containing pattern or Query Loop. Never scan generated HTML.
                    let text = crate::extensions::shortcode::expand(
                        self.c,
                        post,
                        raw,
                        &mut self.shortcode_budget,
                    )?;
                    self.add(&text)?;
                }
                Block::Part { kind, attrs, inner } if kind == "math" => {
                    self.operations = self
                        .operations
                        .checked_sub(1)
                        .ok_or_else(|| Fault::bad("Block work limit reached."))?;
                    if let Some(body) = math::render(attrs, inner) {
                        let marker = self.native_fragment(body)?;
                        self.add(&marker)?;
                    } else {
                        self.render(inner, post, rows, depth + 1)?;
                    }
                }
                Block::Part { kind, attrs, inner }
                    if matches!(
                        kind.as_str(),
                        "heading" | "paragraph" | "list-item" | "button" | "image"
                    ) && attrs["metadata"]["bindings"].is_object() =>
                {
                    self.operations = self
                        .operations
                        .checked_sub(1)
                        .ok_or_else(|| Fault::bad("Block work limit reached."))?;
                    if let Some(body) =
                        bindings::render(self.c, post, kind, attrs, inner, &self.overrides)?
                    {
                        self.add(&body)?;
                    } else {
                        self.render(inner, post, rows, depth + 1)?;
                    }
                }
                Block::Part { kind, attrs, inner } if DYNAMIC.contains(&kind.as_str()) => {
                    self.operations = self
                        .operations
                        .checked_sub(1)
                        .ok_or_else(|| Fault::bad("Block work limit reached."))?;
                    self.dynamic(kind, attrs, inner, post, rows, depth + 1)?;
                }
                Block::Part { kind, attrs, inner }
                    if self.c.registry.block(kind).is_some()
                        && inner.iter().all(|child| matches!(child, Block::Text(_))) =>
                {
                    // Never erase a nested block tree. The saved HTML is the
                    // fallback if the manifest or the requested data does not fit.
                    self.operations = self
                        .operations
                        .checked_sub(1)
                        .ok_or_else(|| Fault::bad("Block work limit reached."))?;
                    if let Some(body) = self.c.registry.render_block(self.c, post, kind, attrs)? {
                        self.add(&body)?;
                    } else {
                        self.render(inner, post, rows, depth + 1)?;
                    }
                }
                Block::Part { inner, .. } => self.render(inner, post, rows, depth + 1)?,
            }
        }
        Ok(())
    }
    fn nested(
        &mut self,
        id: i64,
        kind: &str,
        post: &Post,
        depth: usize,
        reference: Option<&Value>,
    ) -> Result<()> {
        if id <= 0 || self.refs.len() >= 6 || self.refs.contains(&id) {
            return Ok(());
        }
        let Some(stored) = published_reference(self.c, kind, id)? else {
            return Ok(());
        };
        if stored.content.len() > self.remaining {
            return Err(Fault::bad("Reusable block too large."));
        }
        // The source ID namespace belongs to the containing record,
        // not to whichever post a nested Query Loop is visiting.
        let owner = self.refs.last().copied().unwrap_or(post.id);
        let current = reference
            .map(|attrs| bindings::Overrides::read(owner, attrs))
            .unwrap_or_default();
        let previous = std::mem::replace(&mut self.overrides, current);
        let previous_row = self.inside_row;
        self.inside_row |= kind != "wp_block";
        self.refs.push(id);
        let result = if let Ok(nodes) = tree(&stored.content) {
            if kind == "wp_block" {
                self.pages.discover(&nodes);
            }
            self.render(&nodes, post, None, depth + 1)
        } else {
            self.add(&stored.content)
        };
        self.refs.pop();
        self.overrides = previous;
        self.inside_row = previous_row;
        result
    }
    fn dynamic(
        &mut self,
        k: &str,
        a: &Value,
        inner: &[Block],
        p: &Post,
        rows: Option<&query_loop::Loop>,
        depth: usize,
    ) -> Result<()> {
        let c = self.c;
        let mut s = String::new();
        let row =
            rows.is_some() || self.inside_row || self.refs.first().is_some_and(|id| *id != p.id);
        match k {
            "accordion" => return self.accordion(a, inner, p, rows, depth),
            "tabs" => return self.tabs(a, inner, p, rows, depth),
            "playlist" | "social-links" => return self.linked(k, a, inner, p, rows, depth),
            "playlist-track" | "social-link" if inner.is_empty() => return self.linked_child(k, a),
            "playlist-track" | "social-link" => return self.render(inner, p, rows, depth),
            "embed" => {
                if let Some(card) = crate::oembed::block(c, a, inner)? {
                    s = card;
                } else {
                    return self.render(inner, p, rows, depth);
                }
            }
            "pattern" => {
                let name = a["slug"].as_str().unwrap_or_default();
                if let Some(body) = self.starters.source(c, name)? {
                    let nodes = tree(body)?;
                    self.pages.discover(&nodes);
                    return self.render(&nodes, p, rows, depth + 1);
                }
            }
            "block" => return self.nested(number(&a["ref"], 0), "wp_block", p, depth, Some(a)),
            "navigation" | "navigation-link" | "navigation-submenu" | "home-link" => {
                s = menus::block(c, k, a, inner, &mut self.operations, &self.overrides)?;
            }
            "icon" => {
                if let Some(icon) = crate::icons::render(a) {
                    s = self.native_fragment(icon)?;
                }
            }
            "search" => {
                let search = controls::search(c, &c.opt("WPLANG", "en_US")?, a);
                s = self.native_fragment(search)?;
            }
            "loginout" => {
                let id = yes(&a["redirectToCurrent"])
                    .then(|| self.refs.first().copied().unwrap_or(p.id));
                s = controls::account(c, &c.opt("WPLANG", "en_US")?, id);
            }
            "site-logo" => {
                let linked =
                    !(a["isLink"] == false || a["isLink"] == "false" || a["isLink"] == "0");
                let logo = crate::media::branding::logo(c, Some(number(&a["width"], 0)), linked)?;
                if !logo.is_empty() {
                    s = format!(r#"<div class="wp-block-site-logo">{logo}</div>"#);
                }
            }
            "site-tagline" => {
                s = format!(
                    r#"<p class="wp-block-site-tagline">{}</p>"#,
                    esc(&c.opt("blogdescription", "")?)
                )
            }
            "site-title" | "post-title" => {
                let level = number(&a["level"], 2).clamp(0, 6);
                let tag = if level == 0 {
                    "p".to_owned()
                } else {
                    format!("h{level}")
                };
                let site = k == "site-title";
                let text = if site {
                    c.opt("blogname", "")?
                } else {
                    p.title.clone()
                };
                let url = if site {
                    format!("{}/", c.base)
                } else {
                    p.link(c)?
                };
                let body = if yes(&a["isLink"]) || (site && a["isLink"].is_null()) {
                    cards::title_link(&url, &text, a)
                } else {
                    latest::literal(&text)
                };
                s = format!(
                    "<{tag} class=\"wp-block-{k}{}\">{body}</{tag}>",
                    author::align(a)
                )
            }
            "post-time-to-read" => {
                s = self.reading(p, a, row)?;
            }
            "breadcrumbs" => s = self.breadcrumbs(p, a)?,
            "footnotes" if self.note_lists.insert(p.id) => s = crate::footnotes::render(c, p)?,
            "post-date" => {
                let binding = bindings::datetime(c, p, a, &self.overrides)?;
                if binding.as_deref() == Some("") {
                    return Ok(());
                }
                let supplied = binding
                    .as_deref()
                    .and_then(|v| c.clock.zone.to_utc(v).ok())
                    .or_else(|| {
                        a["datetime"]
                            .as_str()
                            .and_then(|v| c.clock.zone.to_utc(v).ok())
                    });
                let value = supplied
                    .as_deref()
                    .unwrap_or(if a["displayType"] == "modified" {
                        &p.modified
                    } else {
                        &p.date
                    });
                if !value.is_empty() {
                    let fmt = a["format"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .unwrap_or(&c.clock.date_format);
                    let text = if fmt == "human-diff" {
                        c.clock.relative(value)?
                    } else {
                        c.clock.format(value, fmt)?
                    };
                    let body = if yes(&a["isLink"]) && p.id > 0 {
                        link(&p.link(c)?, &text)
                    } else {
                        esc(&text)
                    };
                    s = format!(
                        "<time class=\"wp-block-post-date\" datetime=\"{}Z\">{body}</time>",
                        crate::data::iso(value)
                    );
                }
            }
            "post-author" | "post-author-name" | "post-author-biography" | "avatar" => {
                s = author::profile(c, p, k, a)?;
            }
            "post-navigation-link"
                if rows.is_none() && self.refs.first().is_none_or(|id| *id == p.id) =>
            {
                s = author::adjacent(c, p, a)?;
            }
            "post-comments-link" => s = author::comments_link(c, p, a)?,
            "comments"
            | "comments-title"
            | "comment-template"
            | "comments-pagination"
            | "post-comments-form" => {
                if let Some(slots) = &mut self.comments
                    && rows.is_none()
                    && !self.inside_row
                    && self.term_scope.is_none()
                    && self.refs.as_slice() == [p.id]
                {
                    s = slots.marker(k, a, inner);
                } else if k == "comments-title" {
                    s = conversation::heading(c, p, a)?;
                }
            }
            "post-featured-image" => s = self.featured_card(p, a, row)?,
            "post-excerpt" => s = self.excerpt(p, a, row)?,
            "post-terms" if p.id > 0 => {
                let tax = a["term"].as_str().unwrap_or("category");
                if !matches!(tax, "post_tag" | "category")
                    && !c.registry.taxes(&p.kind).any(|name| name == tax)
                {
                    return Ok(());
                }
                let mut out = vec![];
                for id in terms::relationships(c.db, p.id, tax)?.into_iter().take(100) {
                    let t = terms::get(c.db, tax, id)?;
                    out.push(cards::title_link(&t.archive_link(c), &t.name, &Value::Null));
                }
                s = cards::terms(a, &out, tax)
            }
            "post-content" if p.id > 0 && rows.is_some() && !self.inside_row => {
                self.nested(p.id, &p.kind, p, depth, None)?;
            }
            "post-comments-count" => {
                s = crate::comments::approved_count(c.db, p.id)?.to_string();
            }
            "read-more" => s = cards::read_more(c, p, a)?,
            "page-list" => {
                s = menus::pages::render(c, a, p.id, &mut self.operations)?;
            }
            "latest-posts" => return self.latest_posts(a, depth),
            "rss" => return self.rss(a),
            "tag-cloud" | "categories" => {
                let dropdown = k == "categories" && yes(&a["displayAsDropdown"]);
                s = term_lists::render(c, k == "tag-cloud", a, dropdown, &mut self.operations)?;
                if dropdown && !s.is_empty() {
                    s = self.native_fragment(s)?;
                }
            }
            "calendar" => s = crate::calendar::render(c, a)?,
            "archives" => {
                let dropdown = yes(&a["displayAsDropdown"]);
                s = archives::render(c, a, dropdown)?;
                if dropdown && !s.is_empty() {
                    s = self.native_fragment(s)?;
                }
            }
            "latest-comments" => return self.latest_comments(a),
            "terms-query" => return self.terms_query(a, inner, p, rows, depth),
            "term-template" => return self.term_template(inner, p, rows, depth),
            "term-name" | "term-description" | "term-count" => s = self.term_field(k, a),
            "query" => {
                if rows.is_some() {
                    return Ok(());
                }
                let state = query_loop::Loop::run(c, a, p, &self.pages)?;
                self.render(inner, p, Some(&state), depth)?;
            }
            "post-template" => {
                if let Some(state) = rows
                    && !state.items.is_empty()
                {
                    self.add(r#"<ul class="wp-block-post-template">"#)?;
                    for row in &state.items {
                        self.add("<li>")?;
                        self.render(inner, row, rows, depth)?;
                        self.add("</li>")?;
                    }
                    self.add("</ul>")?;
                }
            }
            "query-title" => {
                s = cards::query_title(c, rows.map_or(p.kind.as_str(), |q| q.post_type.as_str()), a)
            }
            "query-total" => {
                if let Some(state) = rows {
                    s = state.total(a);
                }
            }
            "query-pagination"
            | "query-pagination-next"
            | "query-pagination-previous"
            | "query-pagination-numbers" => {
                if let Some(state) = rows {
                    s = state.navigation(k, a, inner, &self.pages)?;
                }
            }
            "query-no-results" if rows.is_some_and(|state| state.items.is_empty()) => {
                self.render(inner, p, rows, depth)?
            }
            _ => {}
        }
        self.add(&s)
    }
}
/// Nested synced patterns, navigation and a site-selected widget area must be
/// safe for any visitor, even when an editor or a post-password holder is
/// looking at the public page. A missing or unshared record contributes nothing.
pub(crate) fn published_reference(c: &Ctx, kind: &str, id: i64) -> Result<Option<Post>> {
    if id <= 0 {
        return Ok(None);
    }
    match posts::get(c.db, kind, id) {
        Ok(p) if p.status == "publish" && !p.protected => Ok(Some(p)),
        Ok(_) | Err(Fault(axum::http::StatusCode::NOT_FOUND, _, _)) => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn sidebar(c: &Ctx) -> Result<String> {
    let id = c.opt("sidebar_pattern", "0")?.parse().unwrap_or(0);
    let mut markup = if let Some(pattern) = published_reference(c, "wp_block", id)? {
        content(&c.anonymous(), &pattern)?
    } else {
        String::new()
    };
    markup.push_str(&crate::rest::widgets::markup(c)?);
    if markup.trim().is_empty() {
        return Ok(String::new());
    }
    let label = if c.opt("WPLANG", "en_US")? == "ja" {
        "サイドバー"
    } else {
        "Sidebar"
    };
    Ok(format!(
        r#"<aside class="wpr-widget-area" aria-label="{label}">{markup}</aside>"#
    ))
}

/// Only navigation blocks can be selected for the global header. Ignore
/// unsupported layouts rather than injecting unrelated article content.
pub fn navigation(c: &Ctx, id: i64) -> Result<Option<String>> {
    menus::header(c, id)
}
/// Keep raw editor content intact. Malformed source falls back to sanitized static HTML.
pub fn content(c: &Ctx, p: &Post) -> Result<String> {
    requested_content(c, p, &Data::default(), None)
}
pub(crate) fn requested_content(
    c: &Ctx,
    p: &Post,
    input: &Data,
    placements: Option<&mut conversation::Slots>,
) -> Result<String> {
    crate::smilies::display(c, raw_content(c, p, input, placements)?)
}
fn raw_content(
    c: &Ctx,
    p: &Post,
    input: &Data,
    placements: Option<&mut conversation::Slots>,
) -> Result<String> {
    if !p.content.contains("wp:") {
        let mut remaining = crate::extensions::shortcode::LIMIT;
        let source = crate::extensions::shortcode::expand(c, p, &p.content, &mut remaining)?;
        return crate::shortcodes::render(c, p, &source);
    }
    let markup = article_source(&p.content);
    let Ok(nodes) = tree(&markup) else {
        return Ok(posts::render(&p.content));
    };
    let mut render = Renderer::new(c);
    render.comments = placements.as_ref().map(|_| conversation::Slots::default());
    render.pages = query_loop::Request::parse(&nodes, input);
    render.refs.push(p.id);
    match render.render(&nodes, p, None, 0) {
        Ok(()) => {
            let html = render
                .fragments
                .finish(crate::shortcodes::render(c, p, &render.out)?);
            if let (Some(placements), Some(slots)) = (placements, render.comments) {
                placements.extend(slots);
            }
            Ok(html)
        }
        Err(Fault(axum::http::StatusCode::BAD_REQUEST, _, _)) => Ok(posts::render(&p.content)),
        Err(e) => Err(e),
    }
}
pub fn route(c: &Ctx, r: &Http, endpoint: &str, parts: &[&str]) -> Result<Response> {
    c.require(Role::Contributor)?;
    match (endpoint, parts) {
        ("block-types", [] | [_]) => {
            let scope = parts.first().copied();
            let mut types = if matches!(scope, None | Some("core")) {
                METADATA.iter().map(meta).collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            types.extend(c.registry.block_types(scope));
            if types.is_empty() {
                return Err(Fault::not_found());
            }
            Ok(ok(r.q.project(Value::Array(types))?))
        }
        ("block-types", ["core", kind]) => {
            let name = format!("core/{kind}");
            let item = METADATA
                .iter()
                .find(|v| v["name"] == name)
                .ok_or_else(Fault::not_found)?;
            Ok(ok(r.q.project(meta(item))?))
        }
        ("block-types", [scope, kind]) => {
            let info = c
                .registry
                .block(&format!("{scope}/{kind}"))
                .ok_or_else(Fault::not_found)?;
            Ok(ok(r.q.project(info.clone())?))
        }
        ("block-renderer", [scope, kind]) => {
            let name = format!("{scope}/{kind}");
            let native = *scope == "core" && DYNAMIC.contains(kind);
            if !native && c.registry.block(&name).is_none() {
                return Err(Fault::not_found());
            }
            let mut attributes = r.body.0.get("attributes").cloned().unwrap_or(json!({}));
            if !attributes.is_object() {
                return Err(Fault::bad("Expected object attributes."));
            }
            for (key, value) in &r.q.0 {
                if let Some(name) = key
                    .strip_prefix("attributes[")
                    .and_then(|s| s.strip_suffix(']'))
                {
                    attributes[name] = value.clone();
                }
            }
            let id = r.body.number("post_id", r.q.number("post_id", 0)?)?;
            if !native && id <= 0 {
                return Err(Fault::bad(
                    "Select a saved, editable post for an extension preview.",
                ));
            }
            let post = if id > 0 {
                let p = posts::by_id(c.db, id)?;
                if !p.editable(c.actor()?) {
                    return Err(Fault::denied());
                }
                p
            } else {
                Post {
                    kind: "post".into(),
                    date: crate::data::now(),
                    modified: crate::data::now(),
                    author: c.actor()?.id,
                    ..Post::default()
                }
            };
            if !native {
                let output = c
                    .registry
                    .render_block(c, &post, &name, &attributes)?
                    .ok_or_else(|| {
                        Fault::bad("Block unavailable for this post or attribute set.")
                    })?;
                let html = crate::smilies::display(c, posts::render(&output))?;
                return Ok(ok(r.q.project(json!({"rendered":html}))?));
            }
            let mut render = Renderer::new(c);
            render.dynamic(kind, &attributes, &[], &post, None, 0)?;
            Ok(ok(
                r.q.project(json!({"rendered":crate::smilies::display(c,render.fragments.finish(posts::render(&render.out)))?}))?,
            ))
        }
        _ => Err(Fault::not_found()),
    }
}

/// Rewrite only documented core ID fields; do not rewrite arbitrary serialized
/// metadata, code snippets, plain HTML or the unknown attributes of plugins.
pub(crate) fn remap(
    markup: &str,
    mut lookup: impl FnMut(&str, i64) -> Result<Option<i64>>,
) -> Result<(String, usize, usize)> {
    let (mut changed, mut missing) = (0, 0);
    let mut pos = 0;
    let mut out = String::new();
    for (index, cap) in BLOCK.captures_iter(markup).enumerate() {
        if index > 16_384 {
            return Err(Fault::bad("Too many blocks while remapping."));
        }
        if &cap[1] == "/" {
            continue;
        }
        let body = cap.get(3).unwrap();
        let raw = body.as_str().trim().trim_end_matches('/').trim();
        if raw.is_empty() {
            continue;
        }
        let Ok(Value::Object(mut attrs)) = serde_json::from_str(raw) else {
            continue;
        };
        let before = changed + missing;
        let mut rewrite = |key: &str, field: &mut Value| -> Result<()> {
            let list = match field {
                Value::Array(a) => a.as_mut_slice(),
                other => std::slice::from_mut(other),
            };
            if list.len() > 4096 {
                return Err(Fault::bad("Too many IDs in a block."));
            }
            for item in list {
                let field = if let Value::Object(o) = item {
                    let Some(id) = o.get_mut("id") else { continue };
                    id
                } else {
                    item
                };
                let old = number(field, 0);
                if old <= 0 {
                    continue;
                }
                let new = match lookup(key, old)? {
                    Some(new) if new == old => continue,
                    Some(new) => {
                        changed += 1;
                        new
                    }
                    None => {
                        missing += 1;
                        0
                    }
                };
                *field = if field.is_string() {
                    json!(new.to_string())
                } else {
                    json!(new)
                };
            }
            Ok(())
        };
        let kind = cap[2].trim_start_matches("core/");
        let keys: &[(&str, &str)] = match kind {
            "block" | "navigation" => &[("ref", "post")],
            "avatar" => &[("userId", "user")],
            "page-list" => {
                if let Some(field) = attrs.get_mut("parentPageID")
                    && number(field, 0) > 0
                {
                    rewrite("post", field)?;
                    if number(field, 0) == 0 {
                        // Zero explicitly selects the whole site. A missing
                        // parent mapping must not broaden the original list.
                        *field = if field.is_string() {
                            json!("-1")
                        } else {
                            json!(-1)
                        };
                    }
                }
                &[]
            }
            "image" | "audio" | "video" | "file" | "cover" | "playlist-track" => &[("id", "post")],
            "media-text" => &[("mediaId", "post")],
            "gallery" => &[("ids", "post")],
            "terms-query" => {
                if let Some(items) = attrs
                    .get_mut("termQuery")
                    .and_then(|q| q.get_mut("include"))
                {
                    rewrite("term", items)?;
                }
                &[]
            }
            "navigation-link" | "navigation-submenu"
                if bindings::nav_kind(&attrs) == "post-type" =>
            {
                &[("id", "post")]
            }
            "navigation-link" | "navigation-submenu"
                if bindings::nav_kind(&attrs) == "taxonomy" =>
            {
                &[("id", "term")]
            }
            "latest-posts" => {
                if let Some(field) = attrs.get_mut("selectedAuthor")
                    && number(field, 0) > 0
                {
                    rewrite("user", field)?;
                    if number(field, 0) == 0 {
                        // Unassigned means everyone; don't broaden a missing import.
                        *field = json!(-1);
                    }
                }
                &[("categories", "term")]
            }
            "query" => {
                if let Some(q) = attrs.get_mut("query").and_then(Value::as_object_mut) {
                    for (key, table) in [
                        ("exclude", "post"),
                        ("parents", "post"),
                        ("author", "user"),
                        ("categories", "term"),
                    ] {
                        if let Some(field) = q.get_mut(key) {
                            if key == "author"
                                && let Some(raw) = field.as_str().filter(|s| s.contains(','))
                            {
                                let mut values = Value::Array(
                                    raw.split(',')
                                        .map(|n| Value::String(n.trim().to_owned()))
                                        .collect(),
                                );
                                rewrite("user", &mut values)?;
                                let ids = values
                                    .as_array()
                                    .expect("array rewritten in-place")
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>();
                                *field = Value::String(ids.join(","));
                            } else {
                                rewrite(table, field)?;
                            }
                        }
                    }
                    if let Some(tax) = q.get_mut("taxQuery").and_then(Value::as_object_mut) {
                        for (name, field) in tax {
                            if matches!(name.as_str(), "include" | "exclude")
                                && let Some(nested) = field.as_object_mut()
                            {
                                for ids in nested.values_mut() {
                                    rewrite("term", ids)?;
                                }
                            } else {
                                rewrite("term", field)?;
                            }
                        }
                    }
                }
                &[]
            }
            _ => &[],
        };
        for (key, table) in keys {
            if let Some(field) = attrs.get_mut(*key) {
                rewrite(table, field)?;
            }
        }
        if changed + missing == before {
            continue;
        }
        let encoded = serde_json::to_string(&attrs)
            .map_err(Fault::internal)?
            .replace("--", r"\u002d\u002d")
            .replace('<', r"\u003c")
            .replace('>', r"\u003e")
            .replace('&', r"\u0026");
        let left = body.start() + body.as_str().len() - body.as_str().trim_start().len();
        out.push_str(&markup[pos..left]);
        out.push_str(&encoded);
        pos = left + raw.len();
    }
    out.push_str(&markup[pos..]);
    let (out, n, m) = crate::shortcodes::remap(&out, |old| lookup("post", old))?;
    Ok((out, changed + n, missing + m))
}
