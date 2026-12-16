//! Site-local, text-only replacements for explicitly registered standalone
//! WordPress shortcode tags. No callbacks, expression language or dynamic keys.
use super::{Manifest, Map, Set, id_ok};
use crate::{
    data::esc,
    error::{Fault, Result},
    posts::Post,
    web::Ctx,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, sync::LazyLock};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Definition {
    pub post_type: String,
    pub template: String,
    #[serde(default)]
    pub attributes: Map<String, String>,
}
#[derive(Clone)]
pub(super) struct Compiled {
    kind: String,
    defaults: Map<String, String>,
    parts: Vec<Part>,
}
#[derive(Clone)]
enum Part {
    Text(String),
    Title,
    Field(String),
    Attribute(String),
}

fn identifier(name: &str) -> bool {
    id_ok(name, 40) && !name.contains('-')
}
fn text(value: &str, max: usize) -> bool {
    value.len() <= max
        && !value.chars().any(char::is_control)
        && !value.contains(['<', '>', '[', ']'])
}
fn malformed() -> Fault {
    Fault::bad("Use a bounded text shortcode with explicit local attributes and public fields.")
}
impl Definition {
    pub(super) fn compile(&self, manifest: &Manifest, name: &str) -> Result<Compiled> {
        if !identifier(name)
            || matches!(
                name,
                "gallery" | "audio" | "video" | "playlist" | "caption" | "embed" | "shortcode"
            )
        {
            return Err(malformed());
        }
        self.compile_text(manifest)
    }

    pub(super) fn compile_text(&self, manifest: &Manifest) -> Result<Compiled> {
        if !matches!(self.post_type.as_str(), "post" | "page")
            && !manifest.post_types.contains_key(&self.post_type)
            || self.template.trim().is_empty()
            || !text(&self.template, 1024)
            || self.attributes.len() > 12
            || self
                .attributes
                .iter()
                .any(|(k, v)| !identifier(k) || !text(v, 256))
        {
            return Err(malformed());
        }
        let mut parts = Vec::new();
        let mut rest = self.template.as_str();
        while let Some((prefix, slot)) = rest.split_once("{{") {
            let (name, tail) = slot.split_once("}}").ok_or_else(malformed)?;
            if prefix.contains("}}") || parts.len() >= 24 {
                return Err(malformed());
            }
            parts.push(Part::Text(prefix.to_owned()));
            parts.push(if name == "title" {
                Part::Title
            } else if let Some(key) = name.strip_prefix("attr:")
                && self.attributes.contains_key(key)
            {
                Part::Attribute(key.into())
            } else if let Some(key) = name.strip_prefix("meta:")
                && manifest
                    .fields
                    .get(&self.post_type)
                    .and_then(|map| map.get(key))
                    .is_some_and(|f| f.public)
            {
                Part::Field(key.into())
            } else {
                return Err(malformed());
            });
            rest = tail;
        }
        if rest.contains("}}") {
            return Err(malformed());
        }
        parts.push(Part::Text(rest.to_owned()));
        Ok(Compiled {
            kind: self.post_type.clone(),
            defaults: self.attributes.clone(),
            parts,
        })
    }
}

// Parse only text nodes. Keep examples, comments and HTML attributes intact.
// The core media handler runs later, so never emit literal bracket delimiters
// from dynamic values or inspect the replacement a second time.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?is)<pre\b[^>]*>.*?</pre\s*>|<code\b[^>]*>.*?</code\s*>|<!--.*?-->|<(?:"[^"]*"|'[^']*'|[^'">])*>|\[\[?([a-z][a-z0-9_]{0,39})((?:[ \t/][^\[\]<>\r\n]{0,1024})?)\]\]?"#
).unwrap()
});
static END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[/([a-z][a-z0-9_]{0,39})\]").unwrap());
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^([a-zA-Z][a-zA-Z0-9_]{0,39})[ \t]*=[ \t]*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>]+))"#)
        .unwrap()
});

