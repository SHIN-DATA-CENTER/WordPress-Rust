//! Saved playlist and social-list blocks. Files are resolved from the current
//! site's public media rows. A URL in source is never a network fetch target.
use super::{Block, Ctx, Fault, Post, Renderer, Result, esc, number, query_loop};
use regex::Regex;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::sync::LazyLock;

const MAX_ROWS: usize = 64;
static START: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)^\s*<figure(?:\s[^<>]*)?>\s*<ol(?:\s[^<>]*)?>\s*$"#).unwrap()
});
static END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)^\s*</ol>\s*(?:<figcaption(?:\s[^<>]*)?>(.*?)</figcaption>\s*)?</figure>\s*$"#,
    )
    .unwrap()
});
static SOCIAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)^\s*<ul(?:\s[^<>]*)?>\s*$"#).unwrap());

fn label(s: &str) -> String {
    esc(s).replace('[', "&#91;").replace(']', "&#93;")
}
fn text<'a>(attrs: &'a Value, key: &str) -> Option<&'a str> {
    attrs[key]
        .as_str()
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control))
}
fn enabled(attrs: &Value, key: &str) -> bool {
    attrs[key].as_bool().unwrap_or(true)
}

fn social(attrs: &Value, new_tab: bool) -> String {
    if !attrs["metadata"]["bindings"].is_null() {
        return String::new();
    }
    let Some(url) = text(attrs, "url").filter(|url| crate::data::link(url).is_ok()) else {
        return String::new();
    };
    let service = text(attrs, "service")
        .filter(|v| v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .unwrap_or("link");
    let service_name = match service {
        "github" => "GitHub",
        "wordpress" => "WordPress",
        "youtube" => "YouTube",
        "x" => "X",
        "linkedin" => "LinkedIn",
        "instagram" => "Instagram",
        "mastodon" => "Mastodon",
        "bluesky" => "Bluesky",
        "facebook" => "Facebook",
        "tiktok" => "TikTok",
        "spotify" => "Spotify",
        "twitch" => "Twitch",
        "telegram" => "Telegram",
        "discord" => "Discord",
        "link" => "Link",
        _ => service,
    };
    let name = label(text(attrs, "label").unwrap_or(service_name));
    let target = if new_tab { " target=\"_blank\"" } else { "" };
    format!(
        r#"<li class="wp-social-link wp-social-link-{service}"><a href="{}"{target}>{name}</a></li>"#,
        esc(url)
    )
}

fn uploaded(c: &Ctx, src: &str, id: Option<i64>, family: &str) -> Result<Option<(String, String)>> {
    let path = if src.starts_with('/') {
        src.strip_prefix(&c.prefix)
    } else {
        src.strip_prefix(&c.base)
    };
    let Some(file) = path.and_then(|v| v.strip_prefix("/wp-content/uploads/")) else {
        return Ok(None);
    };
    if file.contains(['?', '#', '/', '\\']) {
        return Ok(None);
    }
    let Ok(name) = percent_encoding::percent_decode_str(file).decode_utf8() else {
        return Ok(None);
    };
    if !crate::paths::component(&name)
        || name.contains(['?', '#', '%'])
        || id.is_some_and(|n| n <= 0)
    {
        return Ok(None);
    }
    let found=c.db.query_row("SELECT p.post_mime_type,substr(p.post_title,1,512) FROM media m JOIN wp_posts p ON m.attachment=p.ID
       WHERE m.filename=?1 AND (?2 IS NULL OR p.ID=?2) AND p.post_type='attachment' AND p.post_status='inherit'
       AND length(m.bytes)>0 AND NOT EXISTS (SELECT 1 FROM post_passwords WHERE post_id=p.ID)",
        params![name.as_ref(),id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?;
    let Some((mime, title)) =
        found.filter(|(mime, _)| mime.split_once('/').is_some_and(|(s, _)| s == family))
    else {
        return Ok(None);
    };
    if crate::media::binary::allowed(&mime).is_none() {
        return Ok(None);
    }
    Ok(Some((
        format!("{}/wp-content/uploads/{}", c.base, esc(&name)),
        title,
    )))
}

fn track(c: &Ctx, attrs: &Value, group: &Value) -> Result<String> {
    let Some(src) = text(attrs, "src") else {
        return Ok(String::new());
    };
    if !attrs["metadata"]["bindings"].is_null() {
        return Ok(String::new());
    }
    let kind = group["type"]
        .as_str()
        .or_else(|| attrs["type"].as_str())
        .unwrap_or("audio");
    if !matches!(kind, "audio" | "video") {
        return Ok(String::new());
    }
    let id = attrs.get("id").map(|n| number(n, 0));
    let Some((url, title)) = uploaded(c, src, id, kind)? else {
        return Ok(String::new());
    };
    let name = label(
        text(attrs, "title")
            .or_else(|| (!title.trim().is_empty()).then_some(title.as_str()))
            .unwrap_or("Untitled"),
    );
    let mut line = String::from("<li class=\"wp-block-playlist-track\">");
    if enabled(group, "showImages")
        && let Some(src) = text(attrs, "image")
        && let Some((image, _)) = uploaded(c, src, None, "image")?
    {
        let alt = label(text(attrs, "imageAlt").unwrap_or(""));
        line.push_str(&format!(
            r#"<img loading="lazy" class="wpr-cover" src="{image}" alt="{alt}">"#
        ));
    }
    line.push_str(&format!("<strong>{name}</strong>"));
    if enabled(group, "showArtists")
        && let Some(s) = text(attrs, "artist")
    {
        line.push_str(&format!(" · {}", label(s)));
    }
    if enabled(group, "showTrackLength")
        && let Some(s) = text(attrs, "length")
    {
        line.push_str(&format!(" ({})", label(s)));
    }
    line.push_str(&format!(r#"<{kind} controls preload="none" aria-label="{name}" src="{url}"><a href="{url}">{name}</a></{kind}></li>"#));
    Ok(line)
}

impl Renderer<'_, '_> {
    pub(super) fn linked(
        &mut self,
        kind: &str,
        attrs: &Value,
        inner: &[Block],
        post: &Post,
        rows: Option<&query_loop::Loop>,
        depth: usize,
    ) -> Result<()> {
        let playlist = kind == "playlist";
        let expected = if playlist {
            "playlist-track"
        } else {
            "social-link"
        };
        let mut children = Vec::new();
        let mut saved_caption = None;
        let mut wrapper = false;
        let mut closed = false;
        for part in inner {
            match part {
                Block::Text(s) if s.trim().is_empty() => {}
                Block::Text(s)
                    if !wrapper
                        && children.is_empty()
                        && s.len() < 16384
                        && (if playlist {
                            START.is_match(s)
                        } else {
                            SOCIAL.is_match(s)
                        }) =>
                {
                    wrapper = true
                }
                Block::Text(s) if wrapper && !closed && s.len() < 16384 => {
                    if playlist {
                        let Some(cap) = END.captures(s) else {
                            return self.render(inner, post, rows, depth);
                        };
                        saved_caption = cap.get(1).map(|c| c.as_str());
                    } else if s.trim() != "</ul>" {
                        return self.render(inner, post, rows, depth);
                    }
                    closed = true;
                }
                Block::Part { kind, attrs, inner }
                    if !closed && kind == expected && inner.is_empty() =>
                {
                    children.push(attrs)
                }
                _ => return self.render(inner, post, rows, depth),
            }
        }
        if wrapper != closed || children.len() > MAX_ROWS {
            return self.render(inner, post, rows, depth);
        }
        self.operations = self
            .operations
            .checked_sub(children.len())
            .ok_or_else(|| Fault::bad("Block work limit reached."))?;
        let mut body = String::new();
        let new_tab = attrs["openInNewTab"].as_bool() == Some(true);
        for item in children {
            if playlist {
                body.push_str(&track(self.c, item, attrs)?);
            } else {
                body.push_str(&social(item, new_tab));
            }
        }
        if body.is_empty() {
            return Ok(());
        }
        if !playlist {
            return self.add(&format!(
                r#"<ul class="wp-block-social-links wpr-social">{body}</ul>"#
            ));
        }
        let list = if enabled(attrs, "showNumbers") {
            "ol"
        } else {
            "ul"
        };
        let mut items = format!(r#"<{list} class="wp-block-playlist__tracklist">{body}</{list}>"#);
        if !enabled(attrs, "showTracklist") {
            let title = if self.c.opt("WPLANG", "en_US")? == "ja" {
                "トラック一覧"
            } else {
                "Tracks"
            };
            items = format!("<details><summary>{title}</summary>{items}</details>");
        }
        let caption = text(attrs, "caption")
            .or(saved_caption)
            .map(|s| {
                let plain = ammonia::Builder::empty()
                    .clean(s)
                    .to_string()
                    .replace('[', "&#91;")
                    .replace(']', "&#93;");
                format!("<figcaption>{plain}</figcaption>")
            })
            .unwrap_or_default();
        self.add(&format!(
            r#"<figure class="wp-block-playlist wpr-playlist">{items}{caption}</figure>"#
        ))
    }
    pub(super) fn linked_child(&mut self, kind: &str, attrs: &Value) -> Result<()> {
        let raw = if kind == "playlist-track" {
            track(self.c, attrs, &Value::Null)?
        } else {
            social(attrs, false)
        };
        self.add(&raw)
    }
}
