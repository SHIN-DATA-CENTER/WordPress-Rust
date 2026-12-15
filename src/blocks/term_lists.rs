//! Generated term controls are local, registry-bound and script-free.
use super::{Ctx, Data, Fault, Result, Value, controls, esc, number, terms, yes};
use crate::terms::Term;
use std::{collections::HashMap, fmt::Write};

const MAX_DEPTH: usize = 12;
pub(super) fn label(s: &str) -> String {
    // Names are data, not shortcode source.
    esc(s).replace('[', "&#91;").replace(']', "&#93;")
}

struct List<'a, 'b> {
    c: &'a Ctx<'b>,
    groups: HashMap<i64, Vec<&'a Term>>,
    counts: bool,
    dropdown: bool,
}

impl List<'_, '_> {
    fn append(&self, id: i64, depth: usize, out: &mut String) {
        let Some(items) = self.groups.get(&id) else {
            return;
        };
        if depth >= MAX_DEPTH {
            return;
        }
        if depth > 0 && !self.dropdown {
            out.push_str(r#"<ul class="children">"#);
        }
        for term in items {
            let count = if self.counts {
                format!(" ({})", term.count)
            } else {
                String::new()
            };
            if self.dropdown {
                write!(
                    out,
                    r#"<option value="{}">{}{}{count}</option>"#,
                    esc(&term.slug),
                    "— ".repeat(depth),
                    esc(&term.name)
                )
                .unwrap();
            } else {
                write!(
                    out,
                    r#"<li class="cat-item cat-item-{}"><a href="{}">{}</a>{count}"#,
                    term.id,
                    label(&term.archive_link(self.c)),
                    label(&term.name)
                )
                .unwrap();
            }
            self.append(term.id, depth + 1, out);
            if !self.dropdown {
                out.push_str("</li>");
            }
        }
        if depth > 0 && !self.dropdown {
            out.push_str("</ul>");
        }
    }
}

fn dropdown(c: &Ctx, tax: &str, a: &Value, options: &str) -> String {
    let ja = c.clock.japanese;
    let (field, default, placeholder) = match tax {
        "category" if ja => ("category_name", "カテゴリー", "カテゴリーを選択"),
        "category" => ("category_name", "Categories", "Select Category"),
        "post_tag" if ja => ("tag", "タグ", "タグを選択"),
        "post_tag" => ("tag", "Tags", "Select Tag"),
        _ => (
            "term",
            c.registry.taxonomies[tax].label.as_str(),
            if ja { "項目を選択" } else { "Select Term" },
        ),
    };
    let hidden = if field == "term" {
        format!(
            r#"<input type="hidden" name="taxonomy" value="{}">"#,
            esc(tax)
        )
    } else {
        String::new()
    };
    let title = a["label"]
        .as_str()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(default)
        .chars()
        .filter(|ch| !ch.is_control())
        .take(160)
        .collect::<String>();
    let visibility = if controls::show_label(a) {
        ""
    } else {
        " wpr-screen-reader"
    };
    let button = if ja { "表示" } else { "View" };
    format!(
        r#"<form class="wp-block-categories wp-block-categories-dropdown" action="{}/" method="get">{hidden}<label><span class="wp-block-categories__label{visibility}">{}</span><select name="{field}" required><option value="">{placeholder}</option>{options}</select></label><button type="submit">{button}</button></form>"#,
        esc(&c.prefix),
        esc(&title)
    )
}

// Avoid authored inline CSS and preserve the public self-only stylesheet policy.
fn points(attr: &Value, fallback: f64) -> f64 {
    let Some(raw) = attr.as_str() else {
        return fallback;
    };
    let Some((n, k)) = raw
        .strip_suffix("pt")
        .map(|v| (v, 1.0))
        .or_else(|| raw.strip_suffix("px").map(|v| (v, 0.75)))
    else {
        return fallback;
    };
    n.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| (v * k).clamp(8.0, 32.0))
        .unwrap_or(fallback)
}

fn tags(c: &Ctx, a: &Value, mut list: Vec<Term>) -> String {
    let lo = points(&a["smallestFontSize"], 8.0);
    let hi = points(&a["largestFontSize"], 22.0).max(lo);
    let min = list.iter().map(|t| t.count).min().unwrap_or(1);
    let max = list.iter().map(|t| t.count).max().unwrap_or(min);
    let scale = |n: i64| (n as f64).ln_1p();
    let span = scale(max) - scale(min);
    list.sort_by_cached_key(|t| (t.name.to_lowercase(), t.id));
    let mut out = String::from(r#"<p class="wp-block-tag-cloud">"#);
    for term in list {
        let weight = if span > 0.0 {
            (scale(term.count) - scale(min)) / span
        } else {
            0.0
        };
        let points = (lo + weight * (hi - lo)).round() as u8;
        write!(
            out,
            r#"<a class="tag-cloud-link tag-link-{} wpr-tag-{points}" href="{}">{}"#,
            term.id,
            label(&term.archive_link(c)),
            label(&term.name)
        )
        .unwrap();
        if yes(&a["showTagCounts"]) {
            write!(
                out,
                r#"<span class="tag-link-count"> ({})</span>"#,
                term.count
            )
            .unwrap();
        }
        out.push_str("</a> ");
    }
    out.push_str("</p>");
    out
}

pub(super) fn render(
    c: &Ctx,
    cloud: bool,
    a: &Value,
    select: bool,
    work: &mut usize,
) -> Result<String> {
    let tax = a["taxonomy"]
        .as_str()
        .unwrap_or(if cloud { "post_tag" } else { "category" });
    if !matches!(tax, "category" | "post_tag") && !c.registry.taxonomies.contains_key(tax) {
        return Ok(String::new());
    }
    let mut q = Data::default();
    q.set("per_page", 100);
    let top = !cloud && yes(&a["showOnlyTopLevel"]);
    let tree = !cloud && !top && yes(&a["showHierarchy"]) && c.registry.hierarchical(tax);
    let empty = !cloud && yes(&a["showEmpty"]);
    q.set("hide_empty", !empty);
    if top {
        q.set("parent", 0);
    }
    if cloud {
        q.set("orderby", "count");
        q.set("order", "desc");
        q.set("per_page", number(&a["numberOfTags"], 45).clamp(1, 100));
    }
    let mut list = terms::listing(c, tax, &q)?.1;
    if !tree && !empty && !top {
        list.retain(|t| t.count > 0);
    }
    if list.is_empty() {
        return Ok(String::new());
    }
    *work = work
        .checked_sub(list.len())
        .ok_or_else(|| Fault::bad("Term list work limit reached."))?;
    if cloud {
        return Ok(tags(c, a, list));
    }
    let mut contents = List {
        c,
        groups: HashMap::new(),
        counts: yes(&a["showPostCounts"]),
        dropdown: select,
    };
    for term in &list {
        contents
            .groups
            .entry(if tree { term.parent } else { 0 })
            .or_default()
            .push(term);
    }
    let mut html = String::new();
    contents.append(0, 0, &mut html);
    if html.is_empty() {
        return Ok(html);
    }
    if select {
        return Ok(dropdown(c, tax, a, &html));
    }
    Ok(format!(
        r#"<ul class="wp-block-categories wp-block-categories-list">{html}</ul>"#
    ))
}
