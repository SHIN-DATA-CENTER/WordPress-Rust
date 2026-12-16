//! Gather visible text before counting words/characters. Decode entities
//! with the HTML tokenizer, not manual substitutions or byte slicing.
use crate::posts;
use html5ever::tokenizer::{BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer};
use std::cell::RefCell;

#[derive(Default)]
struct Text(RefCell<String>);

impl TokenSink for Text {
    type Handle = ();
    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut out = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(text) => out.push_str(&text),
            Token::TagToken(tag)
                if matches!(
                    tag.name.as_ref(),
                    "br" | "p"
                        | "li"
                        | "div"
                        | "section"
                        | "td"
                        | "tr"
                        | "blockquote"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                ) =>
            {
                out.push(' ')
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

pub(in crate::blocks) fn excerpt(source: &str, length: usize, ja: bool) -> (String, bool) {
    let html = posts::render(source);
    let input = BufferQueue::default();
    input.push_back(html.as_str().into());
    let reader = Tokenizer::new(Text::default(), Default::default());
    let _ = reader.feed(&input);
    reader.end();
    let plain = reader.sink.0.into_inner();
    if ja {
        let clean = plain.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut chars = clean.chars();
        let body = chars.by_ref().take(length).collect::<String>();
        (body, chars.next().is_some())
    } else {
        let mut words = plain.split_whitespace();
        let body = words.by_ref().take(length).collect::<Vec<_>>().join(" ");
        (body, words.next().is_some())
    }
}
