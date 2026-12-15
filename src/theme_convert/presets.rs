//! Compile a bounded subset of theme.json presets to local, scoped CSS.
//! Keep WordPress's saved .has-… classes useful without importing PHP,
//! free-form selectors, custom CSS, remote resources or new executable code.
use super::{Analyzer, BTreeMap, BTreeSet, LazyLock, Options, Regex, Report, Result, Value};
use std::fmt::Write;

static CORE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../wp-includes/theme.json")).expect("pinned core presets")
});
static LENGTH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^-?(?:[0-9]{1,4}(?:\.[0-9]{1,5})?|\.[0-9]{1,5})(?:px|em|rem|ch|vw|vh|%)$").unwrap()
});
static FUNC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)([a-z][a-z-]*)\(").unwrap());
static VAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"var\(--wp--preset--([a-z-]+?)--([a-z0-9-]+)\)").unwrap());
const MAX_PRESETS: usize = 112;

fn slug(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|n| n.is_ascii_lowercase() || n.is_ascii_digit() || n == b'-')
}
fn function(value: &str, kinds: &[&str]) -> bool {
    if !value.ends_with(')')
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" #.,%-_()+*/".contains(&b))
        || value.contains("/*")
        || value.contains("*/")
    {
        return false;
    }
    let mut depth = 0;
    for (i, ch) in value.bytes().enumerate() {
        if ch == b'(' {
            depth += 1;
        }
        if ch == b')' {
            depth -= 1;
        }
        if !(0..=8).contains(&depth) || depth == 0 && ch == b')' && i + 1 != value.len() {
            return false;
        }
    }
    depth == 0
        && value
            .split_once('(')
            .is_some_and(|(kind, _)| kinds.contains(&kind))
        && FUNC.captures_iter(value).all(|v| {
            matches!(
                &v[1],
                "rgb"
                    | "rgba"
                    | "hsl"
                    | "hsla"
                    | "color-mix"
                    | "var"
                    | "linear-gradient"
                    | "radial-gradient"
                    | "min"
                    | "max"
                    | "clamp"
                    | "calc"
            )
        })
}
fn size(value: &str) -> bool {
    value == "0" || LENGTH.is_match(value) || function(value, &["calc", "min", "max", "clamp"])
}
fn family(value: &str) -> bool {
    value.split(',').all(|name| {
        let name = name.trim();
        let name = name
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| name.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            .unwrap_or(name);
        !name.is_empty()
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b" -_".contains(&c))
    })
}
fn weight(value: &str) -> bool {
    matches!(value, "normal" | "bold" | "bolder" | "lighter")
        || value.parse::<u16>().is_ok_and(|n| (1..=1000).contains(&n))
}
fn literal(kind: &str, value: &str) -> bool {
    if value.is_empty() || value.len() > 320 {
        return false;
    }
    match kind {
        "color" => {
            value.strip_prefix('#').is_some_and(|v| {
                matches!(v.len(), 3 | 4 | 6 | 8) && v.bytes().all(|n| n.is_ascii_hexdigit())
            }) || matches!(
                value,
                "transparent" | "currentColor" | "currentcolor" | "black" | "white"
            ) || function(value, &["rgb", "rgba", "hsl", "hsla", "color-mix"])
        }
        "gradient" => function(value, &["linear-gradient", "radial-gradient"]),
        "font-size" | "spacing" => size(value),
        "font-family" => family(value),
        "font-weight" => weight(value),
        "font-style" => matches!(value, "normal" | "italic" | "oblique"),
        "letter-spacing" => value == "normal" || size(value),
        "line-height" => {
            value == "normal"
                || size(value)
                || value.parse::<f32>().is_ok_and(|v| (0.5..=5.0).contains(&v))
        }
        _ => false,
    }
}

