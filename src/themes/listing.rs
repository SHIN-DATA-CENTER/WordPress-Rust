//! Public archive controls. No query parameters other than those selected by
//! the public route may flow into a pager link. The page size and visibility
//! always come from the Rust request; a template cannot widen a result set.
use crate::{
    blocks::{Block, ListingDisplay},
    data::{Data, Page, esc},
    error::{Fault, Result},
    web::Ctx,
};
use serde_json::{Value, json};
use std::fmt::Write as _;

#[derive(Clone, Copy)]
pub(super) struct Pager<'a> {
    shape: &'a str,
    arrow: &'a str,
    show: bool,
}
pub(super) fn parse(key: &str) -> Option<Pager<'_>> {
    let (shape, style) = key.split_once(':').unwrap_or((key, ""));
    if !matches!(shape, "queryPagination" | "queryButtons" | "queryNumbers") {
        return None;
    }
    if shape == "queryNumbers" && key.contains(':') {
        return None;
    }
    let (arrow, show) = match style {
        "" if !key.contains(':') => ("none", true),
        "arrow" | "chevron" => (style, true),
        "arrow-icons" => ("arrow", false),
        "chevron-icons" => ("chevron", false),
        _ => return None,
    };
    Some(Pager { shape, arrow, show })
}
fn unsupported() -> Fault {
    Fault::bad(
        "Use one standard query total or pagination block. Bindings, custom labels and reordered controls need manual review.",
    )
}
pub(crate) fn total_slot(attrs: &Value) -> Result<&'static str> {
    if attrs["metadata"].get("bindings").is_some() {
        return Err(unsupported());
    }
    match attrs.get("displayType").map(Value::as_str) {
        None | Some(Some("total-results")) => Ok("{{queryTotal}}"),
        Some(Some("range-display")) => Ok("{{queryRange}}"),
        _ => Err(unsupported()),
    }
}
pub(crate) fn navigation_slot(attrs: &Value, inner: &[Block]) -> Result<String> {
    if attrs["metadata"].get("bindings").is_some() {
        return Err(unsupported());
    }
    let mut keys = vec![];
    for child in inner {
        match child {
            Block::Text(t) if t.trim().is_empty() => (),
            Block::Part { kind, attrs, inner }
                if inner.is_empty()
                    && attrs.get("label").is_none()
                    && attrs["metadata"].get("bindings").is_none() =>
            {
                keys.push(kind.as_str());
            }
            _ => return Err(unsupported()),
        }
    }
    let shape = match keys.as_slice() {
        [
            "query-pagination-previous",
            "query-pagination-numbers",
            "query-pagination-next",
        ] => "queryPagination",
        ["query-pagination-previous", "query-pagination-next"] => "queryButtons",
        ["query-pagination-numbers"] => "queryNumbers",
        _ => return Err(unsupported()),
    };
    let arrow = attrs
        .get("paginationArrow")
        .map_or(Some("none"), Value::as_str)
        .ok_or_else(unsupported)?;
    let show = attrs
        .get("showLabel")
        .map_or(Some(true), Value::as_bool)
        .ok_or_else(unsupported)?;
    let style = match (arrow, show) {
        ("none", true) => "",
        ("arrow", true) => ":arrow",
        ("chevron", true) => ":chevron",
        ("none" | "arrow", false) => ":arrow-icons",
        ("chevron", false) => ":chevron-icons",
        _ => return Err(unsupported()),
    };
    let style = if shape == "queryNumbers" { "" } else { style };
    Ok(format!("{{{{{shape}{style}}}}}"))
}

pub(crate) struct Listing {
    summary: ListingDisplay,
    path: String,
    suffix: String,
}
impl Listing {
    pub(crate) fn new(
        c: &Ctx,
        q: &Data,
        path: &str,
        view: &str,
        page: Page,
        total: i64,
        count: usize,
    ) -> Result<Self> {
        let mut params = url::form_urlencoded::Serializer::new(String::new());
        if path == "/" {
            if let Some(source) = q.0.get("post_type").and_then(Value::as_str) {
                params.append_pair("post_type", source);
            }
            match view {
                "date" => {
                    params.append_pair("m", q.text("wpr_archive_date", ""));
                    if let Some(week) = q.text("wpr_archive_week", "").get(4..) {
                        params.append_pair("w", week.strip_prefix('0').unwrap_or(week));
                    }
                }
                "home" => {
                    params.append_pair("page_id", &c.opt("page_for_posts", "0")?);
                }
                "author" => {
                    params.append_pair("author", &q.number("author", 0)?.to_string());
                }
                _ => {}
            }
        }
        if q.has("format") {
            params.append_pair("post_format", q.text("format", ""));
        }
        if q.has("search") {
            params.append_pair("s", q.text("search", ""));
            let by = q.text("orderby", "relevance");
            if by != "relevance" {
                params.append_pair("orderby", by);
            }
            if q.text("order", "") == "asc" {
                params.append_pair("order", "asc");
            }
        }
        let mut suffix = params.finish();
        if !suffix.is_empty() {
            suffix.insert(0, '&');
        }
        Ok(Self {
            summary: ListingDisplay {
                current: page.n,
                pages: page.pages(total),
                start: page.offset + 1,
                count: count as i64,
                total,
                japanese: c.clock.japanese,
            },
            path: format!("{}{path}", c.prefix),
            suffix,
        })
    }
    fn link(&self, to: i64) -> String {
        esc(&format!("{}?paged={to}{}", self.path, self.suffix))
    }
    pub(super) fn total(&self, range: bool) -> String {
        self.summary
            .total(&json!({"displayType":if range{"range-display"}else{"total-results"}}))
    }
    pub(super) fn fallback(&self) -> String {
        let (label, previous, next) = if self.summary.japanese {
            ("ページ送り", "← 前のページ", "次のページ →")
        } else {
            ("Pagination", "← Newer", "Older →")
        };
        let mut out = format!(r#"<nav class="pagination" aria-label="{label}">"#);
        let current = self.summary.current;
        for (n, text) in [(current - 1, previous), (current + 1, next)] {
            if n > 0 && n <= self.summary.pages {
                write!(out, r#"<a href="{}">{text}</a>"#, self.link(n)).unwrap();
            }
        }
        out.push_str("</nav>");
        out
    }
    pub(super) fn navigation(&self, pager: Pager<'_>) -> Result<String> {
        let keys: &[&str] = match pager.shape {
            "queryButtons" => &["previous", "next"],
            "queryNumbers" => &["numbers"],
            _ => &["previous", "numbers", "next"],
        };
        let attrs = json!({"paginationArrow":pager.arrow,"showLabel":pager.show});
        let children = keys
            .iter()
            .map(|key| Block::Part {
                kind: format!("query-pagination-{key}"),
                attrs: Value::Null,
                inner: Vec::new(),
            })
            .collect::<Vec<_>>();
        self.summary
            .navigation("query-pagination", &attrs, &children, &|n| Ok(self.link(n)))
    }
}
pub(super) fn slot(template: &str) -> Option<Pager<'_>> {
    template
        .split("{{")
        .skip(1)
        .filter_map(|s| s.split_once("}}"))
        .find_map(|(key, _)| parse(key))
}
