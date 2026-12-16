//! Native HTML disclosures preserve the panel content and keyboard controls
//! without requiring the upstream Interactivity API or a client-side script.
use super::{Block, Post, Renderer, Result, esc, query_loop, yes};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use serde_json::Value;
use std::cell::RefCell;

pub(crate) struct Item<'a> {
    pub(crate) title: String,
    pub(crate) panel: &'a [Block],
    pub(crate) open: bool,
    level: Option<u64>,
}

#[derive(Default)]
struct Heading {
    wrappers: bool,
    title: String,
    icon: bool,
    seen: bool,
    active: bool,
    invalid: bool,
}
struct Reader(RefCell<Heading>);
impl TokenSink for Reader {
    type Handle = ();
    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut state = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(t) => {
                if state.active {
                    state.title.push_str(&t);
                } else if !state.icon && !t.trim().is_empty() {
                    state.invalid = true;
                }
            }
            Token::TagToken(tag) => {
                let name = tag.name.as_ref();
                let open = tag.kind == StartTag;
                if tag
                    .attrs
                    .iter()
                    .any(|a| a.name.local.starts_with("on") || a.name.local.starts_with("data-wp-"))
                {
                    state.invalid = true;
                }
                if state.wrappers {
                    if !matches!(name, "div" | "section" | "article") {
                        state.invalid = true;
                    }
                } else {
                    match name {
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "button"
                            if !state.active && !state.icon => {}
                        "em" | "strong" | "i" | "b" | "small" | "mark" if state.active => {}
                        "br" if state.active => state.title.push(' '),
                        "span" if open && !state.active && !state.icon => {
                            let class = tag
                                .attrs
                                .iter()
                                .find(|a| &*a.name.local == "class")
                                .map(|a| a.value.as_ref())
                                .unwrap_or("");
                            let has =
                                |target| class.split_ascii_whitespace().any(|word| word == target);
                            if has("wp-block-accordion-heading__toggle-title") && !state.seen {
                                state.active = true;
                                state.seen = true;
                            } else if has("wp-block-accordion-heading__toggle-icon") {
                                state.icon = true;
                            } else {
                                state.invalid = true;
                            }
                        }
                        "span" if !open && (state.active || state.icon) => {
                            state.active = false;
                            state.icon = false;
                        }
                        _ => state.invalid = true,
                    }
                }
            }
            Token::EOFToken => {}
            _ => state.invalid = true,
        }
        TokenSinkResult::Continue
    }
}
fn scan(raw: &str, wrappers: bool) -> Option<String> {
    if raw.len() > 16384 {
        return None;
    }
    if wrappers && raw.trim().is_empty() {
        return Some(String::new());
    }
    let queue = BufferQueue::default();
    queue.push_back(raw.into());
    let parser = Tokenizer::new(
        Reader(RefCell::new(Heading {
            wrappers,
            ..Default::default()
        })),
        Default::default(),
    );
    let _ = parser.feed(&queue);
    parser.end();
    let data = parser.sink.0.into_inner();
    if data.invalid || data.active || data.icon || (!wrappers && !data.seen) {
        return None;
    }
    Some(data.title.split_whitespace().collect::<Vec<_>>().join(" "))
}
pub(super) fn wrapper(raw: &str) -> bool {
    scan(raw, true).is_some()
}
fn title(raw: &[Block], attrs: &Value) -> Option<String> {
    let value = match raw {
        [Block::Text(html)] => scan(html, false)?,
        [] => attrs["title"].as_str()?.trim().to_owned(),
        _ => return None,
    };
    (!value.is_empty() && value.len() <= 1024).then_some(value)
}
/// A malformed group falls back to its normal sanitized saved body. Do
/// not discard unexpected blocks, bindings or non-wrapper text.
pub(crate) fn items(nodes: &[Block]) -> Option<Vec<Item<'_>>> {
    let mut entries = vec![];
    for node in nodes {
        let (attrs, children) = match node {
            Block::Text(t) => {
                scan(t, true)?;
                continue;
            }
            Block::Part { kind, attrs, inner }
                if kind == "accordion-item" && attrs["metadata"]["bindings"].is_null() =>
            {
                (attrs, inner)
            }
            _ => return None,
        };
        if entries.len() >= 32 {
            return None;
        }
        let mut heading = None;
        let mut level = None;
        let mut panel = None;
        for child in children {
            match child {
                Block::Text(t) => {
                    scan(t, true)?;
                }
                Block::Part { attrs, .. } if !attrs["metadata"]["bindings"].is_null() => {
                    return None;
                }
                Block::Part { kind, attrs, inner }
                    if kind == "accordion-heading" && heading.is_none() && panel.is_none() =>
                {
                    heading = Some(title(inner, attrs)?);
                    level = attrs["level"].as_u64();
                }
                Block::Part { kind, inner, .. }
                    if kind == "accordion-panel" && heading.is_some() && panel.is_none() =>
                {
                    panel = Some(inner.as_slice());
                }
                _ => return None,
            }
        }
        entries.push(Item {
            title: heading?,
            panel: panel?,
            open: yes(&attrs["openByDefault"]),
            level,
        });
    }
    (!entries.is_empty()).then_some(entries)
}

impl Renderer<'_, '_> {
    pub(super) fn accordion(
        &mut self,
        a: &Value,
        inner: &[Block],
        post: &Post,
        rows: Option<&query_loop::Loop>,
        depth: usize,
    ) -> Result<()> {
        let Some(items) = items(inner) else {
            return self.render(inner, post, rows, depth);
        };
        let grouped = yes(&a["autoclose"]);
        let name = if grouped {
            format!(r#" name="wpr-accordion-{}-{}""#, post.id, self.operations)
        } else {
            String::new()
        };
        let mut opened = false;
        self.add(r#"<div class="wp-block-accordion">"#)?;
        for item in items {
            let open = if item.open && (!opened || !grouped) {
                opened = true;
                " open"
            } else {
                ""
            };
            let level = item
                .level
                .or_else(|| a["headingLevel"].as_u64())
                .filter(|n| (1..=6).contains(n))
                .unwrap_or(3);
            let title = esc(&item.title).replace('[', "&#91;");
            self.add(&format!(r#"<details class="wp-block-accordion-item"{name}{open}><summary><h{level} class="wp-block-accordion-heading">{title}</h{level}></summary>"#))?;
            self.render(item.panel, post, rows, depth)?;
            self.add("</details>")?;
        }
        self.add("</div>")
    }
}
