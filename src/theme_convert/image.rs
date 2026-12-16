//! Project only a plain, unlinked figure. HTML is never copied into a
//! package. The local file must also exist in the prevalidated inventory.
use super::Source;
use crate::{
    media,
    themes::{images, starters::Line},
};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::BTreeMap};

const UNSUPPORTED: &str = "unsupported image markup";
const UNAVAILABLE: &str = "invalid or missing local image";
pub(super) const MARKER: &str = "wpr-theme-local:/";
#[derive(Default)]
struct Figure {
    state: u8,
    src: Option<String>,
    alt: Option<String>,
    invalid: bool,
}
struct Sink(RefCell<Figure>);
impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut f = self.0.borrow_mut();
        match token {
            Token::EOFToken => {}
            Token::CharacterTokens(s) if s.trim().is_empty() => {}
            Token::TagToken(tag) => {
                match (f.state, tag.kind == StartTag, tag.name.as_ref()) {
                    (0, true, "figure") if !tag.self_closing => f.state = 1,
                    (1, true, "img") => f.state = 2,
                    (2, false, "figure") => f.state = 3,
                    _ => f.invalid = true,
                }
                for attr in tag.attrs {
                    match attr.name.local.as_ref() {
                        "class" | "style" => {}
                        "width" | "height" | "loading" | "decoding" if f.state == 2 => {}
                        "src" if f.state == 2 && f.src.is_none() => {
                            f.src = Some(attr.value.to_string())
                        }
                        "alt" if f.state == 2 && f.alt.is_none() => {
                            f.alt = Some(attr.value.to_string())
                        }
                        _ => f.invalid = true,
                    }
                }
            }
            _ => f.invalid = true,
        }
        TokenSinkResult::Continue
    }
}

pub(super) struct Inventory<'a> {
    source: &'a Source,
    hashes: BTreeMap<String, String>,
    bytes: usize,
}
impl<'a> Inventory<'a> {
    pub(super) fn new(source: &'a Source) -> Self {
        Self {
            source,
            hashes: BTreeMap::new(),
            bytes: 0,
        }
    }
    pub(super) fn extract(&mut self, raw: &str) -> Result<Line, &'static str> {
        let input = BufferQueue::default();
        input.push_back(raw.into());
        let parser = Tokenizer::new(Sink(RefCell::new(Figure::default())), Default::default());
        let _ = parser.feed(&input);
        parser.end();
        let f = parser.sink.0.into_inner();
        if f.invalid || f.state != 3 {
            return Err(UNSUPPORTED);
        }
        if f.src.is_none() {
            return Err("empty source image slot");
        }
        let file = f
            .src
            .as_deref()
            .and_then(|s| s.strip_prefix(MARKER))
            .ok_or(UNAVAILABLE)?;
        let mime = images::mime(file).ok_or(UNAVAILABLE)?;
        let alt = f.alt.ok_or(UNSUPPORTED)?;
        if !self.hashes.contains_key(file) {
            if self.hashes.len() >= images::COUNT {
                return Err("source image limit");
            }
            let bytes = self
                .source
                .bytes(file, images::LIMIT.min(images::BUDGET - self.bytes))
                .map_err(|_| UNAVAILABLE)?;
            if media::supported(&bytes) != Some(mime) {
                return Err("image content and extension differ");
            }
            self.bytes += bytes.len();
            self.hashes
                .insert(file.to_owned(), hex::encode(Sha256::digest(&bytes)));
        }
        Ok(Line::Image {
            file: file.to_owned(),
            sha256: self.hashes[file].clone(),
            alt,
        })
    }
}
