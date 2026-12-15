//! Article metadata from the pinned 7.2 post-time-to-read block.
//! Do not expand shortcodes or other dynamic blocks just to count a story.
use super::{Post, Renderer, Result, Value, published_reference, yes};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?i)</?[a-z][^>]*>").unwrap());
static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?s)<!--.*?-->").unwrap());
static NBSP: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?i)&nbsp;|&#160;").unwrap());
static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&\S+?;").unwrap());
static CONNECTOR: LazyLock<Regex> = LazyLock::new(|| Regex::new("--|—").unwrap());
static NONWORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"[\x{21}-\x{40}\x{5b}-\x{60}\x{7b}-\x{7e}\x{80}-\x{bf}\x{d7}\x{f7}\x{2000}-\x{2bff}\x{2e00}-\x{2e7f}]"
).unwrap()
});

fn units(source: &str, japanese: bool) -> usize {
    let parts = MARKUP.replace_all(source, "\n");
    let parts = COMMENT.replace_all(&parts, "");
    let parts = NBSP.replace_all(&parts, " ");
    if japanese {
        // Unicode scalar values here already count a supplementary
        // character as one rather than two UTF-16 surrogate units.
        ENTITY
            .replace_all(&parts, "a")
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .count()
    } else {
        let parts = ENTITY.replace_all(&parts, "");
        let parts = CONNECTOR.replace_all(&parts, " ");
        NONWORD.replace_all(&parts, "").split_whitespace().count()
    }
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
fn display(n: usize, a: &Value, ja: bool) -> String {
    let text = match a["displayMode"].as_str().unwrap_or("time") {
        "words" => {
            let value = thousands(n);
            if ja {
                format!("{value}文字")
            } else if n == 1 {
                "1 word".into()
            } else {
                format!("{value} words")
            }
        }
        "time" => {
            let speed = a["averageReadingSpeed"]
                .as_f64()
                .or_else(|| a["averageReadingSpeed"].as_str()?.parse().ok())
                .filter(|v| v.is_finite() && *v >= 1.)
                .unwrap_or(189.);
            let minutes = n as f64 / speed;
            let estimate = |scale: f64| ((minutes * scale).round() as usize).max(1);
            if a.get("displayAsRange").is_none_or(yes) {
                let low = estimate(0.8);
                let high = estimate(1.2).max(low + 1);
                if ja {
                    format!("{low}–{high}分")
                } else {
                    format!("{low}–{high} minutes")
                }
            } else {
                let time = estimate(1.);
                if ja {
                    format!("{time}分")
                } else if time == 1 {
                    "1 minute".into()
                } else {
                    format!("{time} minutes")
                }
            }
        }
        _ => return String::new(),
    };
    let align = match a["textAlign"].as_str() {
        Some(v @ ("center" | "left" | "right")) => format!(" has-text-align-{v}"),
        _ => String::new(),
    };
    format!(r#"<div class="wp-block-post-time-to-read{align}">{text}</div>"#)
}
#[derive(Default)]
pub(super) struct Cache {
    // A transient preview and the public loop row can have the very same ID.
    by_id: HashMap<(i64, bool), usize>,
    bytes: usize,
}
impl Renderer<'_, '_> {
    pub(super) fn reading(&mut self, p: &Post, attrs: &Value, row: bool) -> Result<String> {
        if !self.c.registry.public(&p.kind)
            || !p.unlocked(self.c)
            || (p.id <= 0 && p.status != "draft")
        {
            return Ok(String::new());
        }
        let key = (p.id, row);
        let ja = self.c.clock.japanese;
        if let Some(&n) = self.reading.by_id.get(&key) {
            return Ok(display(n, attrs, ja));
        }
        if self.reading.bytes >= 16 * 1024 * 1024 {
            return Ok(String::new());
        }
        let pulled;
        let source = if row {
            // A loop row carries only the first 4096 characters. Fetch the
            // complete body lazily and only once, rechecking visibility.
            let Some(item) = published_reference(self.c, &p.kind, p.id)? else {
                return Ok(String::new());
            };
            pulled = item.content;
            pulled.as_str()
        } else {
            &p.content
        };
        if self.reading.bytes + source.len() > 16 * 1024 * 1024 {
            self.reading.bytes = 16 * 1024 * 1024;
            return Ok(String::new());
        }
        self.reading.bytes += source.len();
        let n = units(source, ja);
        self.reading.by_id.insert(key, n);
        Ok(display(n, attrs, ja))
    }
}
