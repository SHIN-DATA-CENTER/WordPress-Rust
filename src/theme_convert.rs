//! Offline, intentionally bounded migration of WordPress theme *data*.
//! No PHP engine, Node process, package-manager hooks, downloads or executable source loading.
mod assigned;
mod classic;
mod inheritance;
mod parts;
mod patterns;
mod style;
use crate::{
    auth,
    blocks::{Block, tree},
    data::{esc, slug},
    error::{Fault, Result},
    paths::{is_link, ordinary},
    themes::{self, Package},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
pub use inheritance::ParentTheme;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};

const MAX_TEXT: usize = 512 * 1024;
const MAX_ASSETS: usize = 560 * 1024;
const MAX_EXPANDED: usize = 2 * 1024 * 1024;
const MAX_FILES: usize = 4096;
static PHP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<\?(?:php|=)?(.*?)\?>").unwrap());
static LOCALIZE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)^\s*(?:echo\s+)?(?:esc_html_e|esc_attr_e|esc_html_x|esc_attr_x|esc_html__|esc_attr__|__|_e|_x)\s*\(\s*'([^'\\]*)'\s*(?:,\s*'[^'\\]*'\s*)*\)\s*;?\s*$"#).unwrap()
});
static HOOK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(add_action|add_filter|register_block_type|add_shortcode|register_post_type)\s*\(\s*['"]([a-zA-Z0-9_./:-]+)['"]"#).unwrap()
});
static PHP_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b([a-zA-Z_][a-zA-Z0-9_]*)\s*\(").unwrap());
static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)url\(\s*['"]?([^)'"]+)['"]?\s*\)"#).unwrap());

#[derive(Default, Debug, Serialize)]
pub struct Report {
    pub source_theme: String,
    pub source_kind: String,
    pub parent_theme: Option<ParentTheme>,
    pub parent_style_imports: usize,
    pub inherited_templates: BTreeSet<String>,
    pub child_overrides: BTreeSet<String>,
    pub available_variations: BTreeSet<String>,
    pub selected_variations: Vec<String>,
    pub slug: String,
    pub author: String,
    pub license: String,
    pub dry_run: bool,
    pub installable: bool,
    pub partial: bool,
    pub templates: BTreeMap<String, String>,
    pub excluded_templates: BTreeSet<String>,
    pub custom_templates: BTreeMap<String, String>,
    pub excluded_custom_templates: BTreeMap<String, String>,
    pub block_template_parts: BTreeMap<String, String>,
    pub inline_template_parts: BTreeSet<String>,
    pub legacy_array_patterns: BTreeSet<String>,
    pub converted_assets: BTreeMap<String, String>,
    pub resolved_template_parts: BTreeSet<String>,
    pub unresolved_template_parts: BTreeSet<String>,
    pub recovered_style_rules: usize,
    pub mapped_blocks: BTreeSet<String>,
    pub unsupported_blocks: BTreeSet<String>,
    pub php_hooks: BTreeSet<String>,
    pub dynamic_php: BTreeSet<String>,
    pub excluded_scripts: BTreeSet<String>,
    pub limitations: BTreeSet<String>,
    pub fatal: BTreeSet<String>,
}
#[derive(Default)]
pub struct Options {
    pub requested_slug: Option<String>,
    pub parent: Option<PathBuf>,
    pub variations: Vec<String>,
    pub dry_run: bool,
    pub allow_partial: bool,
    pub javascript: bool,
}
pub struct Conversion {
    pub report: Report,
    pub package: String,
    pub source: String,
    pub notice: String,
    roots: Vec<PathBuf>,
    js: bool,
}

