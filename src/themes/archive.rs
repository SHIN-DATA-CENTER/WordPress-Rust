//! Typed public query headings. The only source of context is an actual
//! archive/search request, never a block in a post or a nested Query Loop.
use crate::{
    data::{Data, esc},
    error::{Fault, Result},
    terms::Term,
    web::Ctx,
};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Archive,
    Search,
}
#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub target: Target,
    key: &'static str,
    level: u8,
}
fn unsupported() -> Fault {
    Fault::bad(
        "Use one self-closing archive or search query title with level 1–6, or review this template manually.",
    )
}
fn boolean(attrs: &Value, key: &str) -> Result<bool> {
    attrs
        .get(key)
        .map_or(Ok(true), |v| v.as_bool().ok_or_else(unsupported))
}
/// Encode only finite structural choices, not arbitrary block JSON or CSS.
pub(crate) fn from_block(a: &Value) -> Result<String> {
    let key = match a["type"].as_str() {
        Some("archive") if boolean(a, "showPrefix")? => "archiveTitle",
        Some("archive") => "archiveName",
        Some("search") if boolean(a, "showSearchTerm")? => "searchTitle",
        Some("search") => "searchHeading",
        _ => return Err(unsupported()),
    };
    if a["metadata"].get("bindings").is_some() {
        return Err(unsupported());
    }
    let level = match a.get("level") {
        None => 1,
        Some(v) => v
            .as_u64()
            .filter(|v| (1..=6).contains(v))
            .ok_or_else(unsupported)?,
    };
    let suffix = if level == 1 {
        String::new()
    } else {
        format!(":{level}")
    };
    Ok(format!("{{{{{key}{suffix}}}}}"))
}
pub(super) fn parse(key: &str) -> Option<Slot> {
    let (name, level) = key.split_once(':').unwrap_or((key, "1"));
    if !matches!(level, "1" | "2" | "3" | "4" | "5" | "6") {
        return None;
    }
    let (key, target) = match name {
        "archiveTitle" => ("archiveTitle", Target::Archive),
        "archiveName" => ("archiveName", Target::Archive),
        "searchTitle" => ("searchTitle", Target::Search),
        "searchHeading" => ("searchHeading", Target::Search),
        _ => return None,
    };
    Some(Slot {
        target,
        key,
        level: level.as_bytes()[0] - b'0',
    })
}

pub(crate) struct Heading {
    target: Option<Target>,
    name: String,
    caption: String,
    description: String,
    fallback: String,
    label: String,
    pub(super) listing: super::listing::Listing,
}
fn localized(ja: bool, en: &'static str, jp: &'static str) -> &'static str {
    if ja { jp } else { en }
}
impl Heading {
    pub(crate) fn new(
        c: &Ctx,
        q: &Data,
        label: &str,
        view: &str,
        term: Option<&Term>,
        total: i64,
        listing: super::listing::Listing,
    ) -> Self {
        let ja = c.clock.japanese;
        let fallback = format!(
            "<header class=\"intro\"><h1>{}</h1><span>{total:02}</span></header>",
            esc(label)
        );
        let target = match view {
            "search" => Some(Target::Search),
            "author" | "category" | "tag" | "date" | "taxonomy" | "archive" => {
                Some(Target::Archive)
            }
            _ => None,
        };
        let mut name = esc(label);
        let caption = if target == Some(Target::Search) {
            name = localized(ja, "Search results", "検索結果").into();
            let search = esc(q.text("search", ""));
            if ja {
                format!("検索結果: 「{search}」")
            } else {
                format!("Search results for: “{search}”")
            }
        } else {
            let prefix = match view {
                "category" => localized(ja, "Category", "カテゴリー"),
                "tag" => localized(ja, "Tag", "タグ"),
                "author" => localized(ja, "Author", "投稿者"),
                "date" if q.has("wpr_archive_week") => localized(ja, "Week", "週"),
                "date" => match label.bytes().filter(u8::is_ascii_digit).count() {
                    4 => localized(ja, "Year", "年"),
                    6 => localized(ja, "Month", "月"),
                    _ => localized(ja, "Day", "日"),
                },
                "taxonomy" if q.has("format") => localized(ja, "Format", "フォーマット"),
                "taxonomy" => term
                    .and_then(|t| c.registry.taxonomies.get(&t.tax))
                    .map_or("", |t| t.label.as_str()),
                "archive" => localized(ja, "Archives", "アーカイブ"),
                _ => "",
            };
            if prefix.is_empty() {
                name.clone()
            } else {
                format!("{}: <span>{name}</span>", esc(prefix))
            }
        };
        let description = term
            .filter(|t| !t.description.trim().is_empty())
            .map_or_else(String::new, |t| {
                format!(
                    "<div class=\"wp-block-term-description\"><p>{}</p></div>",
                    esc(&t.description)
                )
            });
        Self {
            target,
            name,
            caption,
            description,
            fallback,
            label: esc(label),
            listing,
        }
    }
    pub(super) fn render(&self, key: &str) -> String {
        if matches!(key, "queryTotal" | "queryRange") {
            return self.listing.total(key == "queryRange");
        }
        if key == "archiveDescription" {
            return self.description.clone();
        }
        let Some(slot) = parse(key).filter(|s| Some(s.target) == self.target) else {
            return String::new();
        };
        let title = if matches!(slot.key, "archiveTitle" | "searchTitle") {
            &self.caption
        } else {
            &self.name
        };
        let level = slot.level;
        format!("<h{level} class=\"wp-block-query-title\">{title}</h{level}>")
    }
    pub(super) fn content(&self, template: &str, list: &str) -> String {
        let has_heading = template
            .split("{{")
            .skip(1)
            .filter_map(|s| s.split_once("}}"))
            .any(|(key, _)| parse(key).is_some_and(|v| Some(v.target) == self.target));
        let mut output = if has_heading {
            String::new()
        } else if template.contains("{{queryTotal}}") || template.contains("{{queryRange}}") {
            format!(r#"<header class="intro"><h1>{}</h1></header>"#, self.label)
        } else {
            self.fallback.clone()
        };
        output.push_str(list);
        if super::listing::slot(template).is_none() {
            output.push_str(&self.listing.fallback());
        }
        output
    }
}
