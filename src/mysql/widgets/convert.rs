//! Native, closed mapping. Never copy opaque block markup, execute
//! source hooks, fetch a feed, or reinterpret a custom widget's settings.
use super::data::Field;
use crate::{
    blocks::{Block, tree},
    data::esc,
};
use serde_json::{Value, json};

type Converted<T> = std::result::Result<T, &'static str>;

fn token(kind: &str, value: Value) -> String {
    let data = value
        .to_string()
        .replace("--", r"\u002d\u002d")
        .replace('<', r"\u003c")
        .replace('>', r"\u003e")
        .replace('&', r"\u0026");
    format!("<!-- wp:{kind} {data} /-->")
}

fn plain(text: &str, maximum: usize) -> Converted<String> {
    if text.len() > maximum
        || text.contains(['<', '>', '[', ']'])
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("non-plain-text");
    }
    Ok(esc(text))
}
fn block_widgets(raw: &str) -> Converted<String> {
    // A block widget may combine multiple self-contained lists or controls.
    if raw.len() > 65536 {
        return Err("block-limit");
    }
    let nodes = tree(raw).map_err(|_| "malformed-block")?;
    if nodes.len() > 32 {
        return Err("block-limit");
    }
    let mut out = String::new();
    for node in nodes {
        let (kind, attrs) = match node {
            Block::Text(s) if s.trim().is_empty() => continue,
            Block::Part { kind, attrs, inner } if inner.is_empty() => (kind, attrs),
            _ => return Err("block-layout"),
        };
        let fields: &[&str] = match kind.as_str() {
            "calendar" | "page-list" => &[],
            "archives" => &["type", "showPostCounts", "displayAsDropdown", "showLabel"],
            "categories" => &[
                "showPostCounts",
                "showHierarchy",
                "displayAsDropdown",
                "showOnlyTopLevel",
                "showEmpty",
            ],
            "tag-cloud" => &["showTagCounts", "numberOfTags", "taxonomy"],
            "search" => &[
                "label",
                "showLabel",
                "placeholder",
                "buttonText",
                "buttonPosition",
            ],
            "latest-comments" => &[
                "commentsToShow",
                "displayAvatar",
                "displayDate",
                "displayExcerpt",
                "displayContent",
            ],
            "latest-posts" => &[
                "postsToShow",
                "displayAuthor",
                "displayPostDate",
                "order",
                "orderBy",
                "displayFeaturedImage",
                "displayPostContent",
                "displayPostContentRadio",
                "excerptLength",
            ],
            _ => return Err("unsupported-block"),
        };
        for (name, value) in attrs.as_object().ok_or("block-fields")? {
            if !fields.contains(&name.as_str()) {
                return Err("block-fields");
            }
            let valid = match name.as_str() {
                "numberOfTags" | "postsToShow" | "commentsToShow" => {
                    value.as_i64().is_some_and(|n| (1..=100).contains(&n))
                }
                "excerptLength" => value.as_i64().is_some_and(|n| (1..=500).contains(&n)),
                "taxonomy" => matches!(value.as_str(), Some("category" | "post_tag")),
                "displayContent" => matches!(value.as_str(), Some("none" | "excerpt" | "full")),
                "displayPostContentRadio" => {
                    matches!(value.as_str(), Some("excerpt" | "full_post"))
                }
                "orderBy" => matches!(value.as_str(), Some("date" | "title" | "modified" | "id")),
                "order" => matches!(value.as_str(), Some("asc" | "desc")),
                "type" => matches!(
                    value.as_str(),
                    Some("monthly" | "yearly" | "daily" | "weekly" | "postbypost" | "alpha")
                ),
                "label" | "placeholder" | "buttonText" => {
                    value.as_str().is_some_and(|s| plain(s, 160).is_ok())
                }
                "buttonPosition" => matches!(value.as_str(), Some("no-button" | "button-outside")),
                _ => value.is_boolean(),
            };
            if !valid {
                return Err("block-fields");
            }
        }
        out.push_str(&token(&kind, attrs));
    }
    if out.is_empty() {
        return Err("empty-widget");
    }
    Ok(out)
}

pub(super) fn instance(kind: &str, fields: &Field) -> Converted<String> {
    let keys: &[&str] = match kind {
        "archives" => &["title", "count", "dropdown"],
        "calendar" | "search" => &["title"],
        "categories" => &["title", "count", "dropdown", "hierarchical"],
        "recent-posts" => &["title", "number", "show_date"],
        "recent-comments" => &["title", "number"],
        "tag_cloud" => &["title", "taxonomy", "count"],
        "pages" => &["title", "sortby", "exclude"],
        "text" => &["title", "text", "filter", "visual"],
        "block" => &["content"],
        _ => return Err("unsupported-widget"),
    };
    let entries = fields.fields().ok_or("invalid-settings")?;
    if entries
        .iter()
        .any(|(key, value)| !keys.contains(key) || value.text().is_none())
    {
        return Err("unknown-settings");
    }
    let read = |name: &str| fields.get(name).and_then(Field::text).unwrap_or("").trim();
    let flag = |name: &str| match read(name) {
        "" | "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("invalid-toggle"),
    };
    let count = || match read("number") {
        "" | "0" => Ok(5),
        raw => raw
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=100).contains(n))
            .ok_or("invalid-count"),
    };
    let mut out = String::new();
    if !read("title").is_empty() {
        let title = plain(read("title"), 512)?;
        out.push_str(&format!(r#"<!-- wp:heading {{"level":2}} --><h2 class="wp-block-heading">{title}</h2><!-- /wp:heading -->"#));
    }
    let value = match kind {
        "archives" => token(
            "archives",
            json!({"showPostCounts":flag("count")?,"displayAsDropdown":flag("dropdown")?}),
        ),
        "calendar" => token("calendar", json!({})),
        "search" => token("search", json!({"showLabel":read("title").is_empty()})),
        "categories" => token(
            "categories",
            json!({"showPostCounts":flag("count")?,"displayAsDropdown":flag("dropdown")?,"showHierarchy":flag("hierarchical")?}),
        ),
        "recent-posts" => token(
            "latest-posts",
            json!({"postsToShow":count()?,"displayPostDate":flag("show_date")?}),
        ),
        "recent-comments" => token(
            "latest-comments",
            json!({"commentsToShow":count()?,"displayAvatar":false,"displayContent":"none","displayDate":false}),
        ),
        "tag_cloud" => {
            let tax = match read("taxonomy") {
                "" | "post_tag" => "post_tag",
                "category" => "category",
                _ => return Err("custom-taxonomy"),
            };
            token(
                "tag-cloud",
                json!({"taxonomy":tax,"showTagCounts":flag("count")?}),
            )
        }
        "pages" => {
            if !read("exclude").is_empty() || read("sortby") != "menu_order" {
                return Err("page-order-or-exclusions");
            }
            token("page-list", json!({}))
        }
        "text" => {
            let body = plain(read("text"), 16384)?;
            if body.is_empty() {
                return Err("empty-widget");
            }
            format!(
                "<!-- wp:paragraph --><p>{}</p><!-- /wp:paragraph -->",
                body.replace("\r\n", "\n").replace('\n', "<br>")
            )
        }
        "block" => block_widgets(read("content"))?,
        _ => return Err("unsupported-widget"),
    };
    out.push_str(&value);
    Ok(out)
}