impl Compiled {
    fn attributes(&self, source: &str) -> Option<Map<String, String>> {
        let mut input = source.trim();
        if let Some(trimmed) = input.strip_suffix('/') {
            input = trimmed.trim_end();
        }
        let mut values = Map::new();
        while !input.is_empty() {
            let cap = ATTRIBUTE.captures(input)?;
            let key = cap[1].to_ascii_lowercase();
            let value = (2..=4).find_map(|i| cap.get(i))?.as_str();
            if !self.defaults.contains_key(&key)
                || !text(value, 256)
                || values.insert(key, value.into()).is_some()
            {
                return None;
            }
            input = &input[cap[0].len()..];
            if !input.is_empty() && !input.starts_with([' ', '\t']) {
                return None;
            }
            input = input.trim_start();
        }
        Some(values)
    }
    fn render(&self, c: &Ctx, p: &Post, name: &str, params: &str) -> Result<Option<String>> {
        let Some(attributes) = self.attributes(params) else {
            return Ok(None);
        };
        let Some(body) = self.render_text(c, p, &attributes)? else {
            return Ok(None);
        };
        Ok(Some(format!(
            r#"<span class="wpr-shortcode wpr-shortcode-{name}">{body}</span>"#
        )))
    }

    pub(super) fn block_text(
        &self,
        c: &Ctx,
        p: &Post,
        input: &serde_json::Value,
    ) -> Result<Option<String>> {
        let Some(attributes) = self.block_attributes(input) else {
            return Ok(None);
        };
        self.render_text(c, p, &attributes)
    }
    pub(super) fn block_attributes(
        &self,
        input: &serde_json::Value,
    ) -> Option<Map<String, String>> {
        let params = input.as_object()?;
        if params.len() > self.defaults.len() {
            return None;
        }
        params
            .iter()
            .map(|(key, v)| {
                let value = v
                    .as_str()
                    .filter(|s| text(s, 256) && self.defaults.contains_key(key))?;
                Some((key.clone(), value.to_owned()))
            })
            .collect()
    }

    fn render_text(
        &self,
        c: &Ctx,
        p: &Post,
        attributes: &Map<String, String>,
    ) -> Result<Option<String>> {
        let mut body = String::new();
        for part in &self.parts {
            let field;
            let value = match part {
                Part::Text(text) => text.as_str(),
                Part::Title => p.title.as_str(),
                Part::Attribute(key) => attributes.get(key).unwrap_or(&self.defaults[key]),
                Part::Field(key) => {
                    let Some(v) = c.registry.bind(c, p, key)? else {
                        return Ok(None);
                    };
                    field = v;
                    field.as_str()
                }
            };
            if value.len() > 8192 {
                return Ok(None);
            }
            body.push_str(&esc(value).replace('[', "&#91;").replace(']', "&#93;"));
            if body.len() > 16384 {
                return Ok(None);
            }
        }
        Ok(Some(body))
    }
}

pub(crate) const LIMIT: usize = 64;
pub(crate) fn expand<'a>(
    c: &Ctx,
    p: &Post,
    source: &'a str,
    remaining: &mut usize,
) -> Result<Cow<'a, str>> {
    if c.registry.shortcodes.is_empty()
        || !source.contains('[')
        || *remaining == 0
        || !p.visible(c)
        || !p.unlocked(c)
    {
        return Ok(Cow::Borrowed(source));
    }
    let mut paired = Set::new();
    if source.contains("[/") {
        for item in END.captures_iter(source) {
            let name = item.get(1).unwrap().as_str();
            if c.registry.shortcodes.contains_key(name) {
                paired.insert(name);
            }
        }
    }
    let mut output = String::new();
    let mut position = 0;
    for token in TAG.captures_iter(source) {
        let Some(name) = token.get(1).map(|m| m.as_str()) else {
            continue;
        };
        let Some(shortcode) = c.registry.shortcodes.get(name) else {
            continue;
        };
        if shortcode.kind != p.kind || paired.contains(name) {
            continue;
        }
        let m = token.get(0).unwrap();
        let raw = m.as_str();
        let escaped = raw.starts_with("[[");
        if escaped != raw.ends_with("]]") {
            continue;
        }
        if *remaining == 0 {
            break;
        }
        *remaining -= 1;
        let replacement;
        let value = if escaped {
            &raw[1..raw.len() - 1]
        } else {
            let Some(html) = shortcode.render(c, p, name, &token[2])? else {
                continue;
            };
            replacement = html;
            &replacement
        };
        output.push_str(&source[position..m.start()]);
        output.push_str(value);
        position = m.end();
    }
    if position == 0 {
        return Ok(Cow::Borrowed(source));
    }
    output.push_str(&source[position..]);
    Ok(Cow::Owned(output))
}
