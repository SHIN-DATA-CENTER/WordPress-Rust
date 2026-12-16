//! Independent query blocks on a single article. Pagination URLs are rebuilt
//! from canonical local permalinks, not from a supplied Host or raw query string.
use super::{Block, ids, number, yes};
use crate::{
    data::{Data, esc},
    error::{Fault, Result},
    posts::{self, Post},
    terms,
    web::Ctx,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

fn request_key(a: &Value) -> String {
    match a["queryId"].as_u64().filter(|v| *v <= u32::MAX as u64) {
        Some(id) => format!("query-{id}-page"),
        None => "query-page".into(),
    }
}

#[derive(Default)]
pub(super) struct Request {
    supplied: BTreeMap<String, i64>,
    active: BTreeMap<String, i64>,
}
impl Request {
    pub(super) fn parse(nodes: &[Block], data: &Data) -> Self {
        let supplied = data
            .0
            .keys()
            .filter(|key| key.len() <= 24 && key.starts_with("query-") && key.ends_with("-page"))
            .filter_map(|key| {
                data.number(key, 1)
                    .ok()
                    .filter(|n| *n > 1 && *n <= 1_000_000)
                    .map(|n| (key.clone(), n))
            })
            .collect();
        let mut request = Self {
            supplied,
            active: BTreeMap::new(),
        };
        request.discover(nodes);
        request
    }
    pub(super) fn discover(&mut self, nodes: &[Block]) {
        fn visit(nodes: &[Block], data: &BTreeMap<String, i64>, found: &mut BTreeMap<String, i64>) {
            for item in nodes {
                if found.len() >= 32 {
                    return;
                }
                if let Block::Part { kind, attrs, inner } = item {
                    if kind == "query" {
                        let name = request_key(attrs);
                        if let Some(&n) = data.get(&name) {
                            found.insert(name, n);
                        }
                    } else {
                        visit(inner, data, found);
                    }
                }
            }
        }
        visit(nodes, &self.supplied, &mut self.active);
    }
}

fn args(c: &Ctx, kind: &str, a: &Value, limit: i64, post: i64) -> Data {
    let mut q = Data::default();
    q.set(
        "per_page",
        number(&a["perPage"], number(&a["postsToShow"], limit)).clamp(1, 20),
    );
    q.set("offset", number(&a["offset"], 0).clamp(0, 100_000));
    if matches!(
        a["orderBy"].as_str(),
        Some("date" | "title" | "menu_order" | "modified" | "id" | "slug" | "author" | "parent")
    ) {
        q.set("orderby", a["orderBy"].clone())
    }
    if matches!(a["order"].as_str(), Some("asc" | "desc" | "ASC" | "DESC")) {
        q.set("order", a["order"].clone())
    }
    if kind == "page" && !q.has("orderby") {
        q.set("orderby", "menu_order");
        q.set("order", "asc");
    }
    if let Some(s) = a["search"].as_str() {
        q.set("search", s.chars().take(100).collect::<String>());
    }
    if let Some(flag @ ("only" | "exclude")) = a["sticky"].as_str() {
        q.set("sticky", flag == "only");
    }
    let mut exclude = ids(&a["exclude"]);
    if yes(&a["excludeCurrent"]) && post > 0 && !exclude.contains(&post) {
        exclude.push(post);
    }
    if !exclude.is_empty() {
        q.set("exclude", json!(exclude));
    }
    for key in ["author", "selectedAuthor"] {
        let values = match a[key].as_str() {
            Some(raw) => raw
                .split(',')
                .take(50)
                .filter_map(|s| s.trim().parse::<i64>().ok().filter(|v| *v > 0))
                .collect(),
            None => ids(&a[key]),
        };
        if !values.is_empty() {
            q.set("author", json!(values));
        }
    }
    if kind == "page"
        && let Some(list) = a["parents"].as_array()
    {
        let parents = list
            .iter()
            .take(50)
            .filter_map(|v| v.as_i64().filter(|n| *n >= 0))
            .collect::<Vec<_>>();
        if !parents.is_empty() {
            q.set("parent", json!(parents));
        }
    }
    if kind == "post"
        && let Some(list) = a["format"].as_array()
    {
        let formats = list
            .iter()
            .filter_map(Value::as_str)
            .filter(|v| posts::FORMATS.contains(v))
            .take(16)
            .collect::<Vec<_>>();
        if !formats.is_empty() {
            q.set("format", json!(formats));
        }
    }
    let categories = ids(&a["categories"]);
    if !categories.is_empty() {
        q.set("categories", json!(categories));
    }
    let tax = &a["taxQuery"];
    for name in ["category", "post_tag"]
        .into_iter()
        .chain(c.registry.taxes(kind))
    {
        let key = terms::route_name(name);
        for (suffix, raw) in [
            ("", &tax[name]),
            ("", &tax["include"][name]),
            ("_exclude", &tax["exclude"][name]),
        ] {
            let list = ids(raw);
            if !list.is_empty() {
                q.set(&format!("{key}{suffix}"), json!(list));
            }
        }
    }
    q
}

pub(super) fn latest(c: &Ctx, kind: &str, a: &Value, limit: i64) -> Result<Vec<Post>> {
    let mut q = args(c, kind, a, limit, 0);
    if number(&a["selectedAuthor"], 0) < 0
        || (a["categories"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
            && !q.has("categories"))
    {
        return Ok(Vec::new());
    }
    q.set("per_page", number(&a["postsToShow"], limit).clamp(1, 100));
    posts::listing_preview(c, kind, &q).map(|(_, rows)| rows)
}

pub(super) struct Loop {
    pub(super) items: Vec<Post>,
    pub(super) post_type: String,
    current: i64,
    total: i64,
    start: i64,
    pages: i64,
    page_key: String,
    base: String,
    japanese: bool,
}
impl Loop {
    pub(super) fn run(c: &Ctx, a: &Value, post: &Post, request: &Request) -> Result<Self> {
        let options = &a["query"];
        let kind = options["postType"]
            .as_str()
            .filter(|k| !k.is_empty())
            .unwrap_or("post");
        let page_key = request_key(a);
        let current = request.active.get(&page_key).copied().unwrap_or(1);
        let mut state = Self {
            items: Vec::new(),
            post_type: if yes(&options["inherit"]) {
                post.kind.clone()
            } else {
                kind.to_owned()
            },
            current,
            total: 0,
            start: 0,
            pages: 0,
            page_key,
            base: post.link(c)?,
            japanese: c.clock.japanese,
        };
        if yes(&options["inherit"]) {
            // The native content renderer is for a singular post/page, not
            // the entire global archive query used by PHP block templates.
            if post.id > 0
                && post.status == "publish"
                && !post.protected
                && c.registry.public(&post.kind)
            {
                state.total = 1;
                state.pages = 1;
                state.start = 1;
                if current == 1 {
                    state.items.push(post.clone());
                }
            }
        } else if c.registry.public(kind) {
            let limit = c.opt("posts_per_page", "10")?.parse().unwrap_or(10);
            let mut q = args(c, kind, options, limit, post.id);
            let size = q.number("per_page", limit)?;
            let base = q.number("offset", 0)?;
            let skip = base + (current - 1) * size;
            q.set("offset", skip);
            // No caller-supplied context, status, password or other REST fields.
            let (total, items) = if kind == "post"
                && current == 1
                && (options["sticky"].is_null() || options["sticky"] == "")
            {
                posts::loop_listing(c, &q)?
            } else {
                posts::listing_preview(c, kind, &q)?
            };
            state.total = total;
            state.pages = ((total - base).max(0) + size - 1) / size;
            let cap = number(&options["pages"], 0);
            if cap > 0 {
                state.pages = state.pages.min(cap);
            }
            if current <= state.pages {
                state.items = items;
                state.start = skip + 1;
            }
        }
        Ok(state)
    }

    fn url(&self, request: &Request, to: i64) -> Result<String> {
        let mut url =
            url::Url::parse(&self.base).map_err(|_| Fault::bad("Invalid query loop URL."))?;
        let mut params = url.query_pairs_mut();
        for (key, value) in &request.active {
            if *key != self.page_key {
                params.append_pair(key, &value.to_string());
            }
        }
        params.append_pair(&self.page_key, &to.to_string());
        drop(params);
        Ok(esc(url.as_str()))
    }

    fn display(&self) -> ListingDisplay {
        ListingDisplay {
            current: self.current,
            pages: self.pages,
            start: self.start,
            count: self.items.len() as i64,
            total: self.total,
            japanese: self.japanese,
        }
    }
    pub(super) fn total(&self, a: &Value) -> String {
        self.display().total(a)
    }
    pub(super) fn navigation(
        &self,
        kind: &str,
        attrs: &Value,
        children: &[Block],
        request: &Request,
    ) -> Result<String> {
        self.display()
            .navigation(kind, attrs, children, &|to| self.url(request, to))
    }
}

/// The outer archive and inner Query Loops share visual controls but deliberately
/// supply different, independently constructed URL callbacks and result counts.
pub(crate) struct ListingDisplay {
    pub current: i64,
    pub pages: i64,
    pub start: i64,
    pub count: i64,
    pub total: i64,
    pub japanese: bool,
}
impl ListingDisplay {
    pub(crate) fn total(&self, a: &Value) -> String {
        let n = self.total;
        let message = if a["displayType"] == "range-display" {
            let (start, end) = if self.count == 0 {
                (0, 0)
            } else {
                (self.start, self.start + self.count - 1)
            };
            let range = if start == end {
                start.to_string()
            } else {
                format!("{start} – {end}")
            };
            if self.japanese {
                format!("全{n}件中 {range}件を表示")
            } else {
                format!("Displaying {range} of {n}")
            }
        } else if self.japanese {
            format!("{n}件の結果")
        } else if n == 1 {
            "1 result found".into()
        } else {
            format!("{n} results found")
        };
        format!(r#"<div class="wp-block-query-total">{message}</div>"#)
    }

    fn numbers(&self, url: &dyn Fn(i64) -> Result<String>) -> Result<String> {
        let mut numbers = BTreeSet::from([1, self.pages]);
        for i in (self.current - 1).max(1)..=(self.current + 1).min(self.pages) {
            numbers.insert(i);
        }
        let mut out = String::from(r#"<div class="wp-block-query-pagination-numbers">"#);
        let mut prior = 0;
        for n in numbers {
            if n > prior + 1 {
                out.push_str(r#"<span class="page-numbers dots" aria-hidden="true">…</span>"#);
            }
            if n == self.current {
                write!(
                    out,
                    r#"<span aria-current="page" class="page-numbers current">{n}</span>"#
                )
                .unwrap();
            } else {
                let label = if self.japanese {
                    format!("{n}ページ目")
                } else {
                    format!("Page {n}")
                };
                write!(
                    out,
                    r#"<a class="page-numbers" aria-label="{label}" href="{}">{n}</a>"#,
                    url(n)?
                )
                .unwrap();
            }
            prior = n;
        }
        out.push_str("</div>");
        Ok(out)
    }

    fn control(
        &self,
        kind: &str,
        a: &Value,
        parent: &Value,
        url: &dyn Fn(i64) -> Result<String>,
    ) -> Result<String> {
        if self.pages <= 1 || self.current > self.pages {
            return Ok(String::new());
        }
        let next = match kind {
            "query-pagination-numbers" => return self.numbers(url),
            "query-pagination-next" if self.current < self.pages => true,
            "query-pagination-previous" if self.current > 1 => false,
            _ => return Ok(String::new()),
        };
        let default = match (self.japanese, next) {
            (true, true) => "次のページ",
            (true, false) => "前のページ",
            (false, true) => "Next Page",
            _ => "Previous Page",
        };
        let label = esc(a["label"]
            .as_str()
            .filter(|l| !l.trim().is_empty() && l.len() <= 256)
            .unwrap_or(default));
        let shown = parent["showLabel"] != false;
        let arrow = match (next, parent["paginationArrow"].as_str(), shown) {
            (true, Some("chevron"), _) => "»",
            (false, Some("chevron"), _) => "«",
            (true, Some("arrow"), _) | (true, _, false) => "→",
            (false, Some("arrow"), _) | (false, _, false) => "←",
            _ => "",
        };
        let arrow = if arrow.is_empty() {
            String::new()
        } else {
            format!(r#"<span aria-hidden="true">{arrow}</span>"#)
        };
        let text = if shown { label.as_str() } else { "" };
        let content = if next {
            format!("{text}{arrow}")
        } else {
            format!("{arrow}{text}")
        };
        let target = if next {
            self.current + 1
        } else {
            self.current - 1
        };
        Ok(format!(
            r#"<a class="wp-block-{kind}" aria-label="{label}" href="{}">{content}</a>"#,
            url(target)?
        ))
    }

    pub(crate) fn navigation(
        &self,
        kind: &str,
        attrs: &Value,
        children: &[Block],
        url: &dyn Fn(i64) -> Result<String>,
    ) -> Result<String> {
        if kind != "query-pagination" {
            return self.control(kind, attrs, &Value::Null, url);
        }
        let mut inner = String::new();
        let mut rendered = BTreeSet::new();
        // Only the three control blocks listed by the pinned core block.json.
        for block in children {
            if let Block::Part { kind, attrs: a, .. } = block
                && matches!(
                    kind.as_str(),
                    "query-pagination-next"
                        | "query-pagination-previous"
                        | "query-pagination-numbers"
                )
                && rendered.insert(kind.as_str())
            {
                inner.push_str(&self.control(kind, a, attrs, url)?);
            }
        }
        if inner.is_empty() {
            return Ok(inner);
        }
        let label = if self.japanese {
            "ページ送り"
        } else {
            "Pagination"
        };
        Ok(format!(
            r#"<nav class="wp-block-query-pagination" aria-label="{label}">{inner}</nav>"#
        ))
    }
}
