//! Project only the first saved <a> and <img> and text children from
//! already-sanitized, bounded HTML. The tokenizer decodes entities; the
//! renderer escapes each value again in its actual output context.
use super::Block;
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct Saved {
    pub href: Option<String>,
    pub target: Option<String>,
    pub text: String,
    pub src: Option<String>,
    pub alt: Option<String>,
    pub title: Option<String>,
    pub caption: String,
    in_a: bool,
    in_caption: bool,
    anchors: usize,
    images: usize,
}
#[derive(Default)]
struct Sink(RefCell<Saved>);

impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
        let mut s = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => {
                let open = tag.kind == StartTag;
                let attr = |key: &str| {
                    tag.attrs
                        .iter()
                        .find(|a| &*a.name.local == key)
                        .map(|v| v.value.to_string())
                };
                match tag.name.as_ref() {
                    "a" => {
                        s.in_a = open;
                        if open {
                            s.anchors += 1;
                            s.href = attr("href");
                            s.target = attr("target");
                        }
                    }
                    "img" if open => {
                        s.images += 1;
                        s.src = attr("src");
                        s.alt = attr("alt");
                        s.title = attr("title");
                    }
                    "figcaption" => s.in_caption = open,
                    _ => {}
                }
            }
            Token::CharacterTokens(text) => {
                if s.in_a {
                    s.text.push_str(&text);
                }
                if s.in_caption {
                    s.caption.push_str(&text);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

pub(super) fn read(inner: &[Block]) -> Option<Saved> {
    let raw = match inner {
        [] => return Some(Saved::default()),
        [Block::Text(value)] if value.len() <= 65536 => value,
        _ => return None,
    };
    let safe = crate::posts::render(raw);
    let input = BufferQueue::default();
    input.push_back(safe.as_str().into());
    let tokenizer = Tokenizer::new(Sink::default(), Default::default());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let saved = tokenizer.sink.0.into_inner();
    (saved.anchors <= 1 && saved.images <= 1).then_some(saved)
}
