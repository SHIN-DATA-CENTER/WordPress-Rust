//! Optional local pattern registration. Accept only static copy: title,
//! known layout wrappers, literal translations and simple text blocks.
use super::{Analyzer, Block, PHP, header, image::Inventory, tree};
use crate::themes::starters::{Line, Starter, validate};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use std::cell::RefCell;

const UNSUPPORTED: &str = "unsupported HTML or block";
const LIMIT: &str = "pattern count or size limit";
const DYNAMIC: &str = "dynamic PHP or binding";
type Project<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
struct Text {
    value: String,
    outer: Option<String>,
    closed: bool,
    invalid: bool,
    wrappers: bool,
    rule: bool,
}
struct Sink(RefCell<Text>);
impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut text = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(chunk) => {
                if !text.wrappers
                    && !text.rule
                    && (text.closed || text.outer.is_none())
                    && !chunk.trim().is_empty()
                {
                    text.invalid = true;
                }
                text.value.push_str(&chunk);
            }
            Token::TagToken(tag) => {
                let open = tag.kind == StartTag;
                let name = tag.name.as_ref();
                if tag
                    .attrs
                    .iter()
                    .any(|a| a.name.local.starts_with("on") || a.name.local.starts_with("data-wp-"))
                {
                    text.invalid = true;
                }
                match name {
                    "div" | "section" | "article" if text.wrappers => {}
                    "hr" if text.rule => {}
                    "strong" | "em" | "i" | "b" | "span" | "mark" | "small"
                        if !text.wrappers && !text.rule => {}
                    "br" if !text.wrappers && !text.rule => text.value.push(' '),
                    "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                        if !text.wrappers && !text.rule =>
                    {
                        if open {
                            if text.outer.replace(name.to_owned()).is_some() {
                                text.invalid = true;
                            }
                        } else if text.outer.as_deref() != Some(name) || text.closed {
                            text.invalid = true;
                        } else {
                            text.closed = true;
                        }
                    }
                    _ => text.invalid = true,
                }
            }
            Token::EOFToken => {}
            _ => text.invalid = true,
        }
        TokenSinkResult::Continue
    }
}
fn read(raw: &str, wrappers: bool, rule: bool) -> Project<Text> {
    let input = BufferQueue::default();
    input.push_back(raw.into());
    let tokenizer = Tokenizer::new(
        Sink(RefCell::new(Text {
            wrappers,
            rule,
            ..Text::default()
        })),
        Default::default(),
    );
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let text = tokenizer.sink.0.into_inner();
    if text.invalid
        || (!wrappers && !rule && !text.closed)
        || ((wrappers || rule) && !text.value.trim().is_empty())
    {
        return Err(UNSUPPORTED);
    }
    Ok(text)
}
fn lines(
    nodes: &[Block],
    depth: usize,
    output: &mut Vec<Line>,
    images: &mut Option<Inventory<'_>>,
) -> Project<()> {
    if depth > 8 {
        return Err(LIMIT);
    }
    for node in nodes {
        match node {
            Block::Text(raw) => {
                read(raw, true, false)?;
            }
            Block::Part { kind, attrs, inner } => {
                if !attrs["metadata"]["bindings"].is_null() {
                    return Err(DYNAMIC);
                }
                match kind.as_str() {
                    "group" | "columns" | "column" | "row" | "stack" | "buttons" => {
                        lines(inner, depth + 1, output, images)?
                    }
                    "image" if images.is_some() => {
                        if !attrs["id"].is_null()
                            || !attrs["url"].is_null()
                            || attrs["linkDestination"]
                                .as_str()
                                .is_some_and(|v| v != "none")
                            || !attrs["href"].is_null()
                            || attrs["lightbox"]["enabled"] == true
                        {
                            return Err(UNSUPPORTED);
                        }
                        let [Block::Text(raw)] = inner.as_slice() else {
                            return Err(UNSUPPORTED);
                        };
                        output.push(images.as_mut().ok_or(UNSUPPORTED)?.extract(raw)?);
                    }
                    "search" if inner.is_empty() => {
                        // Literal translations in block comments were escaped as
                        // HTML by the approved helpers. Decode text once before
                        // serializing it to JSON; never turn it into markup.
                        let mut fields = attrs.clone();
                        let obj = fields.as_object_mut().ok_or(UNSUPPORTED)?;
                        for key in ["label", "buttonText", "placeholder", "ariaLabel"] {
                            if let Some(serde_json::Value::String(value)) = obj.get_mut(key) {
                                if value.contains(['<', '>']) {
                                    return Err(UNSUPPORTED);
                                }
                                if value.contains('&') {
                                    *value = read(&format!("<p>{value}</p>"), false, false)?.value;
                                }
                                if value.contains(super::image::MARKER.trim_end_matches('/')) {
                                    return Err(UNSUPPORTED);
                                }
                            }
                        }
                        let form = serde_json::from_value(fields)
                            .map_err(|_| "unsupported search fields")?;
                        output.push(Line::Search(form));
                    }
                    "accordion" => {
                        if attrs["autoclose"] == true {
                            return Err("exclusive accordion");
                        }
                        let entries = crate::blocks::accordion::items(inner).ok_or(UNSUPPORTED)?;
                        for item in entries {
                            let mut panel = vec![];
                            lines(item.panel, depth + 1, &mut panel, images)?;
                            let [Line::Paragraph { text }] = panel.as_slice() else {
                                return Err(UNSUPPORTED);
                            };
                            output.push(Line::Details {
                                summary: item.title,
                                text: text.clone(),
                                open: item.open,
                            });
                        }
                    }
                    "spacer" | "separator" => {
                        for child in inner {
                            let Block::Text(raw) = child else {
                                return Err(UNSUPPORTED);
                            };
                            read(raw, kind == "spacer", kind == "separator")?;
                        }
                        if kind == "separator" {
                            output.push(Line::Separator {});
                        }
                    }
                    "heading" | "paragraph" | "button" => {
                        let [Block::Text(raw)] = inner.as_slice() else {
                            return Err(UNSUPPORTED);
                        };
                        if kind == "button"
                            || kind == "paragraph" && raw.to_ascii_lowercase().contains("<a")
                        {
                            output.push(super::anchors::extract(raw, kind == "button")?);
                            if output.len() > 32 {
                                return Err(LIMIT);
                            }
                            continue;
                        }
                        let leaf = read(raw, false, false)?;
                        let text = leaf.value.split_whitespace().collect::<Vec<_>>().join(" ");
                        let outer = leaf.outer.ok_or(UNSUPPORTED)?;
                        if kind == "heading" {
                            let level = outer
                                .strip_prefix('h')
                                .and_then(|n| n.parse::<u8>().ok())
                                .ok_or(UNSUPPORTED)?;
                            output.push(Line::Heading { level, text });
                        } else if outer == "p" {
                            output.push(Line::Paragraph { text });
                        } else {
                            return Err(UNSUPPORTED);
                        }
                    }
                    _ => return Err(UNSUPPORTED),
                }
            }
        }
        if output.len() > 32 {
            return Err(LIMIT);
        }
    }
    Ok(())
}
fn project(raw: &str, images: &mut Option<Inventory<'_>>) -> Project<(String, Starter)> {
    let (preamble, body) = raw
        .trim_start_matches(['\u{feff}', ' ', '\r', '\n', '\t'])
        .strip_prefix("<?php")
        .and_then(|t| t.split_once("?>"))
        .ok_or(DYNAMIC)?;
    let metadata = preamble
        .trim()
        .strip_prefix("/**")
        .and_then(|s| s.strip_suffix("*/"))
        .filter(|s| !s.contains("*/"))
        .ok_or(DYNAMIC)?;
    for key in ["Block Types", "Post Types", "Template Types"] {
        if !header(metadata, key).is_empty() {
            return Err("restricted pattern");
        }
    }
    if !matches!(
        header(metadata, "Inserter").to_ascii_lowercase().as_str(),
        "" | "yes" | "true" | "1"
    ) {
        return Err("hidden pattern");
    }
    let title = header(metadata, "Title");
    let full = header(metadata, "Slug");
    let (prefix, name) = full.split_once('/').ok_or("invalid pattern name")?;
    if !crate::themes::valid_slug(prefix) || !crate::themes::valid_slug(name) {
        return Err("invalid pattern name");
    }
    if body.contains(super::image::MARKER) {
        return Err(UNSUPPORTED);
    }
    let mut dynamic = false;
    let literal = PHP.replace_all(body, |m: &regex::Captures| {
        if let Some(text) = super::literal::extract(&m[1]) {
            return text;
        }
        if let Some(text) = super::literal::attribute(&m[1], images.is_some()) {
            return text;
        }
        dynamic = true;
        String::new()
    });
    if dynamic || literal.contains("<?") || literal.contains("?>") {
        return Err(DYNAMIC);
    }
    let mut blocks = vec![];
    lines(
        &tree(&literal).map_err(|_| UNSUPPORTED)?,
        0,
        &mut blocks,
        images,
    )?;
    if blocks.iter().any(|line| match line {
        Line::Heading { text, .. }
        | Line::Paragraph { text }
        | Line::Link { text, .. }
        | Line::Button { text, .. } => text.contains(super::image::MARKER),
        Line::Details { summary, text, .. } => {
            summary.contains(super::image::MARKER) || text.contains(super::image::MARKER)
        }
        _ => false,
    }) {
        return Err(UNSUPPORTED);
    }
    let item = Starter {
        slug: name.to_owned(),
        title,
        blocks,
    };
    validate(std::slice::from_ref(&item)).map_err(|_| "invalid or empty starter text")?;
    Ok((full, item))
}
impl Analyzer {
    pub(super) fn starters(&mut self, images_enabled: bool) -> crate::error::Result<Vec<Starter>> {
        let mut images = images_enabled.then(|| Inventory::new(&self.src));
        let mut accepted = vec![];
        let mut examined = 0;
        let mut budget: usize = 2 * 1024 * 1024;
        let mut bytes = 0;
        for file in self.src.files.keys().filter(|key| {
            key.strip_prefix("patterns/")
                .is_some_and(|s| !s.contains('/') && s.ends_with(".php"))
        }) {
            examined += 1;
            if examined > 256 || accepted.len() >= 24 || budget == 0 {
                self.report
                    .excluded_starter_patterns
                    .insert(file.clone(), LIMIT.into());
                continue;
            }
            let source = self.src.read(file)?;
            if source.len() > budget || source.len() > 64 * 1024 {
                budget = budget.saturating_sub(source.len());
                self.report
                    .excluded_starter_patterns
                    .insert(file.clone(), LIMIT.into());
                continue;
            }
            budget -= source.len();
            let result = project(&source, &mut images);
            let reason = match result {
                Err(reason) => reason,
                Ok((name, entry)) => {
                    if accepted.iter().any(|p: &Starter| p.slug == entry.slug) {
                        "duplicate starter name"
                    } else if bytes + entry.body().len() > 96 * 1024 {
                        LIMIT
                    } else {
                        bytes += entry.body().len();
                        for (file, sha, _) in entry.images() {
                            self.report
                                .starter_images
                                .insert(file.to_owned(), sha.to_owned());
                        }
                        let placeholders = entry.placeholders();
                        if placeholders != 0 {
                            self.report
                                .starter_placeholders
                                .insert(name.clone(), placeholders);
                        }
                        self.report
                            .starter_patterns
                            .insert(name, format!("{}/{}", self.report.slug, entry.slug));
                        accepted.push(entry);
                        continue;
                    }
                }
            };
            self.report
                .excluded_starter_patterns
                .insert(file.clone(), reason.into());
        }
        if !self.report.starter_images.is_empty() {
            self.limit("Local starter images are references only. Review the files and their licenses, then run theme images on the installed package. Until approval the affected patterns are hidden.");
        }
        if !self.report.starter_placeholders.is_empty() {
            self.limit("Starter links with a missing or # destination remain placeholders. Review starter_placeholders and supply an intended destination before publishing.");
        }
        if !accepted.is_empty() {
            self.limit("Starter patterns keep headings, paragraphs, separators, single links, local buttons, local search controls and simple FAQ items as independent details. Layouts, formatting and spacing are not preserved. Review the new registered names before updating named references.");
        }
        Ok(accepted)
    }
}
