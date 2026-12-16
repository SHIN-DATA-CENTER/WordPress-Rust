//! Template selections from post metadata are opaque IDs, never paths.
//! Even a classic "page-templates/wide.php" is looked up only in the active,
//! already validated JSON package. Switching themes must not erase the ID.
use super::{Active, clean_layout};
use crate::error::{Fault, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const MAX: usize = 32;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Assignment {
    pub name: String,
    pub title: String,
    pub post_types: Vec<String>,
    pub layout: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_title: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<super::generated::Body>,
}

fn segment(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|v| v.is_ascii_lowercase() || v.is_ascii_digit() || v == b'_' || v == b'-')
}

pub(crate) fn valid_name(s: &str) -> bool {
    if s.is_empty() || s.len() > 100 || s == "default" {
        return false;
    }
    if let Some(classic) = s.strip_suffix(".php") {
        let mut segments = classic.split('/');
        return segments.clone().count() <= 2 && segments.all(segment);
    }
    // Existing packages may have a separate per-page choice called
    // privacy-policy. Its metadata namespace is distinct from the global view.
    s == "privacy-policy"
        || segment(s) && !crate::layouts::template_views().any(|(file, key)| s == file || s == key)
}

impl Assignment {
    pub(crate) fn validate(&mut self) -> Result<()> {
        if let Some(mode) = &self.body {
            if self.post_types != ["page"] {
                return Err(Fault::bad(
                    "Generated content is restricted to page templates.",
                ));
            }
            mode.validate()?;
        }
        let registered_404 =
            self.name == "404" && matches!(self.body, Some(super::generated::Body::MissingPage {}));
        if !(valid_name(&self.name) || registered_404)
            || self.title.trim().is_empty()
            || self.title.len() > 200
            || self.title.chars().any(char::is_control)
            || self.post_types.is_empty()
            || self.post_types.len() > 16
            || self.post_types.iter().enumerate().any(|(i, t)| {
                t.len() > 20
                    || !segment(t)
                    || t.starts_with("wp_")
                    || matches!(t.as_str(), "attachment" | "revision" | "nav_menu_item")
                    || self.post_types[..i].contains(t)
            })
        {
            return Err(Fault::bad(
                "Invalid assigned template name, title or post type list.",
            ));
        }
        self.layout = clean_layout(&self.layout)?;
        Ok(())
    }
}
pub(super) fn prepare(items: &mut [Assignment]) -> Result<()> {
    if items.len() > MAX {
        return Err(Fault::bad("Too many assigned templates."));
    }
    for i in 0..items.len() {
        items[i].validate()?;
        if items[..i].iter().any(|other| other.name == items[i].name) {
            return Err(Fault::bad("Repeated assigned template."));
        }
    }
    Ok(())
}

impl Active {
    fn assignments<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Assignment> + 'a {
        self.source
            .iter()
            .flat_map(|p| &p.custom_templates)
            .filter(move |t| t.post_types.iter().any(|allowed| allowed == kind))
    }
    pub(crate) fn assignment<'a>(&'a self, kind: &'a str, name: &str) -> Option<&'a Assignment> {
        self.assignments(kind).find(|t| t.name == name)
    }
    pub(crate) fn choices(&self, kind: &str) -> Value {
        Value::Array(
            self.assignments(kind)
                .map(|t| {
                    let mut info = json!({"name":t.name,"title":t.title});
                    if t.body.is_some() {
                        info["generated"] = json!(true);
                    }
                    info
                })
                .collect(),
        )
    }
}
