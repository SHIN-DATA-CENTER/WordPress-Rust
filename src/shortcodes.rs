//! A closed set of native classic shortcodes. Never call PHP/plugin callbacks
//! or resolve remote embeds. Parse before final HTML sanitization.
use crate::{
    data::esc,
    error::{Fault, Result},
    posts::Post,
    web::Ctx,
};
use regex::Regex;
use rusqlite::OptionalExtension;
use std::{collections::BTreeMap, fmt::Write as _, sync::LazyLock};

static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<pre\b[^>]*>.*?</pre\s*>|<code\b[^>]*>.*?</code\s*>|<!--.*?-->|<[^>]*>|\[\[?(gallery|playlist|audio|video|caption|wp_caption)\b([^\]\r\n]{0,4096})\]\]?|\[/(audio|video|caption|wp_caption)\]|\[\[?embed(?:\s+[^\]\r\n<>]{0,256})?\]\s*(https?://[^\s\[\]<>]+)\s*\[/embed\]\]?"#).unwrap()
});
static ATTR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|\s)([a-zA-Z_]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"']+))"#).unwrap()
});
fn attributes(raw: &str) -> BTreeMap<String, String> {
    ATTR.captures_iter(raw)
        .filter_map(|cap| {
            let val = (2..=4).find_map(|i| cap.get(i))?;
            Some((cap[1].to_ascii_lowercase(), val.as_str().to_owned()))
        })
        .collect()
}
fn ids(raw: &str) -> Vec<i64> {
    raw.split(',')
        .filter_map(|s| s.trim().parse::<i64>().ok())
        .filter(|x| *x > 0)
        .take(64)
        .collect()
}
fn list(
    c: &Ctx,
    p: &Post,
    kind: &str,
    attrs: &BTreeMap<String, String>,
    remaining: &mut usize,
) -> Result<String> {
    let chosen = attrs.get("ids").or_else(|| attrs.get("include"));
    let mut requested = chosen.map(|s| ids(s)).unwrap_or_default();
    let except = attrs.get("exclude").map(|s| ids(s)).unwrap_or_default();
    let family = match kind {
        "gallery" => "image",
        "playlist" if attrs.get("type").is_some_and(|x| x == "video") => "video",
        "playlist" => "audio",
        _ => kind,
    };
    if chosen.is_none() {
        if matches!(kind, "audio" | "video") {
            let Some(url) = ["src", "mp3", "wav", "ogg", "mp4", "webm"]
                .into_iter()
                .find_map(|k| attrs.get(k))
            else {
                return Ok(String::new());
            };
            let path = if let Some(local) = url.strip_prefix(&c.base) {
                local
            } else if url.starts_with('/') {
                url.strip_prefix(&c.prefix).unwrap_or_default()
            } else {
                return Ok(String::new());
            };
            let Some(name) = path.strip_prefix("/wp-content/uploads/") else {
                return Ok(String::new());
            };
            let file = percent_encoding::percent_decode_str(name).decode_utf8_lossy();
            if let Some(id) =
                c.db.query_row(
                    "SELECT attachment FROM media WHERE filename=?",
                    [file.as_ref()],
                    |r| r.get(0),
                )
                .optional()?
            {
                requested.push(id)
            }
        } else {
            let parent = attrs.get("id").and_then(|x| x.parse().ok()).unwrap_or(p.id);
            if parent <= 0 {
                return Ok(String::new());
            }
            let mut q=c.db.prepare("SELECT ID FROM wp_posts WHERE post_type='attachment' AND post_status='inherit' AND post_parent=? AND post_mime_type LIKE ? ORDER BY menu_order,ID LIMIT 64")?;
            requested = q
                .query_map(rusqlite::params![parent, format!("{family}/%")], |r| {
                    r.get(0)
                })?
                .collect::<rusqlite::Result<Vec<i64>>>()?;
        }
    }
    let mut out = String::new();
    for id in requested.into_iter().filter(|id| !except.contains(id)) {
        *remaining = remaining
            .checked_sub(1)
            .ok_or_else(|| Fault::bad("Too many embedded media references."))?;
        let Some((filename,alt,caption,mime))=c.db.query_row("SELECT filename,substr(alt_text,1,4096),substr(post_excerpt,1,4096),post_mime_type FROM media JOIN wp_posts ON ID=attachment WHERE attachment=? AND post_type='attachment' AND post_status='inherit' AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=wp_posts.ID)",[id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).optional()?else{continue;};
        if mime.split('/').next() != Some(family) {
            continue;
        }
        let src = format!("{}/wp-content/uploads/{}", c.base, esc(&filename));
        if family == "image" {
            let size = attrs.get("size").map(String::as_str).unwrap_or("thumbnail");
            let preview =
                c.db.query_row(
                    "SELECT filename FROM media_sizes WHERE attachment=? AND size=?",
                    rusqlite::params![id, size],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .unwrap_or(filename);
            let image = format!(
                "<img loading=\"lazy\" src=\"{}/wp-content/uploads/{}\" alt=\"{}\">",
                c.base,
                esc(&preview),
                esc(&alt)
            );
            out.push_str("<figure class=\"gallery-item\">");
            match attrs.get("link").map(String::as_str) {
                Some("none") => out.push_str(&image),
                Some("file") => write!(out, "<a href=\"{src}\">{image}</a>").unwrap(),
                _ => write!(
                    out,
                    "<a href=\"{}/?attachment_id={id}\">{image}</a>",
                    c.base
                )
                .unwrap(),
            }
            if !caption.is_empty() {
                write!(out, "<figcaption>{}</figcaption>", esc(&caption)).unwrap();
            }
            out.push_str("</figure>");
        } else if matches!(family, "audio" | "video") {
            write!(
                out,
                "<{family} controls preload=\"metadata\" src=\"{src}\"></{family}>"
            )
            .unwrap();
        }
    }
    if out.is_empty() {
        return Ok(out);
    }
    let class = if kind == "gallery" {
        let n = attrs
            .get("columns")
            .and_then(|x| x.parse::<usize>().ok())
            .unwrap_or(3)
            .clamp(1, 9);
        format!("gallery gallery-columns-{n}")
    } else {
        format!("wp-{kind}")
    };
    Ok(format!("<div class=\"{class}\">{out}</div>"))
}
pub fn render(c: &Ctx, p: &Post, source: &str) -> Result<String> {
    if !source.contains('[') {
        return Ok(crate::posts::render(source));
    }
    let mut out = String::new();
    let mut pos = 0;
    let mut remaining = 256usize;
    let mut caption = false;
    for cap in TOKEN.captures_iter(source) {
        let m = cap.get(0).unwrap();
        if m.as_str().starts_with('<') {
            continue;
        }
        out.push_str(&source[pos..m.start()]);
        pos = m.end();
        if m.as_str().starts_with("[[") && m.as_str().ends_with("]]") {
            out.push_str(&m.as_str()[1..m.as_str().len() - 1]);
        } else if let Some(end) = cap.get(3) {
            if matches!(
                end.as_str().to_ascii_lowercase().as_str(),
                "caption" | "wp_caption"
            ) && caption
            {
                out.push_str("</figure>");
                caption = false;
            }
        } else {
            if remaining == 0 {
                return Ok(crate::posts::render(source));
            }
            remaining -= 1;
            if let Some(url) = cap.get(4) {
                match crate::oembed::local_card(c, url.as_str())? {
                    Some(html) => out.push_str(&html),
                    None => out.push_str(m.as_str()),
                }
                continue;
            }
            let kind = cap[1].to_ascii_lowercase();
            if matches!(kind.as_str(), "caption" | "wp_caption") {
                if !caption {
                    out.push_str("<figure class=\"wp-caption\">");
                    caption = true;
                }
            } else {
                match list(c, p, &kind, &attributes(&cap[2]), &mut remaining) {
                    Ok(html) if !html.is_empty() => out.push_str(&html),
                    Ok(_) => out.push_str(m.as_str()),
                    Err(Fault(axum::http::StatusCode::BAD_REQUEST, _, _)) => {
                        return Ok(crate::posts::render(source));
                    }
                    Err(e) => return Err(e),
                }
            }
        }
    }
    out.push_str(&source[pos..]);
    if caption {
        out.push_str("</figure>");
    }
    Ok(crate::posts::render(&out))
}
pub(crate) fn remap(
    markup: &str,
    mut lookup: impl FnMut(i64) -> Result<Option<i64>>,
) -> Result<(String, usize, usize)> {
    if !markup.contains('[') {
        return Ok((markup.into(), 0, 0));
    }
    let mut out = String::new();
    let mut pos = 0;
    let (mut changed, mut missing) = (0, 0);
    for token in TOKEN.captures_iter(markup) {
        if !matches!(
            token
                .get(1)
                .map(|m| m.as_str().to_ascii_lowercase())
                .as_deref(),
            Some("gallery" | "playlist" | "audio" | "video")
        ) || token[0].starts_with("[[")
        {
            continue;
        }
        let body = token.get(2).unwrap();
        for attr in ATTR.captures_iter(body.as_str()) {
            if !matches!(
                attr[1].to_ascii_lowercase().as_str(),
                "ids" | "include" | "exclude" | "id"
            ) {
                continue;
            }
            let Some(value) = (2..=4).find_map(|i| attr.get(i)) else {
                continue;
            };
            if value.as_str().split(',').count() > 64 {
                return Err(Fault::bad("A media shortcode has more than 64 references."));
            }
            let (start, end) = (body.start() + value.start(), body.start() + value.end());
            let mut ids_new = vec![];
            let before = changed + missing;
            for old in ids(value.as_str()) {
                match lookup(old)? {
                    Some(id) => {
                        if id != old {
                            changed += 1;
                        }
                        ids_new.push(id.to_string());
                    }
                    None => {
                        missing += 1;
                        ids_new.push("0".into());
                    }
                }
            }
            if before != changed + missing {
                out.push_str(&markup[pos..start]);
                out.push_str(&ids_new.join(","));
                pos = end;
            }
        }
    }
    out.push_str(&markup[pos..]);
    Ok((out, changed, missing))
}
