//! Text-only equivalent of the core 7.2 smilies_init/convert_smilies filter.
//! Input has already passed through the normal HTML renderer. A linear scan
//! preserves tag bytes, whitespace, attribute quoting and code examples.
use crate::{data::esc, error::Result, web::Ctx};

fn emoji(token: &str) -> Option<&'static str> {
    Some(match token {
        ":neutral:" | ":-|" | ":|" => "😐",
        ":twisted:" => "😈",
        ":arrow:" => "➡",
        ":shock:" | "8-O" | "8O" => "😯",
        ":smile:" | ":-)" | ":)" => "🙂",
        ":???:" | ":-?" | ":?" => "😕",
        ":cool:" | "8-)" => "😎",
        ":evil:" => "👿",
        ":grin:" | ":-D" | ":D" => "😀",
        ":idea:" => "💡",
        ":oops:" => "😳",
        ":razz:" | ":-P" | ":P" => "😛",
        ":roll:" => "🙄",
        ":wink:" | ";-)" | ";)" => "😉",
        ":cry:" => "😥",
        ":eek:" | ":-o" | ":o" => "😮",
        ":lol:" => "😆",
        ":mad:" | ":-x" | ":x" => "😡",
        ":sad:" | ":-(" | ":(" => "🙁",
        ":!:" => "❗",
        ":?:" => "❓",
        _ => return None,
    })
}

fn segment(out: &mut String, text: &str, green: &str, left: &mut usize) {
    let mut start = 0;
    let mut cursor = 0;
    let bytes = text.as_bytes();
    while cursor < bytes.len() {
        let width = match bytes[cursor] {
            b'\r' | b'\n' | b'\t' | b' ' => 1,
            0xc2 if bytes.get(cursor + 1) == Some(&0xa0) => 2,
            b'&' if bytes[cursor..].starts_with(b"&nbsp;") => 6,
            _ => {
                cursor += 1;
                continue;
            }
        };
        if cursor > start {
            replace(out, &text[start..cursor], green, left)
        }
        out.push_str(&text[cursor..cursor + width]);
        cursor += width;
        start = cursor;
    }
    if start < text.len() {
        replace(out, &text[start..], green, left)
    }
}
fn replace(out: &mut String, word: &str, green: &str, left: &mut usize) {
    if word == ":mrgreen:" && *left > 0 {
        *left -= 1;
        out.push_str(green)
    } else {
        out.push_str(emoji(word).unwrap_or(word))
    }
}

fn convert(base: &str, html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let green = format!(
        r#"<img src="{}/wp-includes/images/smilies/mrgreen.png" alt=":mrgreen:" class="wp-smiley">"#,
        esc(base)
    );
    let mut left = 4096;
    let mut ignored = 0usize;
    let mut rest = html;
    loop {
        let next = rest.find('<').unwrap_or(rest.len());
        let (text, tag) = rest.split_at(next);
        if ignored == 0 {
            segment(&mut out, text, &green, &mut left)
        } else {
            out.push_str(text)
        }
        if tag.is_empty() {
            break;
        }
        if tag.starts_with("<!--") {
            let end = tag.find("-->").map_or(tag.len(), |n| n + 3);
            out.push_str(&tag[..end]);
            rest = &tag[end..];
            continue;
        }
        let mut quote = None;
        let mut end = tag.len();
        for (index, byte) in tag.bytes().enumerate() {
            if quote == Some(byte) {
                quote = None
            } else if quote.is_none() {
                match byte {
                    b'\'' | b'"' => quote = Some(byte),
                    b'>' => {
                        end = index + 1;
                        break;
                    }
                    _ => {}
                }
            }
        }
        let part = &tag[..end];
        out.push_str(part);
        let closing = part.starts_with("</");
        let name = part[if closing { 2 } else { 1 }..]
            .split([' ', '\t', '\n', '\r', '/', '>'])
            .next()
            .unwrap_or("");
        if ["code", "pre", "style", "script", "textarea", "math"]
            .iter()
            .any(|ignored| name.eq_ignore_ascii_case(ignored))
        {
            if closing {
                ignored = ignored.saturating_sub(1)
            } else if !part.ends_with("/>") {
                ignored += 1
            }
        }
        rest = &tag[end..];
    }
    out
}

pub(crate) fn display(c: &Ctx, html: String) -> Result<String> {
    if html.contains([':', ';', '8']) && c.opt("use_smilies", "1")? == "1" {
        Ok(convert(&c.base, &html))
    } else {
        Ok(html)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_pinned_72_core_codes_match_their_static_source() {
        // Only inspect the literal table. Do not load a PHP interpreter or
        // execute any of the source file.
        let source = include_str!("../wp-includes/functions.php");
        let table = source
            .split_once("function smilies_init(")
            .unwrap()
            .1
            .split_once("$wpsmiliestrans = array(")
            .unwrap()
            .1
            .split_once(");")
            .unwrap()
            .0;
        let mut total = 0;
        for row in table.lines().map(str::trim).filter(|s| s.starts_with('\'')) {
            let (tag, raw) = row.split_once("=>").unwrap();
            let tag = tag.trim().trim_matches('\'');
            if tag == ":mrgreen:" {
                assert!(raw.contains("mrgreen.png"));
            } else {
                let bytes = hex::decode(
                    raw.trim()
                        .trim_end_matches(',')
                        .trim_matches('"')
                        .replace("\\x", ""),
                )
                .unwrap();
                assert_eq!(convert("", tag), String::from_utf8(bytes).unwrap(), "{tag}");
            }
            total += 1;
        }
        assert_eq!(total, 43);
    }
    #[test]
    fn exact_boundaries_and_opaque_tags() {
        let text = r#"<p title="> :) ">🙂 :)&nbsp;:D :?: 8) 8-) :P! test:) :)test</p><pre><code> :-D </code> :) </pre><textarea> :-) </textarea><!-- :) -->;)"#;
        assert_eq!(
            convert("https://example.test", text),
            r#"<p title="> :) ">🙂 🙂&nbsp;😀 ❓ 8) 😎 :P! test:) :)test</p><pre><code> :-D </code> :) </pre><textarea> :-) </textarea><!-- :) -->😉"#
        );
    }
    #[test]
    fn bounded_image_expansion_and_site_origin() {
        let text = convert("https://example.test/sites/sub", &":mrgreen: ".repeat(4100));
        assert_eq!(
            text.matches(
                "src=\"https://example.test/sites/sub/wp-includes/images/smilies/mrgreen.png\""
            )
            .count(),
            4096
        );
        assert!(text.ends_with(&":mrgreen: ".repeat(4)));
    }
}
