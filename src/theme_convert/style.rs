//! Best-effort extraction for legacy CSS that cannot be bundled as-is.
//! Generate new declarations from a small vocabulary. No at-rules, remote
//! resources, escapes, selectors with parameters, positioning or URL fields.
use super::{Analyzer, LazyLock, Regex};
use std::{collections::BTreeMap, fmt::Write};

static COMMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)/\*.*?\*/").unwrap());
static COLOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:#[a-f0-9]{3,4}|#[a-f0-9]{6}|#[a-f0-9]{8}|rgba?\([0-9.,% ]{3,36}\)|black|white|transparent|currentcolor)$").unwrap()
});
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]{0,3}\.?[0-9]{1,4})(px|em|rem|%)?$").unwrap());
static FAMILY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^[A-Za-z0-9 ,_'"-]{1,160}$"#).unwrap());

fn selector(s: &str) -> Option<String> {
    match s {
        "body" => Some(".wpr-converted".to_owned()),
        "a" | "a:focus" | "a:hover" | "main" | "article" | "p" | "ul" | "ol" | "li"
        | "blockquote" | "pre" | "code" | "strong" | "b" | "small" | "h1" | "h2" | "h3" | "h4"
        | "h5" | "h6" | "figcaption" | ".entry-content" | ".site-main" | ".site-content"
        | ".entry-title" | ".site-title" | ".site-description" | ".page-title" => {
            Some(format!(".wpr-converted {s}"))
        }
        _ => None,
    }
}

fn size(value: &str, prop: &str) -> bool {
    let Some(cap) = NUMBER.captures(value) else {
        return false;
    };
    let Some(v) = cap[1].parse::<f64>().ok() else {
        return false;
    };
    match (prop, cap.get(2).map_or("", |v| v.as_str())) {
        ("line-height", "") => (1.0..=3.0).contains(&v),
        ("letter-spacing", "em" | "rem") => (0.0..=0.5).contains(&v),
        ("letter-spacing", "px") => (0.0..=8.0).contains(&v),
        (_, "px") => (10.0..=100.0).contains(&v),
        (_, "em" | "rem") => (0.65..=6.0).contains(&v),
        (_, "%") => (65.0..=400.0).contains(&v),
        _ => false,
    }
}

fn accepted(property: &str, value: &str) -> bool {
    match property {
        "color" | "background-color" | "border-color" => COLOR.is_match(value),
        "font-size" | "line-height" | "letter-spacing" => size(value, property),
        "font-family" => {
            FAMILY.is_match(value)
                && value.split(',').all(|item| {
                    let word = item.trim();
                    let bare = word
                        .strip_prefix('"')
                        .and_then(|v| v.strip_suffix('"'))
                        .or_else(|| word.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                        .unwrap_or(word);
                    !bare.is_empty() && !bare.contains(['\'', '"'])
                })
        }
        "font-weight" => matches!(
            value,
            "normal"
                | "bold"
                | "bolder"
                | "lighter"
                | "100"
                | "200"
                | "300"
                | "400"
                | "500"
                | "600"
                | "700"
                | "800"
                | "900"
        ),
        "font-style" => matches!(value, "normal" | "italic" | "oblique"),
        "text-transform" => matches!(value, "none" | "uppercase" | "lowercase" | "capitalize"),
        "text-decoration" => matches!(value, "none" | "underline" | "line-through"),
        _ => false,
    }
}

impl Analyzer {
    pub(super) fn recover_style(&mut self, input: &str) -> String {
        let raw = COMMENTS.replace_all(input, "");
        let mut rules: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut level = 0usize;
        let mut targets = Vec::new();
        for section in raw.split_inclusive(['{', '}']) {
            if let Some(head) = section.strip_suffix('{') {
                if level == 0 {
                    targets.clear();
                    let header = head.rsplit(';').next().unwrap_or("");
                    if !header.contains('@') && header.len() < 2048 {
                        targets.extend(
                            header
                                .split(',')
                                .filter_map(|v| selector(v.trim()))
                                .take(32),
                        );
                    }
                }
                level += 1;
            } else if let Some(declarations) = section.strip_suffix('}') {
                if level == 1 && !targets.is_empty() {
                    for field in declarations.split(';') {
                        let Some((key, value)) = field.split_once(':') else {
                            continue;
                        };
                        let key = key.trim();
                        let value = value.trim();
                        let property = if key == "background" {
                            "background-color"
                        } else {
                            key
                        };
                        if !accepted(property, value) {
                            continue;
                        }
                        for target in &targets {
                            rules
                                .entry(target.clone())
                                .or_default()
                                .insert(property.to_owned(), value.to_owned());
                        }
                    }
                }
                level = level.saturating_sub(1);
            }
        }
        self.report.recovered_style_rules = rules.len();
        let mut out = String::new();
        for (target, props) in rules {
            write!(out, "{target}{{").unwrap();
            for (k, v) in props {
                write!(out, "{k}:{v};").unwrap();
            }
            out.push_str("}\n");
        }
        out
    }
}
