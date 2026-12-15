//! Static block-theme folder and template-part resolution, matching
//! WP_Theme::get_block_template_folders in the pinned reference release.
use super::{Analyzer, BTreeMap, Fault, Result, Source, Value, slot, themes};

impl Source {
    pub(super) fn block_file(&self, part: bool, slug: &str) -> Option<String> {
        if slug.is_empty()
            || slug.len() > 120
            || !slug
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
        {
            return None;
        }
        let folder = match (self.legacy_folders, part) {
            (true, true) => "block-template-parts",
            (true, false) => "block-templates",
            (false, true) => "parts",
            (false, false) => "templates",
        };
        let file = format!("{folder}/{slug}.html");
        if self.owns(&file) {
            Some(file)
        } else {
            self.parent.as_deref()?.block_file(part, slug)
        }
    }
}

/// Keep the layout signal from a known group block without allowing input
/// styles through. Never rewrite text or markup belonging to a child.
pub(super) fn flex_group(raw: String) -> String {
    let trim = raw.trim_start();
    if let Some(rest) = trim.strip_prefix("<div class=\"") {
        format!("<div class=\"wpr-part-flex {rest}")
    } else if let Some(rest) = trim.strip_prefix("<div>") {
        format!("<div class=\"wpr-part-flex\">{rest}")
    } else {
        raw
    }
}

impl Analyzer {
    fn part_fragment(&mut self, file: &str, area: &str) -> Result<String> {
        // A query within a reusable area must not consume the outer layout's
        // one and only native content slot, even if part conversion fails.
        let original = std::mem::take(&mut self.body);
        let signal = (self.article, self.article_title);
        let parsed = self.pattern(file);
        (self.article, self.article_title) = signal;
        let used_content = std::mem::replace(&mut self.body, original);
        if used_content {
            return Err(Fault::bad(
                "A template part cannot consume the main content region.",
            ));
        }
        let source = parsed?;
        let fragment = themes::clean_package_part(&source)?;
        if source.trim() != fragment.trim() {
            self.limit(
                "Structural sanitization removed unsupported HTML, attributes or inline styles.",
            );
        }
        let wrapped = match area {
            "header" if !fragment.trim_start().starts_with("<header") => {
                format!(r#"<header class="mast wpr-theme-header">{fragment}</header>"#)
            }
            "footer" if !fragment.trim_start().starts_with("<footer") => {
                format!(r#"<footer class="foot wpr-theme-footer">{fragment}</footer>"#)
            }
            _ => return Ok(fragment),
        };
        themes::clean_package_part(&wrapped)
    }

    pub(super) fn part_reference(&mut self, slug: &str, attrs: &Value) -> String {
        if matches!(slug, "header" | "footer") {
            // Resolve shared parts once, after layouts. The live Site Editor
            // can override these without editing any package or view.
            return slot(slug);
        }
        let area = match attrs["area"].as_str() {
            Some(area @ ("header" | "footer")) => area,
            _ if slug.starts_with("header-") => "header",
            _ if slug.starts_with("footer-") => "footer",
            _ => "",
        };
        if let Some(file) = self.src.block_file(true, slug) {
            match self.part_fragment(&file, area) {
                Ok(html) => {
                    self.report.inline_template_parts.insert(file);
                    self.limit("Named nonstandard parts are inlined; the Site Editor's shared parts only override canonical header and footer slots.");
                    return html;
                }
                Err(err) => self.limit(format!("{file}: {}", err.2)),
            }
        }
        self.report
            .unresolved_template_parts
            .insert(format!("template-part:{}", super::short(slug, 120)));
        if !area.is_empty() {
            self.limit(format!(
                "Unavailable {area} variant uses the shared {area}."
            ));
            slot(area)
        } else if slug == "search-bar" {
            self.limit(
                "Unavailable search bar uses the native search form without sticky positioning.",
            );
            slot("searchForm")
        } else {
            self.report
                .unsupported_blocks
                .insert(format!("template-part:{}", super::short(slug, 120)));
            String::new()
        }
    }

    pub(super) fn shared_parts(
        &mut self,
        layouts: &BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        let mut parts = BTreeMap::new();
        for area in ["header", "footer"] {
            if let Some(file) = self.src.block_file(true, area) {
                match self.part_fragment(&file, area) {
                    Ok(html) => {
                        self.report.block_template_parts.insert(area.into(), file);
                        parts.insert(area.into(), html);
                        continue;
                    }
                    Err(err) => self.limit(format!("{file}: {}", err.2)),
                }
            } else if !layouts.values().any(|html| html.contains(&slot(area))) {
                continue;
            }
            self.report
                .unresolved_template_parts
                .insert(format!("template-part:{area}"));
            self.limit(format!(
                "Missing, empty or unsupported {area}: the native Rust {area} is used."
            ));
        }
        parts
    }
}
