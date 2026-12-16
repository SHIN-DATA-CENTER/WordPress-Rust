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
    r#"(?is)<pre\b[^>]*>.*?</pre\s*>|<code\b[^>]*>.*?</code\s*>|<!--\s*wp:(?:core/)?(embed|image|audio|video|playlist-track|social-link|media-text|cover|file|button|block|navigation-link|navigation-submenu|site-logo)\s*(.*?)-->|<!--.*?-->|(<(?:a|img|source|audio|video|track|figure)\b[^<>]*>|\[\[?(?:video|audio)\b[^\]\r\n]{0,4096}\]\]?)|<[a-z/][^<>]*>|\[\[?embed(?:\s+[^\]\r\n<>]{0,256})?\]\s*((?:https?://|/)[^\s\[\]<>]+)\s*\[/embed\]\]?|(\[\[?(?:wp_caption|caption)\b[^\]\r\n]{0,4096}\]\]?)"#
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
// The classic editor uses [caption id="attachment_N" ...] around a
// single image, optionally linked. Only project the numeric suffix when
// all three independent references (shortcode, class, src) agree.
static CAPTION_BODY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?is)^\s*(<a\s+[^<>]*>\s*)?(<img\s+[^<>]*>)\s*(</a\s*>)?[^\[<>]*\[/(caption|wp_caption)\]"
).unwrap()
});
struct ImageClass<'a> {
    attr: regex::Match<'a>,
    start: usize,
    digits: &'a str,
    matched: Option<(i64, i64)>,
}

static SET_ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|,)\s*([^,\s]+)").unwrap());

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Post,
    File,
    Image(i64, i64),
}
#[derive(Clone, PartialEq)]
struct Target {
    linked: String,
    kind: Kind,
}
pub(crate) struct Links {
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
    fn register(&mut self, raw: &str, linked: String, kind: Kind) {
        let Some(source) = absolute(raw) else { return };
        if kind == Kind::Post && source.origin().ascii_serialization() != self.origin {
            return;
        }
        let target = Target { linked, kind };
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
        self.register(
            &format!("{source}/?{key}={}", ids.0),
            public.clone(),
            Kind::Post,
        );
        // Do not map arbitrary site-wide paths or media URLs stored as an old GUID.
        if link
            .strip_prefix(source)
            .is_some_and(|v| v.starts_with('/') && v.len() > 1 && !v.starts_with("/wp-content/"))
        {
            self.register(link, public, Kind::Post);
        }
    }