#[derive(Default)]
struct Presets {
    values: BTreeMap<(&'static str, String), String>,
}
impl Presets {
    fn collect(theme: &Value, report: &mut Report) -> Self {
        let mut presets = Self::default();
        for (kind, group, key, field, defaults) in [
            ("color", "color", "palette", "color", "defaultPalette"),
            (
                "gradient",
                "color",
                "gradients",
                "gradient",
                "defaultGradients",
            ),
            (
                "font-size",
                "typography",
                "fontSizes",
                "size",
                "defaultFontSizes",
            ),
            (
                "font-family",
                "typography",
                "fontFamilies",
                "fontFamily",
                "",
            ),
            ("spacing", "spacing", "spacingSizes", "size", ""),
        ] {
            let options = &theme["settings"][group];
            for (source, enabled) in [
                (
                    &CORE["settings"][group],
                    !defaults.is_empty() && options[defaults] != false,
                ),
                (options, true),
            ] {
                if !enabled {
                    continue;
                }
                for entry in source[key].as_array().into_iter().flatten() {
                    let name = entry["slug"].as_str().unwrap_or("");
                    let value = entry[field].as_str().unwrap_or("").trim();
                    if !slug(name)
                        || !literal(kind, value)
                        || value.contains("var(")
                            && (kind != "gradient" || !presets.known_vars(value, "color"))
                    {
                        report.ignored_style_presets += 1;
                        continue;
                    }
                    let key = (kind, name.to_owned());
                    if presets.values.len() >= MAX_PRESETS && !presets.values.contains_key(&key) {
                        report.ignored_style_presets += 1;
                        continue;
                    }
                    presets.values.insert(key, value.to_owned());
                }
            }
        }
        presets
    }
    fn get(&self, kind: &'static str, name: &str) -> Option<&str> {
        self.values
            .get(&(kind, name.to_owned()))
            .map(String::as_str)
    }
    fn known_vars(&self, value: &str, kind: &'static str) -> bool {
        let count = value.matches("var(").count();
        let mut known = 0;
        for found in VAR.captures_iter(value) {
            if &found[1] != kind || self.get(kind, &found[2]).is_none() {
                return false;
            }
            known += 1;
        }
        count == known
    }
    fn property(&self, kind: &'static str, value: &str) -> Option<String> {
        let value = value.trim();
        if let Some(reference) = value.strip_prefix("var:preset|") {
            let (found, name) = reference.split_once('|')?;
            if found != kind || self.get(kind, name).is_none() {
                return None;
            }
            return Some(format!("var(--wp--preset--{kind}--{name})"));
        }
        if let Some(raw) = value
            .strip_prefix("var(--wp--preset--")
            .and_then(|v| v.strip_suffix(')'))
        {
            let (found, name) = raw.split_once("--")?;
            if found != kind || self.get(kind, name).is_none() {
                return None;
            }
            return Some(value.to_owned());
        }
        (literal(kind, value) && self.known_vars(value, kind)).then(|| value.to_owned())
    }
    fn css(&self, scope: &str, root: &mut String, css: &mut String, report: &mut Report) {
        for ((kind, name), value) in &self.values {
            let var = format!("--wp--preset--{kind}--{name}");
            write!(root, "{var}:{value};").unwrap();
            let props: &[(&str, &str)] = match *kind {
                "color" => &[
                    ("color", "color"),
                    ("background-color", "background-color"),
                    ("border-color", "border-color"),
                ],
                "gradient" => &[("gradient-background", "background")],
                "font-size" => &[("font-size", "font-size")],
                "font-family" => &[("font-family", "font-family")],
                _ => &[],
            };
            for (suffix, prop) in props {
                let class = format!("has-{name}-{suffix}");
                writeln!(css, "{scope} .{class}{{{prop}:var({var}) !important}}").unwrap();
                report.preset_classes.insert(class);
            }
        }
        for (key, alias) in [
            ("base", "paper"),
            ("contrast", "ink"),
            ("accent", "accent"),
            ("accent-1", "accent"),
            ("accent-6", "rule"),
        ] {
            if let Some(color) = self.get("color", key) {
                write!(root, "--{alias}:{color};").unwrap();
            }
        }
    }
}

fn attributes(
    presets: &Presets,
    theme: &Value,
    base: &str,
    report: &mut Report,
) -> BTreeMap<&'static str, String> {
    let mut styles = BTreeMap::new();
    for (property, kind, location) in [
        ("color", "color", "color/text"),
        ("background-color", "color", "color/background"),
        ("font-family", "font-family", "typography/fontFamily"),
        ("font-size", "font-size", "typography/fontSize"),
        ("font-style", "font-style", "typography/fontStyle"),
        ("font-weight", "font-weight", "typography/fontWeight"),
        ("line-height", "line-height", "typography/lineHeight"),
        (
            "letter-spacing",
            "letter-spacing",
            "typography/letterSpacing",
        ),
    ] {
        let pointer = format!("{base}/{location}");
        let Some(v) = theme.pointer(&pointer) else {
            continue;
        };
        let raw = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        };
        if let Some(value) = presets.property(kind, &raw) {
            report.mapped_style_properties.insert(pointer);
            styles.insert(property, value);
        } else {
            report.unresolved_style_properties.insert(pointer);
        }
    }
    styles
}
fn declarations(styles: &BTreeMap<&str, String>) -> String {
    let mut output = String::new();
    for (key, value) in styles {
        write!(output, "{key}:{value};").unwrap();
    }
    output
}

