//! Resolve a child and one explicitly supplied parent as data, without
//! following paths from a CSS header or evaluating either theme's hooks.
use super::{Options, Report, Source, header};
use crate::{
    error::{Fault, Result},
    paths,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{fmt::Write as _, path::Path};

#[derive(Debug, Serialize)]
pub struct ParentTheme {
    pub directory: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub license: String,
}
pub(super) struct Styles {
    pub data: Value,
    pub parent_fonts: bool,
}
fn overlay(target: &mut Value, source: Value) {
    match (target, source) {
        (Value::Object(dst), Value::Object(obj)) => {
            for (key, incoming) in obj {
                overlay(dst.entry(key).or_insert(Value::Null), incoming);
            }
        }
        (slot, replacement) => *slot = replacement,
    }
}

fn supported_variation(name: &str) -> bool {
    if name.len() > 100 {
        return false;
    }
    let leaf = if let Some((scope, leaf)) = name.split_once('/') {
        if !matches!(scope, "colors" | "typography") {
            return false;
        }
        leaf
    } else {
        name
    };
    !leaf.is_empty()
        && leaf
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
}

impl Source {
    pub(super) fn owns(&self, name: &str) -> bool {
        self.files
            .get(name)
            .is_some_and(|path| path.starts_with(&self.root))
    }
    pub(super) fn parent_overlay(
        &mut self,
        css: &str,
        path: Option<&Path>,
        report: &mut Report,
    ) -> Result<Option<String>> {
        let template = header(css, "Template");
        let Some(dir) = path else {
            if template.is_empty() {
                return Ok(None);
            }
            return Err(Fault::bad(
                "A child theme needs --parent DIR matching the Template header. No automatic parent search.",
            ));
        };
        if !paths::component(&template) || template.len() > 120 {
            return Err(Fault::bad(
                "Missing or invalid child theme Template header.",
            ));
        }
        let root = paths::ordinary(dir)?;
        if root.starts_with(&self.root)
            || self.root.starts_with(&root)
            || root.file_name().and_then(|v| v.to_str()) != Some(template.as_str())
        {
            return Err(Fault::bad(
                "Supply a separate parent directory matching the exact Template header.",
            ));
        }
        let parent = Source::new(&root)?;
        let style = parent.read("style.css")?;
        let name = header(&style, "Theme Name");
        if name.is_empty() || !header(&style, "Template").is_empty() {
            return Err(Fault::bad(
                "Expected one named standalone parent, not a nested child theme.",
            ));
        }
        let block = parent.block_file(false, "index").is_some();
        if !block && !parent.owns("index.php") {
            return Err(Fault::bad("Parent is missing an index template."));
        }
        if !block && self.block_file(false, "index").is_some() {
            return Err(Fault::bad(
                "Switching a classic parent to block templates needs manual migration.",
            ));
        }
        let license = header(&style, "License");
        if license.is_empty() {
            report.limitations.insert(
                "Parent has no License header; verify redistribution rights before sharing.".into(),
            );
        }
        report.parent_theme = Some(ParentTheme {
            directory: template,
            name,
            license,
            author: header(&style, "Author"),
            version: header(&style, "Version"),
        });
        for (name, path) in &parent.files {
            let is_template =
                name.ends_with(".php") && name != "functions.php" && !name.starts_with("inc/")
                    || name.ends_with(".html")
                        && [
                            "parts/",
                            "patterns/",
                            "templates/",
                            "block-template-parts/",
                            "block-templates/",
                        ]
                        .iter()
                        .any(|start| name.starts_with(start));
            // Child and parent can use different generations of folder
            // names. Compare active templates by logical slug, not only path.
            if let Some((dir, base)) = name
                .strip_suffix(".html")
                .and_then(|path| path.split_once('/'))
                && matches!(
                    dir,
                    "parts" | "templates" | "block-template-parts" | "block-templates"
                )
            {
                let part = matches!(dir, "parts" | "block-template-parts");
                if parent.block_file(part, base).as_deref() == Some(name) {
                    if let Some(replacement) = self.block_file(part, base) {
                        report.child_overrides.insert(replacement);
                        continue;
                    }
                    if self.owns(name) {
                        return Err(Fault::bad(
                            "An inactive child folder shadows a parent template. Remove mixed folder names in a separate source copy.",
                        ));
                    }
                }
            }
            if self.owns(name) {
                if is_template {
                    report.child_overrides.insert(name.clone());
                }
            } else {
                if is_template {
                    report.inherited_templates.insert(name.clone());
                }
                self.files.insert(name.clone(), path.to_owned());
            }
        }
        self.parent = Some(Box::new(parent));
        report.limitations.insert("Child review copy: child-first template lookup, parent then child CSS and supported theme.json settings. Both PHP function files and enqueue logic are excluded; verify ordering and overrides.".into());
        Ok(Some(style))
    }

    pub(super) fn json_file(&self, name: &str) -> Result<Value> {
        let data: Value = serde_json::from_str(&self.read(name)?)
            .map_err(|_| Fault::bad("Invalid theme settings JSON."))?;
        if !data.is_object() {
            return Err(Fault::bad("Theme settings must be JSON objects."));
        }
        Ok(data)
    }
    pub(super) fn style_layers(
        &self,
        opts: &Options,
        report: &mut Report,
    ) -> Result<Option<Styles>> {
        for path in self.files.keys() {
            if let Some(v) = path
                .strip_prefix("styles/")
                .and_then(|v| v.strip_suffix(".json"))
                && supported_variation(v)
            {
                report.available_variations.insert(v.to_owned());
            }
        }
        if opts.variations.len() > 4 {
            return Err(Fault::bad("Select up to four style variations."));
        }
        let mut styles = Styles {
            data: json!({}),
            parent_fonts: false,
        };
        let mut mapped = false;
        if let Some(parent) = &self.parent
            && parent.owns("theme.json")
        {
            styles.data = parent.json_file("theme.json")?;
            styles.parent_fonts = true;
            mapped = true;
        }
        if self.owns("theme.json") {
            let child = self.json_file("theme.json")?;
            if child.pointer("/settings/typography/fontFamilies").is_some() {
                styles.parent_fonts = false;
            }
            overlay(&mut styles.data, child);
            mapped = true;
        }
        for choice in &opts.variations {
            if !report.available_variations.contains(choice)
                || report.selected_variations.contains(choice)
            {
                return Err(Fault::bad(
                    "Choose distinct --variation names from available_variations in the dry run.",
                ));
            }
            let file = format!("styles/{choice}.json");
            let patch = self.json_file(&file)?;
            if patch.get("blockTypes").is_some()
                || !(patch["settings"].is_object() || patch["styles"].is_object())
            {
                return Err(Fault::bad(
                    "Only site-level settings and style variations are supported.",
                ));
            }
            if patch.pointer("/settings/typography/fontFamilies").is_some() {
                styles.parent_fonts = !self.owns(&file);
            }
            overlay(&mut styles.data, patch);
            mapped = true;
            report.selected_variations.push(choice.clone());
        }
        if !opts.variations.is_empty() {
            report.limitations.insert("Style choices are baked into this package, in argument order. Objects overlay recursively, lists replace earlier lists; only mapped layout, palette and typography tokens are used.".into());
        }
        Ok(mapped.then_some(styles))
    }
    pub(super) fn asset_file(&self, name: &str, parent: bool) -> Result<Vec<u8>> {
        let layer = if parent {
            self.parent
                .as_deref()
                .ok_or_else(|| Fault::bad("Parent asset is missing."))?
        } else {
            self
        };
        if !layer.owns(name) {
            return Err(Fault::bad(
                "Missing file in the originating stylesheet's theme.",
            ));
        }
        layer.bytes(name, 480 * 1024)
    }
    pub(super) fn notices(
        &self,
        css: &str,
        parent_css: Option<&str>,
        choices: &[String],
    ) -> Result<String> {
        let mut output = String::new();
        self.layer_notice(&mut output, css, "Converted from")?;
        if let (Some(parent), Some(style)) = (&self.parent, parent_css) {
            parent.layer_notice(&mut output, style, "Inherited from parent")?;
        }
        if !choices.is_empty() {
            writeln!(output, "Selected style variations: {}", choices.join(", ")).unwrap();
        }
        if output.len() > 128 * 1024 {
            return Err(Fault::bad(
                "Combined license materials exceed the theme package limit.",
            ));
        }
        Ok(output)
    }
    fn layer_notice(&self, notice: &mut String, css: &str, prefix: &str) -> Result<()> {
        writeln!(
            notice,
            "{prefix} {}\nAuthor: {}\nTheme URI: {}\nVersion: {}\nLicense: {}\nLicense URI: {}\n",
            header(css, "Theme Name"),
            header(css, "Author"),
            header(css, "Theme URI"),
            header(css, "Version"),
            header(css, "License"),
            header(css, "License URI")
        )
        .unwrap();
        if let Some((doc, _)) = css
            .trim_start()
            .strip_prefix("/*")
            .and_then(|s| s.split_once("*/"))
        {
            if doc.len() > 32 * 1024 {
                return Err(Fault::bad("Theme header exceeds the notice limit."));
            }
            writeln!(notice, "--- style.css header ---\n/*{doc}*/").unwrap();
        }
        for name in self.files.keys() {
            if !self.owns(name) || name.contains('/') {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let stem = lower
                .strip_suffix(".txt")
                .or_else(|| lower.strip_suffix(".md"))
                .unwrap_or(&lower);
            if !matches!(
                stem,
                "license" | "licence" | "copying" | "notice" | "copyright"
            ) && lower != "readme.txt"
            {
                continue;
            }
            let raw = self.read(name)?;
            if notice.len() + raw.len() > 126 * 1024 {
                return Err(Fault::bad(
                    "License materials exceed the package limit. Preserve them separately before porting.",
                ));
            }
            writeln!(notice, "--- {name} ---\n{raw}").unwrap();
        }
        Ok(())
    }
}

/// Older child themes often import the parent's stylesheet explicitly.
/// Recognize only one literal relative CSS import at the beginning of a line.
/// The validated parent layer is already emitted; never open an import URL.
pub(super) fn child_css(css: &str, report: &mut Report) -> Result<String> {
    let Some(parent) = &report.parent_theme else {
        return Ok(css.to_owned());
    };
    let directory = regex::escape(&parent.directory);
    let rule=regex::Regex::new(&format!(r#"(?im)^[ \t]*@import[ \t]+(?:url\([ \t]*['"]?\.\./{directory}/style\.css['"]?[ \t]*\)|"\.\./{directory}/style\.css"|'\.\./{directory}/style\.css')[ \t]*;"#)).map_err(Fault::internal)?;
    report.parent_style_imports = rule.find_iter(css).count();
    Ok(rule.replace_all(css, "").into_owned())
}
