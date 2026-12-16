//! Versioned, prebuilt browser themes. No JavaScript, PHP, build script or archive
//! is executed or extracted by this server. Installation is a local CLI action.
pub(crate) mod archive;
pub(crate) mod assigned;
pub(crate) mod generated;
mod history;
pub(crate) mod images;
pub(crate) mod listing;
pub(crate) mod portable;
mod review;
pub(crate) use history::{checked_rollback, history};
pub(crate) mod starters;
use crate::{
    auth,
    data::esc,
    db,
    error::{Fault, Result},
    web::{Ctx, content},
};
use axum::response::Response;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{Datelike, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    io::Read,
    path::Path,
};

const LIMIT: u64 = 1024 * 1024;
const KEY: &str = "wpr_theme:";
const SLOTS: &[&str] = &[
    "header",
    "footer",
    "content",
    "navigation",
    "searchForm",
    "sidebar",
    "loginOut",
    "privacyPolicyLink",
    "siteLink",
    "siteLogo",
    "siteLogoImage",
    "siteTitle",
    "siteDescription",
    "pageTitle",
    "year",
];
const BUILTINS: &[(&str, &str)] = &[("paper", "Paper"), ("midnight", "Midnight")];

#[derive(Debug, Deserialize, Serialize)]
enum Hierarchy {
    #[serde(rename = "wordpress")]
    Wordpress,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Package {
    api_version: u8,
    pub slug: String,
    pub name: String,
    pub version: String,
    author: String,
    description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hierarchy: Option<Hierarchy>,
    templates: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    custom_templates: Vec<assigned::Assignment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    patterns: Vec<starters::Starter>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    parts: BTreeMap<String, String>,
    style: String,
    script: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    assets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    notice: String,
}
pub struct Active {
    pub slug: String,
    source: Option<Package>,
    revision: String,
}
pub struct Fragments<'a> {
    pub article: Option<&'a crate::posts::Post>,
    pub preview: bool,
    pub header: &'a str,
    pub content: &'a str,
    pub footer: &'a str,
    pub navigation: &'a str,
    pub search_form: &'a str,
    pub account_link: &'a str,
    pub policy_link: &'a str,
    pub site_link: &'a str,
    pub site_logo: &'a str,
    pub site_logo_image: &'a str,
    pub site_title: &'a str,
    pub description: &'a str,
    pub title: &'a str,
}
pub struct Render {
    pub head: String,
    pub body_attributes: String,
    pub layout: String,
}
pub(crate) fn valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.as_bytes()[0].is_ascii_lowercase()
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn builtin(s: &str) -> bool {
    BUILTINS.iter().any(|(id, _)| s == *id)
}
fn expand(input: &str, part: bool, mut replace: impl FnMut(&str) -> String) -> Result<String> {
    let mut out = String::new();
    let mut remainder = input;
    let mut content_count = 0;
    let mut sidebar_seen = false;
    let mut titles = [false; 2];
    let mut description = false;
    let mut pager = false;
    let mut count = false;
    let mut slot_count = 0;
    while let Some((left, rest)) = remainder.split_once("{{") {
        let (key, right) = rest
            .split_once("}}")
            .ok_or_else(|| Fault::bad("Unclosed theme slot."))?;
        let known = if let Some(title) = archive::parse(key) {
            let index = usize::from(title.target == archive::Target::Search);
            if part || std::mem::replace(&mut titles[index], true) {
                return Err(Fault::bad(
                    "Only one title per archive or search context in a complete layout.",
                ));
            }
            true
        } else if listing::parse(key).is_some() {
            if part || std::mem::replace(&mut pager, true) {
                return Err(Fault::bad(
                    "Use at most one pagination control per complete layout.",
                ));
            }
            true
        } else if matches!(key, "queryTotal" | "queryRange") {
            if part || std::mem::replace(&mut count, true) {
                return Err(Fault::bad(
                    "Use a single total or range per complete layout.",
                ));
            }
            true
        } else if key == "archiveDescription" {
            if part || std::mem::replace(&mut description, true) {
                return Err(Fault::bad(
                    "Use the archive description once in a complete layout.",
                ));
            }
            true
        } else {
            SLOTS.contains(&key)
        };
        if left.contains("}}") || !known || left.rfind('<') > left.rfind('>') {
            return Err(Fault::bad("Unknown slot or slot inside an HTML tag."));
        }
        if key == "sidebar" {
            if part || sidebar_seen {
                return Err(Fault::bad(
                    "Use {{sidebar}} at most once in a complete layout, not a header or footer part.",
                ));
            }
            sidebar_seen = true;
        }
        content_count += usize::from(key == "content");
        slot_count += 1;
        if slot_count > 48 {
            return Err(Fault::bad("Too many template slots."));
        }
        out.push_str(left);
        let value = replace(key);
        if out.len().saturating_add(value.len()) > 24 * 1024 * 1024 {
            return Err(Fault::bad("Expanded layout too large."));
        }
        out.push_str(&value);
        remainder = right;
    }
    if part && content_count != 0 {
        return Err(Fault::bad("Template parts must not contain {{content}}."));
    }
    if !part && content_count != 1 || remainder.contains("}}") {
        return Err(Fault::bad(
            "A template must include exactly one {{content}} slot.",
        ));
    }
    out.push_str(remainder);
    Ok(out)
}
pub(crate) fn clean_layout(input: &str) -> Result<String> {
    clean_template(input, false)
}
pub(crate) fn clean_template(input: &str, part: bool) -> Result<String> {
    if input.len() > 64 * 1024 || input.contains('\0') {
        return Err(Fault::bad("Invalid template length."));
    }
    expand(input, part, |_| String::new())?;
    let lower = input.to_ascii_lowercase();
    for banned in [
        "<script", "<style", "<link", "<iframe", "<html", "<body", "<form", "<base", "<object",
        "<embed", "<svg", "<img", "<?",
    ] {
        if lower.contains(banned) {
            return Err(Fault::bad("Templates may contain only structural HTML."));
        }
    }
    let tags = [
        "main", "header", "nav", "footer", "aside", "section", "article", "div", "span", "p", "h1",
        "h2", "h3", "h4", "h5", "h6", "em", "strong", "small", "hr", "br", "ol", "ul", "li", "b",
        "i", "time", "address",
    ];
    let clean = ammonia::Builder::new()
        .tags(tags.into_iter().collect())
        .generic_attributes(HashSet::from(["class", "role", "id", "aria-label"]))
        .clean(input)
        .to_string();
    expand(&clean, part, |_| String::new())?;
    Ok(clean)
}
/// Package parts are leaves. They cannot refer to one another or to a
/// previous revision; otherwise replacing a part would be ambiguous.
pub(crate) fn clean_package_part(input: &str) -> Result<String> {
    let clean = clean_template(input, true)?;
    if clean.contains("{{header}}")
        || clean.contains("{{footer}}")
        || clean.contains("<main")
        || crate::data::plain_html(&clean).trim().is_empty()
    {
        return Err(Fault::bad(
            "Provide visible part markup or a site slot, without a main region or other template parts.",
        ));
    }
    Ok(clean)
}
pub(crate) fn asset_mime(name: &str, bytes: &[u8]) -> Result<&'static str> {
    let (stem, ext) = name
        .rsplit_once('.')
        .ok_or_else(|| Fault::bad("Invalid asset filename."))?;
    if !valid_slug(stem) || bytes.len() > 480 * 1024 {
        return Err(Fault::bad("Invalid asset name or size."));
    }
    match ext {
        "woff2" if bytes.starts_with(b"wOF2") => Ok("font/woff2"),
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Ok("image/png"),
        "jpg" | "jpeg" if bytes.starts_with(b"\xff\xd8\xff") => Ok("image/jpeg"),
        "webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => {
            Ok("image/webp")
        }
        _ => Err(Fault::bad("Unsupported theme asset or invalid type.")),
    }
}
impl Package {
    pub fn parse(raw: &str) -> Result<Self> {
        if raw.len() as u64 > LIMIT {
            return Err(Fault::bad("Theme exceeds 1 MiB."));
        }
        let mut p: Self =
            serde_json::from_str(raw).map_err(|_| Fault::bad("Malformed v1 theme package."))?;
        if p.api_version != 1 || !valid_slug(&p.slug) || builtin(&p.slug) {
            return Err(Fault::bad("Unsupported API, slug or reserved theme name."));
        }
        for (s, limit) in [
            (&p.name, 100),
            (&p.author, 100),
            (&p.version, 40),
            (&p.description, 500),
        ] {
            if s.trim().is_empty() || s.len() > limit || s.chars().any(char::is_control) {
                return Err(Fault::bad("Invalid theme metadata."));
            }
        }
        if !p.templates.contains_key("index")
            || p.templates
                .keys()
                .any(|v| !crate::layouts::template_views().any(|(_, key)| key == v))
        {
            return Err(Fault::bad("Provide an index template and supported views."));
        }
        assigned::prepare(&mut p.custom_templates)?;
        if !p.patterns.is_empty() && p.slug == "core" {
            return Err(Fault::bad("The core pattern namespace is reserved."));
        }
        starters::validate(&p.patterns)?;
        for layout in p.templates.values_mut() {
            *layout = clean_layout(layout)?
        }
        for (area, part) in &mut p.parts {
            if !matches!(area.as_str(), "header" | "footer") {
                return Err(Fault::bad("Package parts must be named header or footer."));
            }
            *part = clean_package_part(part)?;
        }
        if p.style.is_empty()
            || p.script.is_empty()
            || p.style.len() > 256 * 1024
            || p.script.len() > 512 * 1024
            || p.style.contains('\0')
            || p.script.contains('\0')
        {
            return Err(Fault::bad("Invalid theme assets."));
        }
        if p.assets.len() > 32 || p.notice.len() > 128 * 1024 {
            return Err(Fault::bad(
                "Theme contains too many assets or oversized notices.",
            ));
        }
        for (name, encoded) in &p.assets {
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|_| Fault::bad("Invalid base64 asset."))?;
            asset_mime(name, &bytes)?;
        }
        Ok(p)
    }
    pub fn from_file(input: &Path) -> Result<Self> {
        let file = std::fs::File::open(input)?;
        if !file.metadata()?.is_file() {
            return Err(Fault::bad("Expected one regular .wpr.json file."));
        }
        let mut raw = String::new();
        file.take(LIMIT + 1).read_to_string(&mut raw)?;
        Self::parse(&raw)
    }
    pub fn install(&self, db: &Connection, replace: bool) -> Result<String> {
        self.install_checked(db, replace, None)
    }
    fn install_checked(
        &self,
        db: &Connection,
        replace: bool,
        expected: Option<&str>,
    ) -> Result<String> {
        let raw = self.encoded()?;
        let revision = auth::digest(&raw);
        review::check(expected, &revision)?;
        db::atomic(db, || {
            let key = format!("{KEY}{}", self.slug);
            let previous = db::opt(db, &key, "")?;
            if !previous.is_empty() {
                if !replace {
                    return Err(Fault::conflict(
                        "Theme already installed. Use --replace explicitly.",
                    ));
                }
                // Reinstalling an identical build must not evict the only recovery slot.
                if raw == previous {
                    return Ok(revision);
                }
                db::set(db, &format!("wpr_theme_backup:{}", self.slug), &previous)?;
            }
            db::set(db, &key, &raw)?;
            Ok(revision)
        })
    }
}
pub fn rollback(db: &Connection, slug: &str) -> Result<()> {
    history::swap(db, slug, None)
}
fn load(db: &Connection, slug: &str) -> Result<Active> {
    if !valid_slug(slug) {
        return Err(Fault::bad("Invalid theme identifier."));
    }
    if builtin(slug) {
        return Ok(Active {
            slug: slug.into(),
            source: None,
            revision: String::new(),
        });
    }
    let raw = db::opt(db, &format!("{KEY}{slug}"), "")?;
    if raw.is_empty() {
        return Err(Fault::not_found());
    }
    let p = Package::parse(&raw)?;
    if p.slug != slug {
        return Err(Fault::bad("Theme identity mismatch."));
    }
    Ok(Active {
        slug: slug.into(),
        source: Some(p),
        revision: auth::digest(&raw),
    })
}
pub fn active(db: &Connection) -> Result<Active> {
    let selected = db::opt(db, "stylesheet", "paper")?;
    load(db, &selected).or_else(|_| load(db, "paper"))
}
/// Caller owns the settings transaction. Validate before changing the active pointer.
pub fn activate(db: &Connection, slug: &str) -> Result<()> {
    activate_checked(db, slug, None)
}
pub(crate) fn activate_checked(db: &Connection, slug: &str, expected: Option<&str>) -> Result<()> {
    let theme = load(db, slug)?;
    review::check(expected, &theme.revision)?;
    db::set(db, "stylesheet", &theme.slug)
}
pub fn catalog(db: &Connection) -> Result<Vec<Value>> {
    catalog_for(db, false)
}
pub(crate) fn catalog_for(db: &Connection, only_active: bool) -> Result<Vec<Value>> {
    let selected = active(db)?;
    let active = selected.slug;
    let item = |slug: &str, name: &str, version: &str, author: &str, desc: &str, native: bool| {
        json!({
            "stylesheet":slug,"template":slug,"name":{"raw":name,"rendered":esc(name)},
            "version":version,"status":if slug==active{"active"}else{"inactive"},
            "description":{"raw":desc,"rendered":esc(desc)},"author":{"raw":author,"rendered":esc(author)},
            "textdomain":slug,"is_block_theme":false,"wpr_api_version":1,"wpr_builtin":native
        })
    };
    let mut all = BUILTINS
        .iter()
        .map(|(id, label)| {
            item(
                id,
                label,
                env!("CARGO_PKG_VERSION"),
                "WordPress-Rust",
                "Built-in fall-back theme.",
                true,
            )
        })
        .collect::<Vec<_>>();
    if only_active {
        if let Some(p) = selected.source {
            let mut meta = item(
                &active,
                &p.name,
                &p.version,
                &p.author,
                &p.description,
                false,
            );
            meta["wpr_revision"] = json!(selected.revision);
            return Ok(vec![meta]);
        }
        all.retain(|it| it["status"] == "active");
        return Ok(all);
    }
    let mut q=db.prepare("SELECT option_name FROM wp_options WHERE option_name GLOB 'wpr_theme:*' ORDER BY option_name")?;
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        let name = row.get::<_, String>(0)?;
        if let Some(slug) = name.strip_prefix(KEY)
            && let Ok(t) = load(db, slug)
            && let Some(p) = t.source
        {
            let mut meta = item(slug, &p.name, &p.version, &p.author, &p.description, false);
            meta["wpr_revision"] = json!(t.revision);
            all.push(meta);
        }
    }
    Ok(all)
}
impl Active {
    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }
    pub(crate) fn starters(&self) -> &[starters::Starter] {
        self.source.as_ref().map_or(&[], |p| p.patterns.as_slice())
    }
    pub(crate) fn wordpress_hierarchy(&self) -> bool {
        self.source.as_ref().is_none_or(|p| p.hierarchy.is_some())
    }

    // Older v1 browser modules were only given the original view names.
    fn browser_view<'a>(&self, route: &'a str) -> &'a str {
        match route {
            "front-static" | "front-privacy" if self.wordpress_hierarchy() => "front",
            "front-static" | "front-privacy" => "page",
            "privacyPolicy" if self.exact("privacyPolicy").is_none() => "page",
            "category" | "tag" | "taxonomy" | "author" | "date" | "home"
                if !self.wordpress_hierarchy() =>
            {
                "archive"
            }
            _ => route,
        }
    }

    pub(crate) fn exact(&self, view: &str) -> Option<&str> {
        match view {
            "header" | "footer" => self
                .source
                .as_ref()
                .and_then(|src| src.parts.get(view).map(String::as_str))
                .or(Some(if view == "header" {
                    "{{header}}"
                } else {
                    "{{footer}}"
                })),
            _ => self
                .source
                .as_ref()
                .and_then(|src| src.templates.get(view).map(String::as_str))
                .or_else(|| {
                    (view == "index")
                        .then_some(r#"{{header}}<div class="wpr-site-frame"><main id="content">{{content}}</main>{{sidebar}}</div>{{footer}}"#)
                }),
        }
    }
    pub fn render(&self, c: &Ctx, view: &str, f: Fragments<'_>) -> Result<Render> {
        self.render_query(c, view, f, None)
    }
    pub(crate) fn render_query(
        &self,
        c: &Ctx,
        view: &str,
        f: Fragments<'_>,
        heading: Option<&archive::Heading>,
    ) -> Result<Render> {
        let choice = f
            .article
            .and_then(|page| self.assignment(&page.kind, &page.template));
        let (template, selected) = crate::layouts::resolve_assigned(
            c.db,
            self,
            view,
            choice.map(|item| item.layout.as_str()),
        )?;
        let body = choice
            .filter(|_| selected)
            .and_then(|item| item.body.as_ref());
        let generated = body
            .zip(f.article)
            .map(|(mode, article)| mode.render(c, article))
            .transpose()?;
        // Do not load or render pattern content in layouts without this slot.
        let sidebar = if template.contains("{{sidebar}}") {
            crate::blocks::sidebar(c)?
        } else {
            String::new()
        };
        let native_footer =
            if !f.policy_link.is_empty() && template.contains("{{privacyPolicyLink}}") {
                f.footer.replacen(f.policy_link, "", 1)
            } else {
                f.footer.to_owned()
            };
        let pager = match (heading, listing::slot(&template)) {
            (Some(h), Some(control)) => h.listing.navigation(control)?,
            _ => String::new(),
        };
        let fill = |key: &str| match key {
            _ if listing::parse(key).is_some() => pager.clone(),
            "header" => f.header.into(),
            "navigation" => f.navigation.into(),
            "searchForm" => f.search_form.into(),
            "sidebar" => sidebar.clone(),
            "loginOut" => f.account_link.into(),
            "privacyPolicyLink" => f.policy_link.into(),
            "content" => {
                if let Some(query) = heading {
                    query.content(&template, f.content)
                } else {
                    generated.as_deref().unwrap_or(f.content).into()
                }
            }
            // A converted 404 can already have a search inside its main
            // region. Do not add the same form in the native fallback footer.
            "footer"
                if (view == "notFound"
                    || matches!(body, Some(generated::Body::MissingPage {})))
                    && template.contains("{{searchForm}}") =>
            {
                native_footer.replacen(f.search_form, "", 1)
            }
            "footer" => native_footer.clone(),
            "siteLink" => f.site_link.into(),
            "siteLogo" => f.site_logo.into(),
            "siteLogoImage" => f.site_logo_image.into(),
            "siteTitle" => f.site_title.into(),
            "siteDescription" => f.description.into(),
            "pageTitle" => f.title.into(),
            "year" => Utc::now().year().to_string(),
            _ => heading.map_or_else(String::new, |query| query.render(key)),
        };
        let header = expand(&crate::layouts::resolve(c.db, self, "header")?, true, fill)?;
        let footer = expand(&crate::layouts::resolve(c.db, self, "footer")?, true, fill)?;
        let layout = expand(&template, false, |key| match key {
            "header" => header.clone(),
            "footer" => footer.clone(),
            _ => fill(key),
        })?;
        if self.source.is_none() {
            return Ok(Render {
                head: String::new(),
                body_attributes: String::new(),
                layout,
            });
        }
        let base = format!("{}/assets/themes/{}/{}", c.prefix, self.slug, self.revision);
        let mut head = format!(r#"<link rel="stylesheet" href="{base}/style.css">"#);
        if !f.preview {
            head.push_str(&format!(
                r#"<script type="module" src="{}/assets/theme-runtime.js"></script>"#,
                c.prefix
            ));
        }
        let mut body_attributes = format!(
            r#" data-theme="{}" data-theme-module="{base}/theme.js" data-view="{}" data-site-name="{}" data-base="{}""#,
            self.slug,
            esc(self.browser_view(view)),
            f.site_title,
            esc(&c.base)
        );
        if let Some(item) = choice.filter(|_| selected) {
            body_attributes.push_str(&format!(r#" data-post-template="{}""#, esc(&item.name)));
            if item.hide_title {
                body_attributes.push_str(" data-hide-post-title");
            }
        }
        Ok(Render {
            head,
            body_attributes,
            layout,
        })
    }
}
pub fn asset(c: &Ctx, path: &str) -> Result<Response> {
    let parts = path.split('/').collect::<Vec<_>>();
    let [slug, digest, file] = parts.as_slice() else {
        return Err(Fault::not_found());
    };
    let active = active(c.db)?;
    if *slug != active.slug || *digest != active.revision {
        return Err(Fault::not_found());
    }
    let pkg = active.source.ok_or_else(Fault::not_found)?;
    match *file {
        "style.css" => Ok(content("text/css; charset=utf-8", pkg.style)),
        "theme.js" => Ok(content("text/javascript; charset=utf-8", pkg.script)),
        _ => {
            let encoded = pkg.assets.get(*file).ok_or_else(Fault::not_found)?;
            let bytes = STANDARD.decode(encoded).map_err(Fault::internal)?;
            Ok(content(asset_mime(file, &bytes)?, bytes))
        }
    }
}
pub fn command(db: &Connection, args: &[String]) -> Result<()> {
    match args {
        [op, slug, root, flags @ ..] if op == "images" => {
            let plan = images::command(db, slug, root, flags)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&plan).map_err(Fault::internal)?
            );
        }
        [op] if op == "list" => {
            for theme in catalog(db)? {
                println!(
                    "{}\t{}\t{}",
                    theme["stylesheet"].as_str().unwrap_or(""),
                    theme["version"].as_str().unwrap_or(""),
                    theme["status"].as_str().unwrap_or("")
                )
            }
        }
        [op, file, flags @ ..] if op == "install" => {
            let (replace, expected) = review::flags(flags, true)?;
            let p = if expected.is_some() {
                Package::from_review_file(Path::new(file))?
            } else {
                Package::from_file(Path::new(file))?
            };
            let digest = p.install_checked(db, replace, expected)?;
            println!("Installed {} {} ({digest})", p.slug, p.version);
        }
        [op, slug, flags @ ..] if op == "activate" => {
            let (_, expected) = review::flags(flags, false)?;
            db::atomic(db, || activate_checked(db, slug, expected))?;
            println!("Active theme: {slug}");
        }
        [op, slug] if op == "history" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&history(db, slug)?).map_err(Fault::internal)?
            );
        }
        [op, slug, expect, current, restore, previous]
            if op == "rollback"
                && expect == "--expect-revision"
                && restore == "--restore-revision" =>
        {
            history::swap(
                db,
                slug,
                Some(history::Check {
                    current,
                    restore: previous,
                    active: None,
                }),
            )?;
            println!("Restored verified {slug} package.");
        }
        [op, slug] if op == "rollback" => {
            rollback(db, slug)?;
            println!("Restored previous {slug} package.")
        }
        _ => {
            return Err(Fault::bad(
                "theme list | check FILE | review FILE | install FILE [--replace] [--expect-revision SHA256] | activate SLUG [--expect-revision SHA256] | history SLUG | rollback SLUG [--expect-revision SHA256 --restore-revision SHA256]",
            ));
        }
    }
    Ok(())
}