impl Analyzer {
    fn preset_faces(&mut self, theme: &Value, parent: bool, families: &[String], css: &mut String) {
        let Some(fonts) = theme
            .pointer("/settings/typography/fontFamilies")
            .and_then(Value::as_array)
        else {
            return;
        };
        let mut emitted = BTreeSet::new();
        for selected in families {
            let Some(name) = selected
                .strip_prefix("var(--wp--preset--font-family--")
                .and_then(|s| s.strip_suffix(')'))
            else {
                continue;
            };
            if !emitted.insert(name) {
                continue;
            }
            let Some(font) = fonts.iter().rev().find(|f| f["slug"] == name) else {
                continue;
            };
            for face in font["fontFace"].as_array().into_iter().flatten() {
                let src = face["src"]
                    .as_str()
                    .or_else(|| face["src"].get(0)?.as_str())
                    .unwrap_or("");
                let name = face["fontFamily"].as_str().unwrap_or("");
                let weight_value = face["fontWeight"].as_str().unwrap_or("400");
                let style = face["fontStyle"].as_str().unwrap_or("normal");
                if src.ends_with(".woff2")
                    && name.len() <= 120
                    && family(name)
                    && weight_value.len() <= 12
                    && (1..=2).contains(&weight_value.split(' ').count())
                    && weight_value.split(' ').all(weight)
                    && literal("font-style", style)
                    && css.len() < 48 * 1024
                    && let Ok(asset) = self.asset(src, parent)
                {
                    writeln!(css,"@font-face{{font-family:{name};font-weight:{weight_value};font-style:{style};font-display:swap;src:url(\"{asset}\") format(\"woff2\")}}").unwrap()
                } else {
                    self.limit(
                        "One or more source font faces exceed the local budget or are unsupported.",
                    )
                }
            }
        }
    }
    pub(super) fn style_tokens(&mut self, opts: &Options) -> Result<String> {
        let Some(layer) = self.src.style_layers(opts, &mut self.report)? else {
            return Ok(String::new());
        };
        let theme = layer.data;
        let scope = format!("body.{}", self.report.slug);
        let presets = Presets::collect(&theme, &mut self.report);
        let (mut root, mut css, mut families) = (String::new(), String::new(), Vec::new());
        presets.css(&scope, &mut root, &mut css, &mut self.report);
        for (field, token) in [("contentSize", "content-size"), ("wideSize", "wide-size")] {
            let path = format!("/settings/layout/{field}");
            if let Some(value) = theme.pointer(&path) {
                if let Some(v) = value
                    .as_str()
                    .filter(|v| literal("spacing", v) && !v.contains("var("))
                {
                    write!(root, "--wp--style--global--{token}:{v};").unwrap();
                    self.report.mapped_style_properties.insert(path);
                } else {
                    self.report.unresolved_style_properties.insert(path);
                }
            }
        }
        let mut body = attributes(&presets, &theme, "/styles", &mut self.report);
        for (key, alias) in [("background-color", "paper"), ("color", "ink")] {
            if let Some(value) = body.remove(key) {
                write!(root, "--{alias}:{value};").unwrap();
            }
        }
        if let Some(stack) = body.get("font-family") {
            families.push(stack.clone());
            let family = stack
                .strip_prefix("var(--wp--preset--font-family--")
                .and_then(|s| s.strip_suffix(')'))
                .and_then(|id| presets.get("font-family", id))
                .unwrap_or(stack);
            write!(root, "--sans:{family};--serif:{family};").unwrap();
        }
        body.entry("font-family")
            .or_insert_with(|| "var(--sans)".into());
        writeln!(css, "{scope}{{{root}{}}}", declarations(&body)).unwrap();
        body.remove("font-family");
        if !body.is_empty() {
            writeln!(
                css,
                "{scope} .prose,{scope} .summary{{{}}}",
                declarations(&body)
            )
            .unwrap();
        }
        for (element, selector) in [
            ("heading", ":is(h1,h2,h3,h4,h5,h6)"),
            ("h1", "h1"),
            ("h2", "h2"),
            ("h3", "h3"),
            ("h4", "h4"),
            ("h5", "h5"),
            ("h6", "h6"),
            ("link", "a:not(.button)"),
            ("button", ".wp-block-button__link"),
            ("caption", "figcaption"),
        ] {
            let values = attributes(
                &presets,
                &theme,
                &format!("/styles/elements/{element}"),
                &mut self.report,
            );
            if values.is_empty() {
                continue;
            }
            if let Some(stack) = values.get("font-family") {
                families.push(stack.clone());
            }
            writeln!(css, "{scope} {selector}{{{}}}", declarations(&values)).unwrap();
        }
        self.preset_faces(&theme, layer.parent_fonts, &families, &mut css);
        if self.report.ignored_style_presets != 0
            || !self.report.unresolved_style_properties.is_empty()
        {
            self.limit("Some style presets or properties were absent, unsafe, over budget or unsupported. See the style counts and unresolved paths.");
        }
        self.limit("theme.json maps supported preset classes, layout, colors and typography, not the full global style engine or arbitrary CSS.");
        css.push_str(".wpr-converted .prose{max-width:var(--wp--style--global--content-size,43rem)}.wpr-converted main{max-width:var(--wp--style--global--wide-size,77rem)}");
        Ok(css)
    }
}
