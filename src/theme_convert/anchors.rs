//! A single link may occupy a paragraph or the label of a WordPress
//! button. Never flatten a sentence around a link or infer a destination.
use crate::themes::starters::{Line, destination};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use std::cell::RefCell;

#[derive(Default)]
struct Anchor {
    button: bool,
    phase: u8,
    bad: bool,
    value: String,
    href: Option<String>,
}
struct Reader(RefCell<Anchor>);
impl TokenSink for Reader {
    type Handle = ();
    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut anchor = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(t) if anchor.phase == 2 => anchor.value.push_str(&t),
            Token::CharacterTokens(t) if t.trim().is_empty() => {}
            Token::TagToken(tag) => {
                let name: &str = tag.name.as_ref();
                let wrap = if anchor.button { "div" } else { "p" };
                if tag.self_closing
                    || tag.attrs.iter().any(|a| {
                        let key: &str = a.name.local.as_ref();
                        !matches!(key, "class" | "style") && !(key == "href" && name == "a")
                    })
                {
                    anchor.bad = true;
                }
                match (anchor.phase, tag.kind == StartTag, name) {
                    (0, true, key) if key == wrap => anchor.phase = 1,
                    (1, true, "a") => {
                        anchor.phase = 2;
                        anchor.href = tag
                            .attrs
                            .iter()
                            .find(|a| &*a.name.local == "href")
                            .map(|a| a.value.to_string());
                    }
                    (2, false, "a") => anchor.phase = 3,
                    (3, false, key) if key == wrap => anchor.phase = 4,
                    _ => anchor.bad = true,
                }
            }
            Token::EOFToken => {}
            _ => anchor.bad = true,
        }
        TokenSinkResult::Continue
    }
}
pub(super) fn extract(raw: &str, button: bool) -> std::result::Result<Line, &'static str> {
    let q = BufferQueue::default();
    q.push_back(raw.into());
    let lexer = Tokenizer::new(
        Reader(RefCell::new(Anchor {
            button,
            ..Default::default()
        })),
        Default::default(),
    );
    let _ = lexer.feed(&q);
    lexer.end();
    let item = lexer.sink.0.into_inner();
    if item.bad || item.phase != 4 {
        return Err("unsupported link layout");
    }
    let href = item.href.unwrap_or_default();
    if !(button && href.is_empty()) && !destination(&href) {
        return Err("unsupported or external destination");
    }
    let text = item.value.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(if button {
        Line::Button { text, href }
    } else {
        Line::Link { text, href }
    })
}
