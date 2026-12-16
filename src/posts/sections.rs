//! Page Break and More markers in classic posts and serialized core blocks.
//! Keep editor source untouched. Only the public singular view selects a page.
use super::{Ctx, Data, Fault, Post, Result, esc, plain_html};
use regex::Regex;
use serde_json::Value;
use std::{fmt::Write as _, sync::LazyLock};

const MAX_PAGES: usize = 100;
static BREAK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?:<!--\s*wp:(?:core/)?nextpage(?:\s+\{[^<>\r\n]*\})?\s*-->\s*)?<!--nextpage-->(?:\s*<!--\s*/wp:(?:core/)?nextpage\s*-->)?|<!--\s*wp:(?:core/)?nextpage(?:\s+\{[^<>\r\n]*\})?\s*/-->"
).unwrap()
});
static MORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?:<!--\s*wp:(?:core/)?more\s*(\{[^\r\n]*?\})?\s*-->\s*)?<!--more([^\r\n]*?)-->(?:\s*<!--noteaser-->)?(?:\s*<!--\s*/wp:(?:core/)?more\s*-->)?"
).unwrap()
});

fn pages(raw: &str) -> Vec<&str> {
    if !raw.contains("nextpage") {
        return vec![raw];
    }
    let body = raw.trim_start();
    let body = match BREAK.find(body) {
        Some(m) if m.start() == 0 => &body[m.end()..],
        _ => raw,
    };
    let result = BREAK.split(body).take(MAX_PAGES + 1).collect::<Vec<_>>();
    // Never silently lose the tail of a very large import.
    if result.len() > MAX_PAGES {
        vec![raw]
    } else {
        result
    }
}

struct Split<'a> {
    lead: &'a str,
    rest: &'a str,
    hide: bool,
    label: String,
}
fn more(raw: &str) -> Option<Split<'_>> {
    if !raw.contains("<!--more") {
        return None;
    }
    let cap = MORE.captures(raw)?;
    let marker = cap.get(0)?;
    let attr = cap
        .get(1)
        .and_then(|m| serde_json::from_str::<Value>(m.as_str()).ok())
        .unwrap_or(Value::Null);
    let printed = cap[2].trim();
    let label = if printed.is_empty() {
        attr["customText"].as_str().unwrap_or_default()
    } else {
        printed
    };
    Some(Split {
        lead: &raw[..marker.start()],
        rest: &raw[marker.end()..],
        hide: raw.contains("<!--noteaser-->") || attr["noTeaser"] == true,
        label: plain_html(
            &label
                .chars()
                .filter(|ch| !ch.is_control())
                .take(160)
                .collect::<String>(),
        ),
    })
}

pub(crate) fn teaser(raw: &str) -> &str {
    let first = pages(raw)[0];
    more(first).map_or(first, |cut| cut.lead)
}

/// Both values are ready for HTML: the fragment contains only a trusted
/// numeric identifier, and the label contains text with no markup.
pub(crate) fn archive_link(post: &Post, japanese: bool) -> (String, String) {
    let default = if japanese {
        "続きを読む"
    } else {
        "Continue reading"
    };
    if let Some(part) = more(pages(&post.content)[0]) {
        (
            format!("#more-{}", post.id),
            if part.label.trim().is_empty() {
                default.into()
            } else {
                part.label
            },
        )
    } else {
        (String::new(), default.into())
    }
}

fn page_url(c: &Ctx, post: &Post, page: usize) -> Result<String> {
    let mut url = post.link(c)?;
    if page == 1 {
        return Ok(url);
    }
    let front = post.kind == "page" && url == format!("{}/", c.base);
    // A real child page with a numeric slug wins during route lookup. Emit
    // the alternate query URL for that page, not a link to the wrong record.
    let shadow=post.kind=="page" && !front && c.db.query_row(
        "SELECT EXISTS(SELECT 1 FROM wp_posts WHERE post_parent=? AND post_name=? AND post_type='page' AND post_status='publish')",
        rusqlite::params![post.id,page.to_string()],|r|r.get::<_,bool>(0)
    )?;
    if shadow || url.contains('?') {
        let separator = if url.contains('?') { '&' } else { '?' };
        write!(url, "{separator}page={page}").unwrap();
    } else {
        let suffix = if url.ends_with('/') { "/" } else { "" };
        let prefix = if front { "page/" } else { "" };
        url = format!("{}/{prefix}{page}{suffix}", url.trim_end_matches('/'));
    }
    Ok(url)
}

fn links(c: &Ctx, post: &Post, selected: usize, total: usize) -> Result<String> {
    if total < 2 {
        return Ok(String::new());
    }
    let (label, prefix) = if c.opt("WPLANG", "en_US")? == "ja" {
        ("記事内のページ", "ページ")
    } else {
        ("Article pages", "Page")
    };
    let mut html = format!(r#"<nav class="page-links" aria-label="{label}">"#);
    for n in 1..=total {
        if n == selected {
            write!(
                html,
                r#"<span class="post-page-numbers current" aria-current="page">{n}</span>"#
            )
            .unwrap();
        } else {
            write!(
                html,
                r#"<a class="post-page-numbers" href="{}" aria-label="{prefix} {n}">{n}</a>"#,
                esc(&page_url(c, post, n)?)
            )
            .unwrap();
        }
    }
    html.push_str("</nav>");
    Ok(html)
}

pub(crate) fn public_body(
    c: &Ctx,
    post: &Post,
    q: &Data,
    route_page: Option<usize>,
    placements: &mut crate::blocks::conversation::Slots,
) -> Result<String> {
    let requested = match q.0.get("page") {
        None => route_page.unwrap_or(1),
        Some(_) => q
            .number("page", 1)
            .ok()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n > 0 && route_page.is_none_or(|path| path == *n))
            .ok_or_else(Fault::not_found)?,
    };
    let source = crate::blocks::article_source(&post.content);
    let chunks = pages(&source);
    let raw = chunks
        .get(requested.checked_sub(1).ok_or_else(Fault::not_found)?)
        .ok_or_else(Fault::not_found)?;
    let mut render = |source: &str| -> Result<String> {
        if source.len() == post.content.len() {
            return crate::blocks::requested_content(c, post, q, Some(placements));
        }
        let mut piece = post.clone();
        piece.content.clear();
        piece.content.push_str(source);
        crate::blocks::requested_content(c, &piece, q, Some(placements))
    };
    let mut html = if let Some(more) = more(raw) {
        let lead = if more.hide && requested == 1 {
            String::new()
        } else {
            render(more.lead)?
        };
        format!(
            r#"{lead}<span id="more-{}"></span>{}"#,
            post.id,
            render(more.rest)?
        )
    } else {
        render(raw)?
    };
    html.push_str(&links(c, post, requested, chunks.len())?);
    Ok(html)
}

/// Called only after exact post/page and old-path resolution failed.
pub(crate) fn suffix(c: &Ctx, path: &str) -> Result<Option<(Post, usize)>> {
    let Some((parent, tail)) = path.rsplit_once('/') else {
        return Ok(None);
    };
    if !tail.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(None);
    }
    let Ok(n) = tail.parse::<usize>() else {
        return Ok(None);
    };
    if n == 0 || n > MAX_PAGES {
        return Ok(None);
    }
    if let Some((post, false)) = crate::permalink::resolve(c, parent)?
        && (!post.unlocked(c)
            || post.content.contains("nextpage") && pages(&post.content).len() > 1)
    {
        return Ok(Some((post, n)));
    }
    Ok(None)
}