struct Source {
    root: PathBuf,
    files: BTreeMap<String, PathBuf>,
    parent: Option<Box<Source>>,
    legacy_folders: bool,
}
impl Source {
    fn new(input: &Path) -> Result<Self> {
        let root = ordinary(input)?;
        if !root.is_dir() {
            return Err(Fault::bad("Expected a WordPress theme directory."));
        }
        let mut s = Self {
            root: root.clone(),
            files: BTreeMap::new(),
            parent: None,
            legacy_folders: false,
        };
        let mut remaining = MAX_FILES;
        s.scan(&root, 0, &mut remaining)?;
        Ok(s)
    }
    fn scan(&mut self, dir: &Path, depth: usize, remaining: &mut usize) -> Result<()> {
        if depth > 12 {
            return Err(Fault::bad("Theme directory is too deep."));
        }
        for entry in fs::read_dir(dir)? {
            *remaining = remaining
                .checked_sub(1)
                .ok_or_else(|| Fault::bad("Theme has too many entries."))?;
            let path = entry?.path();
            let meta = fs::symlink_metadata(&path)?;
            if is_link(&meta) {
                return Err(Fault::bad("Links and reparse points are not converted."));
            }
            let name = path
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or_else(|| Fault::bad("Use UTF-8 filenames."))?;
            if name.contains(['\\', ':', '\n', '\r']) {
                return Err(Fault::bad("Invalid theme path."));
            }
            if meta.is_dir() {
                if depth == 0 && matches!(name, "block-templates" | "block-template-parts") {
                    self.legacy_folders = true;
                }
                if !matches!(name, ".git" | ".svn" | "node_modules" | "vendor") {
                    self.scan(&path, depth + 1, remaining)?
                }
            } else if meta.is_file() {
                let relative = path
                    .strip_prefix(&self.root)
                    .map_err(Fault::internal)?
                    .to_str()
                    .ok_or_else(|| Fault::bad("Invalid file."))?
                    .replace('\\', "/");
                self.files.insert(relative, path);
            } else {
                return Err(Fault::bad("Only regular files can be converted."));
            }
        }
        Ok(())
    }
    fn bytes(&self, name: &str, max: usize) -> Result<Vec<u8>> {
        // References can only select entries in the prevalidated local inventory.
        let path = self
            .files
            .get(name)
            .ok_or_else(|| Fault::bad("Missing referenced theme file."))?;
        if !self.owns(name)
            && let Some(parent) = &self.parent
        {
            return parent.bytes(name, max);
        }
        let current = ordinary(path)?;
        if !current.starts_with(&self.root) || !current.is_file() {
            return Err(Fault::bad("File leaves theme directory."));
        }
        let mut out = vec![];
        fs::File::open(current)?
            .take((max + 1) as u64)
            .read_to_end(&mut out)?;
        if out.len() > max {
            return Err(Fault::bad("Theme file exceeds conversion limit."));
        }
        Ok(out)
    }
    fn read(&self, name: &str) -> Result<String> {
        let raw = self.bytes(name, MAX_TEXT)?;
        Ok(String::from_utf8(raw)
            .map_err(|_| Fault::bad("Theme text must be UTF-8."))?
            .replace("\r\n", "\n"))
    }
}
fn header(css: &str, key: &str) -> String {
    css.lines()
        .take(80)
        .filter_map(|l| {
            l.trim()
                .trim_start_matches(['*', '/', ' ', '\t'])
                .split_once(':')
        })
        .find_map(|(k, v)| {
            k.trim()
                .eq_ignore_ascii_case(key)
                .then(|| v.trim().trim_end_matches("*/").trim().to_owned())
        })
        .unwrap_or_default()
}
fn fallback(s: String, otherwise: &str) -> String {
    if s.trim().is_empty() {
        otherwise.into()
    } else {
        s
    }
}
fn short(s: &str, count: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(count).collect()
}
fn slot(s: &str) -> String {
    format!("{{{{{s}}}}}")
}
struct Analyzer {
    src: Source,
    report: Report,
    assets: BTreeMap<String, String>,
    asset_bytes: usize,
    remaining: usize,
    visited: BTreeSet<String>,
    body: bool,
    article: bool,
    article_title: bool,
    generated_body: Option<themes::generated::Body>,
}
impl Analyzer {
    fn limit(&mut self, s: impl Into<String>) {
        self.report.limitations.insert(s.into());
    }
    fn body_slot(&mut self) -> String {
        if self.body {
            self.generated_body = None;
            self.limit("Additional query loops or content regions require manual mapping.");
            return String::new();
        }
        self.body = true;
        slot("content")
    }
    fn php_literal(&mut self, s: &str, file: &str) -> String {
        PHP.replace_all(s, |cap: &regex::Captures| {
            let src = cap[1].trim();
            if src.starts_with("/*") && src.ends_with("*/") || src.is_empty() {
                return String::new();
            }
            if let Some(local) = LOCALIZE.captures(src) {
                return esc(&local[1]);
            }
            if let Some(text) = self.credit(src, "printf") {
                return text;
            }
            self.report.dynamic_php.insert(file.into());
            String::new()
        })
        .into_owned()
    }
    fn scan_inner(&mut self, items: &[Block]) {
        for block in items {
            if let Block::Part { kind, inner, .. } = block {
                if matches!(
                    kind.as_str(),
                    "group"
                        | "columns"
                        | "column"
                        | "paragraph"
                        | "heading"
                        | "post-template"
                        | "post-title"
                        | "post-content"
                        | "post-excerpt"
                        | "post-date"
                        | "post-author-name"
                        | "post-terms"
                        | "post-comments-link"
                        | "post-featured-image"
                        | "query-pagination"
                        | "query-pagination-next"
                        | "query-pagination-previous"
                        | "query-pagination-numbers"
                        | "query-no-results"
                        | "read-more"
                ) {
                    self.report.mapped_blocks.insert(kind.clone());
                } else {
                    self.report.unsupported_blocks.insert(kind.clone());
                }
                self.scan_inner(inner)
            }
        }
    }
    fn blocks(&mut self, items: &[Block]) -> Result<String> {
        let mut out = String::new();
        for block in items {
            let Block::Part { kind, attrs, inner } = block else {
                if let Block::Text(t) = block {
                    if t.contains("{{") || t.contains("}}") {
                        return Err(Fault::bad(
                            "Source contains reserved native template slots.",
                        ));
                    }
                    out.push_str(t)
                }
                continue;
            };
            let slug = attrs["slug"].as_str().unwrap_or("");
            if kind == "post-title" {
                self.article_title = true;
            }
            let mapped = match kind.as_str() {
                "group" if attrs["layout"]["type"] == "flex" => {
                    parts::flex_group(self.blocks(inner)?)
                }
                "group" | "columns" | "column" | "paragraph" | "heading" | "spacer"
                | "separator" | "list" | "list-item" | "quote" | "row" | "stack" | "html" => {
                    self.blocks(inner)?
                }
                "site-title" => slot(if attrs["isLink"] == false {
                    "siteTitle"
                } else {
                    "siteLink"
                }),
                "loginout" if inner.is_empty() => {
                    if attrs["displayLoginAsForm"] == true || attrs["redirectToCurrent"] == true {
                        self.limit("Login/out templates link to the dedicated local account screen; embedded credential forms and requested redirect destinations are omitted.");
                    }
                    slot("loginOut")
                }
                "search" if inner.is_empty() && attrs.get("query").is_none() => {
                    if attrs.as_object().is_some_and(|v| !v.is_empty()) {
                        self.limit("Search uses the native site-scoped form; source labels, button layout and sticky/overlay behavior are not reproduced.");
                    }
                    slot("searchForm")
                }
                "site-logo" => {
                    if attrs.get("width").is_some() || attrs["linkTarget"] == "_blank" {
                        self.limit("Site logo uses native theme sizing and same-tab links.");
                    }
                    slot(if attrs["isLink"] == false {
                        "siteLogoImage"
                    } else {
                        "siteLogo"
                    })
                }
                "site-tagline" => slot("siteDescription"),
                "navigation" | "page-list" => {
                    self.limit(
                        "Navigation uses the active local primary menu or published pages; source menu IDs and overlay scripts are not imported.",
                    );
                    r#"<nav class="wp-block-navigation">{{navigation}}</nav>"#.into()
                }
                "query" | "post-template" => {
                    if kind == "query" && !self.body {
                        self.generated_body = assigned::recent(&attrs["query"], inner);
                    }
                    self.scan_inner(inner);
                    self.limit("Queries use the Rust listing, pagination and article layout, not arbitrary block query attributes.");
                    self.body_slot()
                }
                "post-content" | "post-excerpt" => {
                    if !self.body && kind == "post-content" {
                        self.article = true;
                    }
                    self.body_slot()
                }
                "post-title"
                | "post-date"
                | "post-author-name"
                | "post-terms"
                | "post-featured-image"
                | "post-comments-form"
                | "query-title"
                | "comments"
                | "comments-title"
                | "post-navigation-link" => {
                    self.limit(
                        "Article metadata, comments and archive headings use the native layout.",
                    );
                    String::new()
                }
                "template-part" => self.part_reference(slug, attrs),
                "pattern" => {
                    let name = slug.rsplit('/').next().unwrap_or("");
                    let php = format!("patterns/{name}.php");
                    let html = format!("patterns/{name}.html");
                    let legacy = format!("inc/patterns/{name}.php");
                    if name.contains("comments") && self.body {
                        self.limit(
                            "Comment patterns are consolidated into the native comment form.",
                        );
                        String::new()
                    } else if name.contains("keep-reading") && self.body {
                        self.report
                            .unsupported_blocks
                            .insert(format!("pattern:{slug}"));
                        String::new()
                    } else if self.src.files.contains_key(&php) {
                        self.pattern(&php)?
                    } else if self.src.files.contains_key(&html) {
                        self.pattern(&html)?
                    } else if self.src.files.contains_key(&legacy) {
                        self.pattern(&legacy)?
                    } else {
                        self.report
                            .unsupported_blocks
                            .insert(format!("pattern:{slug}"));
                        String::new()
                    }
                }
                other => {
                    self.report.unsupported_blocks.insert(other.into());
                    String::new()
                }
            };
            if !self.report.unsupported_blocks.contains(kind) {
                self.report.mapped_blocks.insert(kind.to_owned());
            }
            out.push_str(&mapped);
            if out.len() > MAX_EXPANDED {
                return Err(Fault::bad(
                    "Expanded theme markup exceeds conversion limits.",
                ));
            }
        }
        Ok(out)
    }
    fn pattern(&mut self, file: &str) -> Result<String> {
        if self.visited.len() >= 10 || !self.visited.insert(file.to_owned()) {
            return Err(Fault::bad(
                "Recursive or oversized theme pattern reference.",
            ));
        }
        let result = (|| {
            let raw = self.src.read(file)?;
            self.remaining = self
                .remaining
                .checked_sub(raw.len().max(128))
                .ok_or_else(|| Fault::bad("Theme pattern expansion budget exceeded."))?;
            let text = if file.starts_with("inc/patterns/") {
                let Some(text) = self.legacy_pattern(&raw) else {
                    self.report.dynamic_php.insert(file.to_owned());
                    self.report
                        .unsupported_blocks
                        .insert(format!("pattern:{file}"));
                    return Ok(String::new());
                };
                self.report.legacy_array_patterns.insert(file.to_owned());
                text
            } else {
                self.php_literal(&raw, file)
            };
            if text.contains("<?") {
                return Err(Fault::bad("Unclosed PHP template section."));
            }
            let nodes = tree(&text)?;
            self.blocks(&nodes)
        })();
        self.visited.remove(file);
        result
    }
    fn project_layout(&mut self, name: &str, block: bool, missing: bool) -> Result<String> {
        self.body = false;
        self.article = false;
        self.article_title = false;
        self.generated_body = None;
        let raw = if block {
            self.pattern(name)?
        } else {
            self.classic(name)?
        };
        let raw = if !self.body && missing {
            let projected = classic::missing_page(&raw)?;
            self.limit("404 uses the native missing-page message and home link within structural wrappers. One recognized search form is retained; other original text, widgets and branches are not.");
            projected
        } else if self.body {
            raw
        } else {
            return Err(Fault::bad("No recognized content region."));
        };
        let clean = themes::clean_layout(&raw)?;
        if clean.trim() != raw.trim() {
            self.limit(
                "Structural sanitization removed unsupported HTML, attributes or inline styles.",
            );
        }
        let body = if clean.contains("<main") {
            if clean.contains("id=\"content\"") {
                clean
            } else {
                clean.replacen("<main", "<main id=\"content\"", 1)
            }
        } else {
            format!("<main id=\"content\">{clean}</main>")
        };
        themes::clean_layout(&format!(
            "<div class=\"wp-site-blocks wpr-converted\">{body}</div>"
        ))
    }
    fn layouts(&mut self, block: bool) -> BTreeMap<String, String> {
        let mut maps = BTreeMap::new();
        let mut available = BTreeSet::new();
        for (source, view) in crate::layouts::template_views() {
            let name = if block {
                let Some(path) = self.src.block_file(false, source) else {
                    continue;
                };
                path
            } else {
                format!("{source}.php")
            };
            if !self.src.files.contains_key(&name) || maps.contains_key(view) {
                continue;
            }
            let made = self.project_layout(&name, block, view == "notFound");
            match made {
                Ok(layout) => {
                    maps.insert(view.to_string(), layout);
                    available.insert(name.clone());
                    self.report.templates.insert(view.to_string(), name);
                }
                Err(e) => {
                    let reason = format!("{name}: {}", e.2);
                    if view == "index" {
                        self.report.fatal.insert(reason);
                    } else {
                        self.limit(reason);
                    }
                }
            }
        }
        for file in self.src.files.keys() {
            if ((file.starts_with("templates/") || file.starts_with("block-templates/"))
                && file.ends_with(".html")
                || !block
                    && file.ends_with(".php")
                    && !file.contains('/')
                    && file != "functions.php")
                && !available.contains(file)
            {
                self.report.excluded_templates.insert(file.clone());
            }
        }
        if !maps.contains_key("index") {
            self.report
                .fatal
                .insert("No convertible index template.".into());
        }
        maps
    }
    fn asset(&mut self, input: &str, parent: bool) -> Result<String> {
        let name = input
            .trim()
            .trim_start_matches("file:")
            .trim_start_matches("./");
        if input.contains("..")
            || name.contains([':', '\\', '?', '#'])
            || name.starts_with('/')
            || name.is_empty()
        {
            return Err(Fault::bad("Nonlocal or ambiguous CSS asset."));
        }
        let origin = if parent {
            format!("parent:{name}")
        } else {
            name.to_owned()
        };
        if let Some(key) = self.report.converted_assets.get(&origin) {
            return Ok(key.clone());
        }
        let ext = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default();
        let bytes = self.src.asset_file(name, parent)?;
        let encoded = STANDARD.encode(&bytes);
        let key = format!("asset-{}.{}", &auth::digest(&encoded)[..20], ext);
        if self.assets.get(&key) == Some(&encoded) {
            self.report.converted_assets.insert(origin, key.clone());
            return Ok(key);
        }
        if self.assets.len() >= 32 || self.asset_bytes + bytes.len() > MAX_ASSETS {
            return Err(Fault::bad("Bundled media limit reached."));
        }
        themes::asset_mime(&key, &bytes)?;
        self.asset_bytes += bytes.len();
        self.assets.insert(key.clone(), encoded);
        self.report.converted_assets.insert(origin, key.clone());
        Ok(key)
    }
    fn css(&mut self, input: &str, parent: bool) -> String {
        let lower = input.to_ascii_lowercase();
        if lower.contains("@import")
            || lower.contains("expression(")
            || lower.contains("javascript:")
            || lower.contains("<?")
            || lower.contains("image-set(")
            || lower.contains("-moz-binding")
            || input.len() > 180 * 1024
            || input.contains('\\')
        {
            self.limit("Full style.css was not bundled. Only supported static colors and typography were recovered; media queries and layout rules require review.");
            return self.recover_style(input);
        }
        let rewritten=URL.replace_all(input,|cap:&regex::Captures|{
            match self.asset(cap[1].trim(),parent){
                Ok(key)=>format!("url(\"{key}\")"),
                Err(_)=>{self.limit("Some CSS URLs were remote, missing, unsafe or over the asset limit; removed.");"none".into()}
            }
        });
        if rewritten.len() > 180 * 1024 {
            self.limit("CSS over 180 KiB; only supported static color and typography rules were recovered.");
            return self.recover_style(input);
        }
        rewritten.into_owned()
    }
    fn style_tokens(&mut self, opts: &Options) -> Result<String> {
        let Some(layer) = self.src.style_layers(opts, &mut self.report)? else {
            return Ok(String::new());
        };
        let theme = layer.data;
        let mut root = String::new();
        let mut css = String::new();
        let safe = |value: &str| {
            !value.is_empty()
                && value.len() < 200
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "#%.,-() '_\"".contains(c))
                && !value.to_ascii_lowercase().contains("url(")
        };
        if let Some(palette) = theme
            .pointer("/settings/color/palette")
            .and_then(Value::as_array)
        {
            for token in palette {
                let key = token["slug"].as_str().unwrap_or("");
                let color = token["color"].as_str().unwrap_or("");
                if themes::valid_slug(key) && safe(color) {
                    write!(root, "--wp--preset--color--{key}:{color};").unwrap();
                    let alias = match key {
                        "base" => "paper",
                        "contrast" => "ink",
                        "accent" | "accent-1" => "accent",
                        "accent-6" => "rule",
                        _ => "",
                    };
                    if !alias.is_empty() {
                        write!(root, "--{alias}:{color};").unwrap()
                    }
                }
            }
        }
        for (pointer, token) in [
            ("/settings/layout/contentSize", "content-size"),
            ("/settings/layout/wideSize", "wide-size"),
        ] {
            if let Some(v) = theme.pointer(pointer).and_then(Value::as_str)
                && safe(v)
            {
                write!(root, "--wp--style--global--{token}:{v};").unwrap();
            }
        }
        for (pointer, kind) in [
            ("/settings/typography/fontSizes", "font-size"),
            ("/settings/spacing/spacingSizes", "spacing"),
        ] {
            if let Some(list) = theme.pointer(pointer).and_then(Value::as_array) {
                for item in list {
                    let key = item["slug"].as_str().unwrap_or("");
                    let v = item["size"].as_str().unwrap_or("");
                    if !key.is_empty()
                        && key.len() <= 40
                        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        && safe(v)
                    {
                        write!(root, "--wp--preset--{kind}--{key}:{v};").unwrap()
                    }
                }
            }
        }
        let family = theme
            .pointer("/styles/typography/fontFamily")
            .and_then(Value::as_str)
            .unwrap_or("");
        if let Some(fonts) = theme
            .pointer("/settings/typography/fontFamilies")
            .and_then(Value::as_array)
        {
            for font in fonts {
                let key = font["slug"].as_str().unwrap_or("");
                let stack = font["fontFamily"].as_str().unwrap_or("");
                if !themes::valid_slug(key) || !safe(stack) {
                    continue;
                }
                write!(root, "--wp--preset--font-family--{key}:{stack};").unwrap();
                if family != format!("var(--wp--preset--font-family--{key})") {
                    continue;
                }
                write!(root, "--sans:{stack};--serif:{stack};").unwrap();
                if let Some(faces) = font["fontFace"].as_array() {
                    for face in faces {
                        let src = face["src"]
                            .as_str()
                            .or_else(|| face["src"].get(0)?.as_str())
                            .unwrap_or("");
                        let name = face["fontFamily"].as_str().unwrap_or("");
                        let weight = face["fontWeight"].as_str().unwrap_or("400");
                        let style = face["fontStyle"].as_str().unwrap_or("normal");
                        if src.ends_with(".woff2")
                            && safe(name)
                            && safe(weight)
                            && safe(style)
                            && let Ok(asset) = self.asset(src, layer.parent_fonts)
                        {
                            writeln!(css,"@font-face{{font-family:{name};font-weight:{weight};font-style:{style};font-display:swap;src:url(\"{asset}\") format(\"woff2\")}}").unwrap()
                        } else {
                            self.limit("One or more source font faces exceed the local budget or are unsupported.")
                        }
                    }
                }
            }
        }
        for (path, key) in [
            ("/styles/color/background", "paper"),
            ("/styles/color/text", "ink"),
        ] {
            if let Some(value) = theme
                .pointer(path)
                .and_then(Value::as_str)
                .filter(|v| safe(v))
            {
                write!(root, "--{key}:{value};").unwrap();
            }
        }
        self.limit("theme.json mapping covers palette, layout widths, basic sizes and the primary typeface, not the full global style engine.");
        write!(css,"body.{}{{{root}font-family:var(--sans)}}.wpr-converted .prose{{max-width:var(--wp--style--global--content-size,43rem)}}.wpr-converted main{{max-width:var(--wp--style--global--wide-size,77rem)}}",self.report.slug).unwrap();
        Ok(css)
    }
    fn check_dependencies(&mut self) -> Result<()> {
        let mut php_bytes = 0;
        for (source, prefix) in std::iter::once((&self.src, ""))
            .chain(self.src.parent.as_deref().map(|s| (s, "parent:")))
        {
            for file in source.files.keys().filter(|name| source.owns(name)) {
                let label = format!("{prefix}{file}");
                if file.ends_with(".js") || file.ends_with(".mjs") || file.ends_with(".ts") {
                    self.report.excluded_scripts.insert(label.clone());
                }
                if file == "functions.php" || file.starts_with("inc/") && file.ends_with(".php") {
                    let raw = source.read(file)?;
                    php_bytes += raw.len();
                    if php_bytes > 4 * 1024 * 1024 {
                        return Err(Fault::bad("PHP inventory is too large."));
                    }
                    for captures in HOOK.captures_iter(&raw) {
                        self.report
                            .php_hooks
                            .insert(format!("{}: {}({})", label, &captures[1], &captures[2]));
                    }
                    self.report.dynamic_php.insert(label);
                }
            }
        }
        Ok(())
    }
}
pub fn analyze(source: &Path, opts: &Options) -> Result<Conversion> {
    let mut src = Source::new(source)?;
    if !src.files.contains_key("style.css") {
        return Err(Fault::bad("This directory has no WordPress style.css."));
    }
    let css = src.read("style.css")?;
    let name = header(&css, "Theme Name");
    if name.is_empty() {
        return Err(Fault::bad("Missing Theme Name header."));
    }
    let mut inheritance = Report::default();
    let parent_css = src.parent_overlay(&css, opts.parent.as_deref(), &mut inheritance)?;
    let block = src.block_file(false, "index").is_some();
    if !block && !src.files.contains_key("index.php") {
        return Err(Fault::bad(
            "Expected templates/index.html, legacy block-templates/index.html, or a classic index.php.",
        ));
    }
    let textdomain = fallback(header(&css, "Text Domain"), &name);
    let id = opts.requested_slug.clone().unwrap_or_else(|| {
        let mut slug = format!("wp-{}", slug(&textdomain));
        if !opts.variations.is_empty() {
            let signature = auth::digest(&opts.variations.join("\n"));
            slug = format!(
                "{}-{}",
                short(&slug, 37).trim_end_matches('-'),
                &signature[..10]
            );
        }
        slug
    });
    if !themes::valid_slug(&id) || matches!(id.as_str(), "paper" | "midnight") {
        return Err(Fault::bad(
            "Choose a lowercase unique --slug with at most 48 letters, digits and hyphens.",
        ));
    }
    let author = short(
        &fallback(header(&css, "Author"), "Unknown theme author"),
        30,
    );
    let license = header(&css, "License");
    let report = Report {
        source_theme: name.clone(),
        source_kind: if block { "block" } else { "classic" }.into(),
        slug: id.clone(),
        author: author.clone(),
        license: license.clone(),
        dry_run: opts.dry_run,
        ..inheritance
    };
    let mut state = Analyzer {
        src,
        report,
        assets: BTreeMap::new(),
        asset_bytes: 0,
        remaining: MAX_EXPANDED,
        visited: BTreeSet::new(),
        body: false,
        article: false,
        article_title: false,
        generated_body: None,
    };
    if license.is_empty() {
        state.limit("No License header: verify redistribution rights before sharing.")
    }
    state.check_dependencies()?;
    let layouts = state.layouts(block);
    let parts = if block {
        state.shared_parts(&layouts)
    } else {
        BTreeMap::new()
    };
    let choices = state.custom_templates(block)?;
    let mapped = state.style_tokens(opts)?;
    let inherited = if let Some(parent) = parent_css.as_deref() {
        state.css(parent, true)
    } else {
        String::new()
    };
    let local_css = inheritance::child_css(&css, &mut state.report)?;
    let child = state.css(&local_css, false);
    let stylesheet = if inherited.is_empty() {
        child
    } else {
        format!("{inherited}\n{child}")
    };
    let notice = state
        .src
        .notices(&css, parent_css.as_deref(), &opts.variations)?;
    let mut spec = json!({
        "apiVersion":1,"hierarchy":"wordpress","slug":id,"name":format!("{} · Rust",short(&name,22)),"author":author,
        "description":format!("Imported {} theme. Review the conversion report before activation.",state.report.source_kind),
        "version":short(&fallback(header(&css,"Version"),"1.0.0"),20),
        "templates":layouts,"style":format!("/* WordPress-Rust conversion: {id} */\n{stylesheet}\n{mapped}"),"notice":notice
    });
    if !choices.is_empty() {
        spec["customTemplates"] = json!(choices);
    }
    if !parts.is_empty() {
        spec["parts"] = json!(parts);
    }
    if !state.assets.is_empty() {
        spec["assets"] = json!(state.assets)
    }
    let hook = "ctx.root.dataset.convertedTheme = ctx.theme;";
    let declaration = serde_json::to_string_pretty(&spec).map_err(Fault::internal)?;
    let source = if opts.javascript {
        format!(
            "/** @type {{WprTheme}} */\nexport const theme = {declaration};\n/** @param {{WprContext}} ctx */\nexport function mount(ctx) {{\n    {hook}\n}}\n"
        )
    } else {
        format!(
            "export const theme = {declaration} satisfies WprTheme;\nexport function mount(ctx: WprContext): void {{\n    {hook}\n}}\n"
        )
    };
    spec["script"] = json!(format!("export function mount(ctx) {{\n    {hook}\n}}\n"));
    let package = serde_json::to_string_pretty(&spec).map_err(Fault::internal)?;
    if source.len() > 1_000_000 {
        state
            .report
            .fatal
            .insert("Generated source exceeds the local theme SDK limit.".into());
    }
    if let Err(e) = Package::parse(&package) {
        state.report.fatal.insert(e.2);
    }
    let mut report = state.report;
    report.partial = !report.excluded_templates.is_empty()
        || !report.excluded_custom_templates.is_empty()
        || !report.php_hooks.is_empty()
        || !report.unresolved_template_parts.is_empty()
        || !report.unsupported_blocks.is_empty()
        || !report.dynamic_php.is_empty()
        || !report.excluded_scripts.is_empty()
        || !report.limitations.is_empty();
    report.installable = report.fatal.is_empty();
    Ok(Conversion {
        report,
        package,
        source,
        notice,
        roots: std::iter::once(state.src.root)
            .chain(state.src.parent.map(|parent| parent.root))
            .collect(),
        js: opts.javascript,
    })
}
fn new_file(path: &Path, body: &str) -> Result<()> {
    crate::paths::write_new(path, body.as_bytes())
}
impl Conversion {
    pub fn write(&self, target: &Path, allow_partial: bool) -> Result<()> {
        if self.report.dry_run {
            return Err(Fault::bad("Dry runs cannot create files."));
        }
        if !self.report.installable {
            return Err(Fault::bad(
                "The index or a mandatory contract requirement could not be converted.",
            ));
        }
        if self.report.partial && !allow_partial {
            return Err(Fault::bad(
                "Incomplete conversion. Review the report, then use --allow-partial only if appropriate.",
            ));
        }
        let target = std::path::absolute(target)?;
        let parent = ordinary(
            target
                .parent()
                .ok_or_else(|| Fault::bad("Expected a new output directory."))?,
        )?;
        if self.roots.iter().any(|root| parent.starts_with(root)) {
            return Err(Fault::conflict(
                "Use a new directory outside both theme roots.",
            ));
        }
        let out = crate::paths::output_dir(&target)?;
        if self.roots.iter().any(|root| out.starts_with(root)) {
            return Err(Fault::bad("Unsafe destination."));
        }
        let id = &self.report.slug;
        new_file(&out.join("NOTICE.txt"), &self.notice)?;
        new_file(
            &out.join("conversion-report.json"),
            &serde_json::to_string_pretty(&self.report).map_err(Fault::internal)?,
        )?;
        new_file(
            &out.join(format!("{id}.{}", if self.js { "js" } else { "ts" })),
            &self.source,
        )?;
        new_file(&out.join(format!("{id}.wpr.json")), &self.package)?;
        Ok(())
    }
}
pub fn command(args: &[String]) -> Result<()> {
    let usage = "theme convert SOURCE [NEW_DIRECTORY] [--parent DIR] [--variation NAME] [--dry-run] [--allow-partial] [--slug NAME] [--js]";
    let mut iter = args.iter();
    let input = iter.next().ok_or_else(|| Fault::bad(usage))?;
    let mut output = None;
    let mut opts = Options::default();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--dry-run" => opts.dry_run = true,
            "--allow-partial" => opts.allow_partial = true,
            "--js" => opts.javascript = true,
            "--parent" if opts.parent.is_none() => {
                opts.parent = Some(PathBuf::from(iter.next().ok_or_else(|| Fault::bad(usage))?))
            }
            "--variation" => opts
                .variations
                .push(iter.next().ok_or_else(|| Fault::bad(usage))?.clone()),
            "--slug" => {
                opts.requested_slug = Some(iter.next().ok_or_else(|| Fault::bad(usage))?.clone())
            }
            name if !name.starts_with('-') && output.is_none() => output = Some(Path::new(name)),
            _ => return Err(Fault::bad(usage)),
        }
    }
    let conversion = analyze(Path::new(input), &opts)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&conversion.report).map_err(Fault::internal)?
    );
    if !opts.dry_run {
        conversion.write(output.ok_or_else(|| Fault::bad(usage))?, opts.allow_partial)?
    }
    Ok(())
}
