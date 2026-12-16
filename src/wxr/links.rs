//! Reference rewrites run only after all source identifiers have a destination.
//! Keep unrelated text, code samples, GUIDs, and serialized metadata untouched.
use super::Report;
use crate::error::{Fault, Result};
use regex::Regex;
use rusqlite::Connection;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};
use url::Url;

static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?is)<pre\b[^>]*>.*?</pre\s*>|<code\b[^>]*>.*?</code\s*>|<!--\s*wp:(?:core/)?(embed|image|audio|video|playlist-track|social-link|media-text|cover|file|button|block|navigation-link|navigation-submenu|site-logo)\s*(.*?)-->|<!--.*?-->|(<(?:a|img|source|audio|video|track|figure)\b[^<>]*>|\[\[?(?:video|audio)\b[^\]\r\n]{0,4096}\]\]?)|<[a-z/][^<>]*>|\[\[?embed(?:\s+[^\]\r\n<>]{0,256})?\]\s*((?:https?://|/)[^\s\[\]<>]+)\s*\[/embed\]\]?"#
).unwrap()
});
// A core Embed block stores its URL in two places. Only change a plain
// wrapper directly after its marker and only when it echoes attrs.url.
// Do not replace captions, arbitrary prose or third-party HTML.
static EMBED_WRAPPER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?is)^\s*<figure\s+class=(?:"wp-block-embed(?:\s+[^"<>]*)?"|'wp-block-embed(?:\s+[^'<>]*)?')\s*>\s*<div\s+class=(?:"wp-block-embed__wrapper"|'wp-block-embed__wrapper')\s*>\s*([^\s<>]+)\s*</div\s*>"#
).unwrap()
});
static ATTRIBUTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\s([A-Za-z0-9:_-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
static SET_ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|,)\s*([^,\s]+)").unwrap());

#[derive(Clone, PartialEq)]
struct Target {
    linked: String,
    media: bool,
}
pub(super) struct Links {
    origin: String,
    map: HashMap<String, Option<Target>>,
}
fn absolute(raw: &str) -> Option<Url> {
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}
impl Links {
    pub(super) fn new(source: &str) -> Result<Self> {
        let origin = absolute(source)
            .ok_or_else(|| Fault::bad("Invalid WXR source URL."))?
            .origin()
            .ascii_serialization();
        Ok(Self {
            origin,
            map: HashMap::new(),
        })
    }
    fn register(&mut self, raw: &str, linked: String, media: bool) {
        let Some(source) = absolute(raw) else { return };
        if !media && source.origin().ascii_serialization() != self.origin {
            return;
        }
        let target = Target { linked, media };
        self.map
            .entry(source.to_string())
            .and_modify(|v| {
                if v.as_ref() != Some(&target) {
                    *v = None;
                }
            })
            .or_insert(Some(target));
    }

    pub(super) fn post(
        &mut self,
        source: &str,
        base: &str,
        link: &str,
        kind: &str,
        ids: (i64, i64),
    ) {
        let key = match kind {
            "page" => "page_id",
            "attachment" => "attachment_id",
            _ => "p",
        };
        let public = format!("{base}/?{key}={}", ids.1);
        self.register(&format!("{source}/?{key}={}", ids.0), public.clone(), false);
        // Do not map arbitrary site-wide paths or media URLs stored as an old GUID.
        if link
            .strip_prefix(source)
            .is_some_and(|v| v.starts_with('/') && v.len() > 1 && !v.starts_with("/wp-content/"))
        {
            self.register(link, public, false);
        }
    }

    pub(super) fn media(
        &mut self,
        db: &Connection,
        id: i64,
        base: &str,
        old: &str,
        filename: &str,
    ) -> Result<()> {
        self.register(old, format!("{base}/wp-content/uploads/{filename}"), true);
        // WordPress regenerates sizes by pixel dimensions. Only map a size
        // we have actually produced, never guess a look-alike local file.
        let Some(original) = absolute(old) else {
            return Ok(());
        };
        if original.query().is_some() {
            return Ok(());
        }
        let Some((stem, ext)) = original.as_str().rsplit_once('.') else {
            return Ok(());
        };
        if ext.contains('/') || ext.len() > 8 {
            return Ok(());
        }
        let mut q =
            db.prepare("SELECT filename,width,height FROM media_sizes WHERE attachment=?")?;
        let mut rows = q.query([id])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let w: i64 = row.get(1)?;
            let h: i64 = row.get(2)?;
            self.register(
                &format!("{stem}-{w}x{h}.{ext}"),
                format!("{base}/wp-content/uploads/{name}"),
                true,
            );
        }
        Ok(())
    }
    pub(super) fn rewrite(&self, raw: &str, report: &mut Report) -> Option<String> {
        if raw.is_empty() || raw.len() > 8192 || raw.contains(['\\', '\0', '\r', '\n']) {
            return None;
        }
        let absolute_path;
        let input = if raw.starts_with('/') && !raw.starts_with("//") {
            absolute_path = format!("{}{raw}", self.origin);
            &absolute_path
        } else {
            raw
        };
        let (value, fragment) = input
            .split_once('#')
            .map_or((input, ""), |(s, _)| (s, &input[s.len()..]));
        let mut url = absolute(&value.replace("&amp;", "&"))?;
        let direct = self.map.get(url.as_str());
        let mut suffix = "";
        let target = if let Some(found) = direct {
            found
        } else if let Some((_, query)) = value.split_once('?') {
            suffix = &value[value.len() - query.len() - 1..];
            url.set_query(None);
            if let Some(found) = self.map.get(url.as_str())
                && found.as_ref().is_some_and(|v| v.media)
            {
                found
            } else {
                self.review(&url, report);
                return None;
            }
        } else {
            self.review(&url, report);
            return None;
        };
        let Some(target) = target else {
            report.ambiguous_urls += 1;
            return None;
        };
        let new = format!("{}{suffix}{fragment}", target.linked);
        if new == raw {
            return None;
        }
        if target.media {
            report.media_urls_rewritten += 1;
        } else {
            report.content_urls_rewritten += 1;
        }
        Some(new)
    }
    fn review(&self, url: &Url, report: &mut Report) {
        if url.origin().ascii_serialization() == self.origin
            && url.path().contains("/wp-content/uploads/")
        {
            report.unresolved_media_urls += 1;
        }
    }
    fn srcset(&self, src: &str, report: &mut Report) -> String {
        if src.contains("data:") {
            return src.to_owned();
        }
        let mut result = String::new();
        let mut pos = 0;
        for cap in SET_ITEM.captures_iter(src) {
            let part = cap.get(1).unwrap();
            if let Some(link) = self.rewrite(part.as_str(), report) {
                result.push_str(&src[pos..part.start()]);
                result.push_str(&link);
                pos = part.end();
            }
        }
        result.push_str(&src[pos..]);
        result
    }
    pub(super) fn markup(&self, markup: &str, report: &mut Report) -> Result<String> {
        let mut out = String::new();
        let mut cursor = 0;
        for (count, entry) in ENTRY.captures_iter(markup).enumerate() {
            if count >= 65_536 {
                return Err(Fault::bad("Too many links to review in one field."));
            }
            let matched = entry.get(0).unwrap();
            if matched.start() < cursor {
                continue;
            }
            if let Some(token) = entry.get(4) {
                if !matched.as_str().starts_with("[[")
                    && let Some(new) = self.rewrite(token.as_str(), report)
                {
                    out.push_str(&markup[cursor..token.start()]);
                    out.push_str(&new);
                    cursor = token.end();
                }
            } else if let Some(token) = entry.get(3) {
                if token.as_str().starts_with("[[") {
                    continue;
                }
                for attr in ATTRIBUTE.captures_iter(token.as_str()) {
                    if !matches!(
                        attr[1].to_ascii_lowercase().as_str(),
                        "src"
                            | "href"
                            | "poster"
                            | "data-src"
                            | "srcset"
                            | "mp3"
                            | "mp4"
                            | "wav"
                            | "ogg"
                            | "webm"
                    ) {
                        continue;
                    }
                    let part = attr.get(2).or_else(|| attr.get(3)).unwrap();
                    let old = part.as_str();
                    let new = if attr[1].eq_ignore_ascii_case("srcset") {
                        self.srcset(old, report)
                    } else if let Some(new) = self.rewrite(old, report) {
                        new
                    } else {
                        continue;
                    };
                    if new == old {
                        continue;
                    }
                    out.push_str(&markup[cursor..token.start() + part.start()]);
                    out.push_str(&new);
                    cursor = token.start() + part.end();
                }
            } else if let Some(token) = entry.get(2) {
                let raw = token.as_str().trim().trim_end_matches('/').trim();
                let Ok(Value::Object(mut attrs)) = serde_json::from_str(raw) else {
                    continue;
                };
                let mut changed = false;
                let mut wrapper = None;
                if entry[1].eq_ignore_ascii_case("embed") {
                    if let Some(Value::String(value)) = attrs.get_mut("url")
                        && let Some(new) = self.rewrite(value, report)
                    {
                        if !token.as_str().trim_end().ends_with('/')
                            && let Some(body) = EMBED_WRAPPER
                                .captures(&markup[matched.end()..])
                                .and_then(|m| m.get(1))
                            && body.as_str().replace("&amp;", "&") == *value
                            && let Some(plain) = self.rewrite(body.as_str(), report)
                        {
                            wrapper = Some((
                                matched.end() + body.start(),
                                matched.end() + body.end(),
                                crate::data::esc(&plain),
                            ));
                        }
                        *value = new;
                        changed = true;
                    }
                } else if entry[1].eq_ignore_ascii_case("block") {
                    // Both current and historic synced-pattern instances
                    // can carry a saved image/button URL. Keep ID values
                    // source-relative for the image resolver; text, plugin
                    // objects and unrelated keys are not generic URL slots.
                    let modern = attrs.get("content").is_some_and(|v| !v.is_null());
                    let slot = if modern { "content" } else { "overrides" };
                    let Some(names) = attrs.get_mut(slot).and_then(Value::as_object_mut) else {
                        continue;
                    };
                    if names.len() > 128 {
                        continue;
                    }
                    for fields in names.values_mut() {
                        let values = if modern && fields["values"].is_object() {
                            &mut fields["values"]
                        } else {
                            fields
                        };
                        if let Some(Value::String(url)) = values.get_mut("url")
                            && let Some(new) = self.rewrite(url, report)
                        {
                            *url = new;
                            changed = true;
                        }
                    }
                } else {
                    for key in [
                        "url",
                        "href",
                        "src",
                        "poster",
                        "mediaUrl",
                        "link",
                        "downloadUrl",
                        "fileLink",
                        "image",
                    ] {
                        if key == "image" && !entry[1].eq_ignore_ascii_case("playlist-track") {
                            continue;
                        }
                        if let Some(Value::String(value)) = attrs.get_mut(key)
                            && let Some(new) = self.rewrite(value, report)
                        {
                            *value = new;
                            changed = true;
                        }
                    }
                }
                if !changed {
                    continue;
                }
                let offset =
                    token.start() + token.as_str().len() - token.as_str().trim_start().len();
                let encoded = serde_json::to_string(&attrs)
                    .map_err(Fault::internal)?
                    .replace("--", r"\u002d\u002d")
                    .replace('<', r"\u003c")
                    .replace('>', r"\u003e")
                    .replace('&', r"\u0026");
                out.push_str(&markup[cursor..offset]);
                out.push_str(&encoded);
                cursor = offset + raw.len();
                if let Some((start, end, value)) = wrapper {
                    out.push_str(&markup[cursor..start]);
                    out.push_str(&value);
                    cursor = end;
                }
            }
        }
        out.push_str(&markup[cursor..]);
        Ok(out)
    }
}
