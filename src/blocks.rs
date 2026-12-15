//! Bounded reader for WordPress comment-delimited block markup. Never processes PHP.
mod author;
mod query_loop;
use crate::{
    auth::Role,
    data::{Data, esc, plain_html},
    error::{Fault, Result},
    media,
    posts::{self, Post},
    terms,
    web::{Ctx, Http, ok},
};
use axum::response::Response;
use regex::Regex;
use serde_json::{Value, json};
use std::{fmt::Write as _, sync::LazyLock};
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

const DYNAMIC: &[&str] = &[
    "block",
    "navigation",
    "navigation-link",
    "navigation-submenu",
    "home-link",
    "site-title",
    "site-logo",
    "site-tagline",
    "post-title",
    "post-date",
    "post-author",
    "post-author-name",
    "post-author-biography",
    "avatar",
    "post-navigation-link",
    "post-comments-link",
    "post-featured-image",
    "post-excerpt",
    "post-terms",
    "post-content",
    "post-comments-count",
    "read-more",
    "latest-posts",
    "page-list",
    "tag-cloud",
    "categories",
    "archives",
    "calendar",
    "latest-comments",
    "query",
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
    pages: query_loop::Request,
}
impl<'a, 'b> Renderer<'a, 'b> {
    fn new(c: &'a Ctx<'b>) -> Self {
        Self {
            c,
            out: String::new(),
            refs: vec![],
            remaining: 6 * 1024 * 1024,
            operations: 512,
            pages: query_loop::Request::default(),
        }
    }
    fn add(&mut self, s: &str) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(s.len())
            .ok_or_else(|| Fault::bad("Expanded content limit reached."))?;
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
                Block::Text(raw) => self.add(raw)?,
                Block::Part { kind, attrs, inner }
                    if matches!(kind.as_str(), "heading" | "paragraph" | "list-item")
                        && attrs["metadata"]["bindings"]["content"]["source"]
                            == "core/post-meta" =>
                {
                    self.operations = self
                        .operations
                        .checked_sub(1)
                        .ok_or_else(|| Fault::bad("Block work limit reached."))?;
                    let key = attrs["metadata"]["bindings"]["content"]["args"]["key"]
                        .as_str()
                        .unwrap_or("");
                    if let Some(value) = self.c.registry.bind(self.c, post, key)? {
                        let tag = match kind.as_str() {
                            "heading" => format!("h{}", number(&attrs["level"], 2).clamp(1, 6)),
                            "list-item" => "li".into(),
                            _ => "p".into(),
                        };
                        // Bound text is data, not a second shortcode program.
                        let safe = esc(&value).replace('[', "&#91;").replace(']', "&#93;");
                        self.add(&format!("<{tag} class=\"wp-block-{kind}\">{safe}</{tag}>"))?;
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
                Block::Part { inner, .. } => self.render(inner, post, rows, depth + 1)?,
            }
        }
        Ok(())
    }
    fn nested(&mut self, id: i64, kind: &str, post: &Post, depth: usize) -> Result<()> {
        if id <= 0 || self.refs.len() >= 6 || self.refs.contains(&id) {
            return Ok(());
        }
        let stored = match posts::get(self.c.db, kind, id) {
            Ok(p) if p.status == "publish" && !p.protected => p,
            Ok(_) | Err(Fault(axum::http::StatusCode::NOT_FOUND, _, _)) => return Ok(()),
            Err(e) => return Err(e),
        };
        if stored.content.len() > self.remaining {
            return Err(Fault::bad("Reusable block too large."));
        }
        self.refs.push(id);
        if let Ok(nodes) = tree(&stored.content) {
            if kind == "wp_block" {
                self.pages.discover(&nodes);
            }
            self.render(&nodes, post, None, depth + 1)?;
        } else {
            self.add(&stored.content)?;
        }
        self.refs.pop();
        Ok(())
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
        match k {
            "block" => return self.nested(number(&a["ref"], 0), "wp_block", p, depth),
            "navigation" => {
                self.add(r#"<div class="wp-block-navigation">"#)?;
                if let Some(id) = a["ref"].as_i64() {
                    self.nested(id, "wp_navigation", p, depth)?;
                } else {
                    self.render(inner, p, rows, depth)?;
                }
                self.add("</div>")?;
            }
            "navigation-link" | "navigation-submenu" | "home-link" => {
                let mut label = a["label"].as_str().unwrap_or("Home").to_owned();
                let mut url = a["url"].as_str().unwrap_or(&c.base).to_owned();
                if k == "home-link" {
                    url = format!("{}/", c.base);
                }
                if a["kind"] == "post-type"
                    && let Some(id) = a["id"].as_i64()
                {
                    let Ok(target) = posts::by_id(c.db, id) else {
                        return Ok(());
                    };
                    if target.status != "publish" || !c.registry.public(&target.kind) {
                        return Ok(());
                    }
                    url = target.link(c)?;
                    if a["label"].as_str().is_none() {
                        label = target.title;
                    }
                }
                self.add(&link(&url, &label))?;
                if k == "navigation-submenu" {
                    self.render(inner, p, rows, depth)?;
                }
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
                    link(&url, &text)
                } else {
                    esc(&text)
                };
                s = format!("<{tag} class=\"wp-block-{k}\">{body}</{tag}>")
            }
            "post-date" => {
                let supplied = a["datetime"]
                    .as_str()
                    .and_then(|v| c.clock.zone.to_utc(v).ok());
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
            "post-featured-image" => s = media::featured(c, p.featured)?,
            "post-excerpt" => s = p.summary(),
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
                    out.push(link(
                        &format!("{}/{}/{}/", c.base, terms::path_name(tax), t.slug),
                        &t.name,
                    ));
                }
                s = out.join(&esc(a["separator"].as_str().unwrap_or(", ")))
            }
            "post-content" if p.id > 0 && rows.is_some() && self.refs.len() < 2 => {
                self.nested(p.id, &p.kind, p, depth)?;
            }
            "post-comments-count" => {
                s = crate::comments::approved_count(c.db, p.id)?.to_string();
            }
            "read-more" => s = link(&p.link(c)?, a["content"].as_str().unwrap_or("Read more")),
            "latest-posts" | "page-list" => {
                let page = k == "page-list";
                let mut q = a.clone();
                if page {
                    q["perPage"] = json!(20);
                }
                write!(s, "<ul class=\"wp-block-{k}\">").unwrap();
                for row in query_loop::latest(c, if page { "page" } else { "post" }, &q, 5)? {
                    s.push_str("<li>");
                    if yes(&a["displayFeaturedImage"]) {
                        s.push_str(&media::featured(c, row.featured)?)
                    }
                    s.push_str(&link(&row.link(c)?, &row.title));
                    if yes(&a["displayPostDate"]) {
                        write!(s, " <time>{}</time>", esc(&c.clock.date(&row.date)?)).unwrap();
                    }
                    if yes(&a["displayPostContent"]) {
                        s.push_str(&row.summary());
                    }
                    s.push_str("</li>");
                }
                s.push_str("</ul>");
            }
            "tag-cloud" | "categories" => {
                let tax = if a["taxonomy"] == "post_tag"
                    || (k == "tag-cloud" && a["taxonomy"].is_null())
                {
                    "post_tag"
                } else {
                    "category"
                };
                let mut q = Data::default();
                q.set("per_page", number(&a["numberOfTags"], 45).clamp(1, 100));
                q.set("hide_empty", !yes(&a["showEmpty"]));
                write!(s, "<ul class=\"wp-block-{k}\">").unwrap();
                for t in terms::listing(c, tax, &q)?.1 {
                    write!(
                        s,
                        "<li>{}",
                        link(
                            &format!("{}/{}/{}/", c.base, terms::path_name(tax), t.slug),
                            &t.name
                        )
                    )
                    .unwrap();
                    if yes(&a["showPostCounts"]) || yes(&a["showTagCounts"]) {
                        write!(s, " ({})", t.count).unwrap();
                    }
                    s.push_str("</li>");
                }
                s.push_str("</ul>");
            }
            "calendar" => s = crate::calendar::render(c, a)?,
            "archives" => {
                let mut st=c.db.prepare("SELECT substr(wpr_local_date(post_date),1,7),count(*) FROM wp_posts WHERE post_type='post' AND post_status='publish' GROUP BY 1 ORDER BY 1 DESC LIMIT 120")?;
                s.push_str(r#"<ul class="wp-block-archives">"#);
                for pair in st.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })? {
                    let (month, n) = pair?;
                    write!(
                        s,
                        "<li>{}",
                        link(&format!("{}/{}/", c.base, month.replace('-', "/")), &month)
                    )
                    .unwrap();
                    if yes(&a["showPostCounts"]) {
                        write!(s, " ({n})").unwrap();
                    }
                    s.push_str("</li>");
                }
                s.push_str("</ul>");
            }
            "latest-comments" => {
                let mut st = c.db.prepare(&format!(
                    "SELECT comment_ID,comment_post_ID,comment_author,substr(comment_content,1,480)
                     FROM {} JOIN wp_posts ON wp_posts.ID=comment_post_ID
                     WHERE comment_approved='approved' AND post_status='publish' AND post_type IN ('post','page')
                     AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=wp_posts.ID)
                     ORDER BY comment_date DESC,comment_ID DESC LIMIT ?",
                    crate::comments::DISCUSSION
                ))?;
                let mut cursor = st.query([number(&a["commentsToShow"], 5).clamp(1, 20)])?;
                s.push_str(r#"<ol class="wp-block-latest-comments">"#);
                while let Some(r) = cursor.next()? {
                    let row = posts::by_id(c.db, r.get(1)?)?;
                    let target = format!("{}#comment-{}", row.link(c)?, r.get::<_, i64>(0)?);
                    write!(
                        s,
                        "<li>{} on {}",
                        esc(&r.get::<_, String>(2)?),
                        link(&target, &row.title)
                    )
                    .unwrap();
                    if a["displayExcerpt"] != false {
                        write!(s, "<p>{}</p>", esc(&plain_html(&r.get::<_, String>(3)?))).unwrap();
                    }
                    s.push_str("</li>");
                }
                s.push_str("</ol>");
            }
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
/// Only navigation blocks can be selected for the global header. Ignore
/// unsupported layouts rather than injecting unrelated article content.
pub fn navigation(c: &Ctx, id: i64) -> Result<Option<String>> {
    if id <= 0 {
        return Ok(None);
    }
    let menu = match posts::get(c.db, "wp_navigation", id) {
        Ok(p) if p.status == "publish" && p.content.len() <= 128 * 1024 => p,
        Ok(_) | Err(Fault(axum::http::StatusCode::NOT_FOUND, _, _)) => return Ok(None),
        Err(e) => return Err(e),
    };
    fn supported(items: &[Block], budget: &mut usize) -> bool {
        items.iter().all(|node| {
            if *budget == 0 {
                return false;
            }
            *budget -= 1;
            match node {
                Block::Text(text) => text.trim().is_empty(),
                Block::Part { kind, inner, .. } => {
                    matches!(
                        kind.as_str(),
                        "navigation-link" | "navigation-submenu" | "home-link" | "page-list"
                    ) && supported(inner, budget)
                }
            }
        })
    }
    let Ok(nodes) = tree(&menu.content) else {
        return Ok(None);
    };
    if !supported(&nodes, &mut 256) {
        return Ok(None);
    }
    let mut render = Renderer::new(c);
    if let Err(e) = render.render(&nodes, &menu, None, 0) {
        if e.0 == axum::http::StatusCode::BAD_REQUEST {
            return Ok(None);
        }
        return Err(e);
    }
    let safe = ammonia::Builder::new()
        .tags(std::collections::HashSet::from(["a", "ul", "li"]))
        .clean(&render.out)
        .to_string();
    Ok(safe.contains("<a href=").then_some(safe))
}
/// Keep raw editor content intact. Malformed source falls back to sanitized static HTML.
pub fn content(c: &Ctx, p: &Post) -> Result<String> {
    requested_content(c, p, &Data::default())
}
pub(crate) fn requested_content(c: &Ctx, p: &Post, input: &Data) -> Result<String> {
    if !p.content.contains("wp:") {
        return crate::shortcodes::render(c, p, &p.content);
    }
    let Ok(nodes) = tree(&p.content) else {
        return Ok(posts::render(&p.content));
    };
    let mut render = Renderer::new(c);
    render.pages = query_loop::Request::parse(&nodes, input);
    render.refs.push(p.id);
    match render.render(&nodes, p, None, 0) {
        Ok(()) => crate::shortcodes::render(c, p, &render.out),
        Err(Fault(axum::http::StatusCode::BAD_REQUEST, _, _)) => Ok(posts::render(&p.content)),
        Err(e) => Err(e),
    }
}
pub fn route(c: &Ctx, r: &Http, endpoint: &str, parts: &[&str]) -> Result<Response> {
    c.require(Role::Contributor)?;
    match (endpoint, parts) {
        ("block-types", [] | ["core"]) => Ok(ok(r
            .q
            .project(Value::Array(METADATA.iter().map(meta).collect()))?)),
        ("block-types", ["core", kind]) => {
            let name = format!("core/{kind}");
            let item = METADATA
                .iter()
                .find(|v| v["name"] == name)
                .ok_or_else(Fault::not_found)?;
            Ok(ok(r.q.project(meta(item))?))
        }
        ("block-renderer", ["core", kind]) if DYNAMIC.contains(kind) => {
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
            let mut render = Renderer::new(c);
            render.dynamic(kind, &attributes, &[], &post, None, 0)?;
            Ok(ok(json!({"rendered":posts::render(&render.out)})))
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
            "image" | "audio" | "video" | "file" | "cover" => &[("id", "post")],
            "media-text" => &[("mediaId", "post")],
            "gallery" => &[("ids", "post")],
            "navigation-link" | "navigation-submenu"
                if attrs.get("kind") == Some(&json!("post-type")) =>
            {
                &[("id", "post")]
            }
            "navigation-link" | "navigation-submenu"
                if attrs.get("kind") == Some(&json!("taxonomy")) =>
            {
                &[("id", "term")]
            }
            "latest-posts" => &[("categories", "term"), ("selectedAuthor", "user")],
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
