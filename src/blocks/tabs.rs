//! Normalize saved core/tabs into readable native disclosures. A local,
//! optional module promotes these to a keyboard-operable tab interface.
use super::{Block, Post, Renderer, Result, accordion, esc, query_loop};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use serde_json::Value;
use std::cell::RefCell;

#[derive(Default)]
struct Buttons {
    labels: Vec<String>,
    current: Option<String>,
    invalid: bool,
}
struct Reader(RefCell<Buttons>);
impl TokenSink for Reader {
    type Handle = ();
    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut capture = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(value) => {
                if let Some(label) = &mut capture.current {
                    label.push_str(&value)
                } else if !value.trim().is_empty() {
                    capture.invalid = true;
                }
            }
            Token::TagToken(tag) => {
                let open = tag.kind == StartTag;
                match tag.name.as_ref() {
                    "div" if capture.current.is_none() => {}
                    "button" if open && capture.current.is_none() && capture.labels.len() < 32 => {
                        capture.current = Some(String::new());
                    }
                    "button" if !open && capture.current.is_some() => {
                        let label = capture.current.take().unwrap_or_default();
                        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
                        if label.is_empty() || label.len() > 512 {
                            capture.invalid = true;
                        }
                        capture.labels.push(label);
                    }
                    "br" if capture.current.is_some() => {
                        if let Some(label) = &mut capture.current {
                            label.push(' ')
                        }
                    }
                    "em" | "strong" | "span" | "u" | "i" | "s" | "b" | "sub" | "sup" | "small"
                    | "mark"
                        if capture.current.is_some() => {}
                    _ => capture.invalid = true,
                }
            }
            Token::EOFToken => {}
            _ => capture.invalid = true,
        }
        TokenSinkResult::Continue
    }
}
fn labels(list: &[Block]) -> Option<Vec<String>> {
    let raw = match list {
        [] => return Some(vec![]),
        [Block::Text(raw)] if raw.len() <= 32768 => raw,
        _ => return None,
    };
    let queue = BufferQueue::default();
    queue.push_back(raw.as_str().into());
    let parser = Tokenizer::new(Reader(RefCell::new(Buttons::default())), Default::default());
    let _ = parser.feed(&queue);
    parser.end();
    let data = parser.sink.0.into_inner();
    (!data.invalid && data.current.is_none()).then_some(data.labels)
}
struct Group<'a> {
    aria: Option<&'a str>,
    panels: Vec<(String, &'a [Block])>,
}
fn group(inner: &[Block]) -> Option<Group<'_>> {
    let mut list = None;
    let mut tabs = None;
    let mut aria = None;
    for child in inner {
        match child {
            Block::Text(text) if accordion::wrapper(text) => {}
            Block::Part { kind, inner, attrs }
                if kind == "tab-list"
                    && list.is_none()
                    && attrs["metadata"]["bindings"].is_null() =>
            {
                list = Some(labels(inner)?);
                aria = attrs["ariaLabel"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 256);
            }
            Block::Part { kind, inner, attrs }
                if kind == "tab-panels"
                    && tabs.is_none()
                    && attrs["metadata"]["bindings"].is_null() =>
            {
                tabs = Some(inner)
            }
            _ => return None,
        }
    }
    let labels = list?;
    let mut panels = Vec::new();
    for item in tabs? {
        match item {
            Block::Text(text) if accordion::wrapper(text) => {}
            Block::Part { kind, inner, attrs }
                if kind == "tab-panel"
                    && panels.len() < 32
                    && attrs["metadata"]["bindings"].is_null() =>
            {
                let label = if labels.is_empty() {
                    attrs["label"].as_str()?.trim()
                } else {
                    labels.get(panels.len())?
                };
                if label.is_empty() || label.len() > 512 {
                    return None;
                }
                panels.push((label.to_owned(), inner.as_slice()));
            }
            _ => return None,
        }
    }
    if panels.is_empty() || !labels.is_empty() && panels.len() != labels.len() {
        return None;
    }
    Some(Group { aria, panels })
}

fn plain(s: &str) -> String {
    esc(s).replace('[', "&#91;").replace(']', "&#93;")
}
impl Renderer<'_, '_> {
    pub(super) fn tabs(
        &mut self,
        attrs: &Value,
        inner: &[Block],
        post: &Post,
        rows: Option<&query_loop::Loop>,
        depth: usize,
    ) -> Result<()> {
        let Some(group) = group(inner) else {
            return self.render(inner, post, rows, depth);
        };
        let active = attrs["activeTabIndex"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n < group.panels.len())
            .unwrap_or(0);
        let fallback = if self.c.opt("WPLANG", "en_US")? == "ja" {
            "タブ付きコンテンツ"
        } else {
            "Tabbed content"
        };
        let label = plain(group.aria.unwrap_or(fallback));
        self.add(&format!(r#"<div class="wp-block-tabs wpr-tabs"><span class="wpr-screen-reader wpr-tab-label">{label}</span>"#))?;
        for (i, (label, children)) in group.panels.into_iter().enumerate() {
            let open = if i == active { " open" } else { "" };
            self.add(&format!(r#"<details class="wp-block-tab-panel wpr-tab-panel"{open}><summary>{}</summary><div class="wpr-tab-body">"#,plain(&label)))?;
            self.render(children, post, rows, depth)?;
            self.add("</div></details>")?;
        }
        self.add("</div>")
    }
}