    pub(super) fn media(
        &mut self,
        db: &Connection,
        ids: (i64, i64),
        base: &str,
        old: &str,
        filename: &str,
    ) -> Result<()> {
        let (external, id) = ids;
        let kind = if crate::media::public_file(db, id)?.is_some() {
            Kind::Image(external, id)
        } else {
            Kind::File
        };
        self.register(old, format!("{base}/wp-content/uploads/{filename}"), kind);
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
                kind,
            );
        }
        Ok(())
    }
    fn lookup<'s>(
        &self,
        raw: &'s str,
        report: Option<&mut Report>,
    ) -> Option<(&Target, &'s str, &'s str)> {
        if raw.is_empty() || raw.len() > 8192 || raw.contains(['\\', '\0', '\r', '\n']) {
            return None;
        }
        let (value, fragment) = raw
            .split_once('#')
            .map_or((raw, ""), |(s, _)| (s, &raw[s.len()..]));
        let mut normalized = value.replace("&amp;", "&");
        if value.starts_with('/') && !value.starts_with("//") {
            normalized.insert_str(0, &self.origin);
        }
        let mut url = absolute(&normalized)?;
        let direct = self.map.get(url.as_str());
        let mut suffix = "";
        let target = if let Some(found) = direct {
            found
        } else if let Some((_, query)) = value.split_once('?') {
            suffix = &value[value.len() - query.len() - 1..];
            url.set_query(None);
            if let Some(found) = self.map.get(url.as_str())
                && found.as_ref().is_some_and(|v| v.kind != Kind::Post)
            {
                found
            } else {
                if let Some(report) = report {
                    self.review(&url, report);
                }
                return None;
            }
        } else {
            if let Some(report) = report {
                self.review(&url, report);
            }
            return None;
        };
        let Some(target) = target else {
            if let Some(report) = report {
                report.ambiguous_urls += 1;
            }
            return None;
        };
        Some((target, suffix, fragment))
    }
    /// Core stores the attachment ID in the saved <img> class in addition
    /// to any block attribute. Match it to an independently resolved public
    /// source, never to a bare number, a filename, srcset or data-* fallback.
    fn image_evidence<'a>(&self, tag: &'a str) -> Option<ImageClass<'a>> {
        if !tag.get(..4)?.eq_ignore_ascii_case("<img")
            || !tag.as_bytes().get(4)?.is_ascii_whitespace()
            || !tag.contains("wp-image-")
        {
            return None;
        }
        let mut src = None;
        let mut class = None;
        let mut valid = true;
        let mut end = 4;
        for cap in ATTRIBUTE.captures_iter(tag) {
            let span = cap.get(0)?;
            valid &= tag[end..span.start()].trim_ascii().is_empty();
            end = span.end();
            let value = cap.get(2).or_else(|| cap.get(3))?;
            if cap[1].eq_ignore_ascii_case("src") {
                valid &= src.replace(value.as_str()).is_none();
            } else if cap[1].eq_ignore_ascii_case("class") {
                valid &= class.replace(value).is_none();
            }
        }
        valid &= matches!(tag[end..].trim_ascii(), ">" | "/>");
        let class = class?;
        let raw = class.as_str();
        let mut offset = 0;
        let mut token = None;
        for part in raw.split_inclusive(|c: char| c.is_ascii_whitespace()) {
            let word = part.trim_ascii_end();
            if let Some(id) = word.strip_prefix("wp-image-")
                && !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_digit())
            {
                valid &= token.replace((offset + "wp-image-".len(), id)).is_none();
            }
            offset += part.len();
        }
        let (start, digits) = token?;
        let matched = src
            .filter(|_| valid)
            .and_then(|url| self.lookup(url, None))
            .and_then(|(target, _, _)| match target.kind {
                Kind::Image(source, local) if source.to_string() == digits => Some((source, local)),
                _ => None,
            });
        Some(ImageClass {
            attr: class,
            start,
            digits,
            matched,
        })
    }
    fn image_class(&self, tag: &str, report: &mut Report) -> Option<(usize, String)> {
        let proof = self.image_evidence(tag)?;
        let Some((source, local)) = proof.matched else {
            report.unmatched_image_classes += 1;
            return None;
        };
        if source == local {
            return None;
        }
        let mut next = proof.attr.as_str().to_owned();
        next.replace_range(
            proof.start..proof.start + proof.digits.len(),
            &local.to_string(),
        );
        report.remapped_image_classes += 1;
        Some((proof.attr.start(), next))
    }

    fn caption(&self, open: &str, tail: &str, report: &mut Report) -> Option<(usize, usize, i64)> {
        if open.starts_with("[[") || !open.contains("attachment_") {
            return None;
        }
        // ATTRIBUTE uses Unicode whitespace. Keep the same boundary for
        // nonbreaking spaces copied from rich text.
        let tag = open[1..].split_whitespace().next()?;
        let mut end = 1 + tag.len();
        let mut valid = true;
        let mut attr = None;
        let mut id_count = 0;
        for cap in ATTRIBUTE.captures_iter(open) {
            let span = cap.get(0)?;
            valid &= open.get(end..span.start())?.trim().is_empty();
            end = span.end();
            if cap[1].eq_ignore_ascii_case("id") {
                id_count += 1;
                let value = cap.get(2).or_else(|| cap.get(3))?;
                if let Some(digits) = value.as_str().strip_prefix("attachment_")
                    && !digits.is_empty()
                    && digits.bytes().all(|n| n.is_ascii_digit())
                {
                    attr = Some((value, digits));
                }
            }
        }
        // A duplicate custom ID must not hide the numeric marker from the audit.
        let (attr, digits) = attr?;
        valid &= id_count == 1;
        // Bound lookahead per marker, including on an unclosed caption.
        let body = &tail[..tail.floor_char_boundary(16 * 1024)];
        if valid
            && open[end..].trim() == "]"
            && let Some(cap) = CAPTION_BODY.captures(body)
            && tag.eq_ignore_ascii_case(&cap[4])
            && cap.get(1).is_some() == cap.get(3).is_some()
            && let Some(proof) = self.image_evidence(&cap[2])
            && proof.digits == digits
            && let Some((source, local)) = proof.matched
        {
            if source == local {
                return None;
            }
            report.remapped_caption_ids += 1;
            return Some((attr.start() + "attachment_".len(), attr.end(), local));
        }
        report.unmatched_caption_ids += 1;
        None
    }
    pub(super) fn rewrite(&self, raw: &str, report: &mut Report) -> Option<String> {
        let (target, suffix, fragment) = self.lookup(raw, Some(report))?;
        let new = format!("{}{suffix}{fragment}", target.linked);
        if new == raw {
            return None;
        }
        if target.kind != Kind::Post {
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
    pub(crate) fn markup(&self, markup: &str, report: &mut Report) -> Result<String> {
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
            if let Some(token) = entry.get(5) {
                if let Some((start, end, local)) =
                    self.caption(token.as_str(), &markup[token.end()..], report)
                {
                    out.push_str(&markup[cursor..token.start() + start]);
                    out.push_str(&local.to_string());
                    cursor = token.start() + end;
                }
            } else if let Some(token) = entry.get(4) {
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
                let mut image_class = self.image_class(token.as_str(), report);
                for attr in ATTRIBUTE.captures_iter(token.as_str()) {
                    if !matches!(
                        attr[1].to_ascii_lowercase().as_str(),
                        "src"
                            | "class"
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
                    let new = if attr[1].eq_ignore_ascii_case("class") {
                        let Some((_, next)) = image_class.take_if(|(pos, _)| *pos == part.start())
                        else {
                            continue;
                        };
                        next
                    } else if attr[1].eq_ignore_ascii_case("srcset") {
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
