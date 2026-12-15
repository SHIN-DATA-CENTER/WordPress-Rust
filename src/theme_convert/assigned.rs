//! Convert registered single-content layouts, not arbitrary theme files.
//! Registration is metadata only. All source is read via Source's inventory.
use super::{Analyzer, BTreeSet, Fault, Result, Source, Value, header};
use crate::themes::assigned::{self, Assignment};

/// A standalone, non-inheriting date/title list can be represented exactly
/// at the data level. Never reinterpret an arbitrary loop as all recent posts.
pub(super) fn recent(
    query: &Value,
    inner: &[super::Block],
) -> Option<crate::themes::generated::Body> {
    use super::Block;
    use crate::themes::generated::Body;
    let mut expected = serde_json::json!({"perPage":0,"pages":0,"offset":0,"postType":"post","order":"desc","orderBy":"date","author":"","search":"","exclude":[],"sticky":"","inherit":false});
    let count = query.get("perPage")?.as_u64()?;
    if !(1..=20).contains(&count) {
        return None;
    }
    expected["perPage"] = Value::from(count);
    if &expected != query {
        return None;
    }
    fn inspect(items: &[Block], root: bool, slots: &mut [usize; 3]) -> bool {
        items.iter().all(|block| {
            let Block::Part { kind, inner, attrs } = block else {
                return true;
            };
            match kind.as_str() {
                "post-template" if root => {
                    slots[0] += 1;
                    inspect(inner, false, slots)
                }
                "columns" | "column" | "group" if !root => inspect(inner, false, slots),
                "post-title" if !root && attrs["isLink"] == true && inner.is_empty() => {
                    slots[1] += 1;
                    true
                }
                "post-date" if !root && attrs.get("format").is_none() && inner.is_empty() => {
                    slots[2] += 1;
                    true
                }
                _ => false,
            }
        })
    }
    let mut slots = [0; 3];
    (inspect(inner, true, &mut slots) && slots == [1, 1, 1])
        .then_some(Body::RecentPosts { count: count as u8 })
}

struct Candidate {
    name: String,
    title: String,
    types: Vec<String>,
    file: String,
}

impl Source {
    fn block_registrations(&self) -> Result<Option<Value>> {
        if self.owns("theme.json") {
            let metadata = self.json_file("theme.json")?;
            if let Some(items) = metadata.get("customTemplates") {
                return Ok(Some(items.clone()));
            }
        }
        match &self.parent {
            Some(parent) => parent.block_registrations(),
            None => Ok(None),
        }
    }
}

impl Analyzer {
    fn block_candidates(&mut self) -> Result<Vec<Candidate>> {
        let Some(value) = self.src.block_registrations()? else {
            return Ok(Vec::new());
        };
        let Some(items) = value.as_array() else {
            self.limit(
                "theme.json customTemplates must be an array. No custom templates were converted.",
            );
            return Ok(Vec::new());
        };
        let mut list = Vec::new();
        for (i, item) in items.iter().take(assigned::MAX).enumerate() {
            let Some(name) = item["name"]
                .as_str()
                .filter(|s| !s.ends_with(".php") && (assigned::valid_name(s) || *s == "404"))
            else {
                self.report.excluded_custom_templates.insert(
                    format!("customTemplates[{i}]"),
                    "Invalid or reserved template name.".into(),
                );
                continue;
            };
            let types = match item.get("postTypes") {
                None => vec!["page".into()],
                Some(v) => serde_json::from_value(v.clone()).unwrap_or_default(),
            };
            let Some(file) = self.src.block_file(false, name) else {
                self.report.excluded_custom_templates.insert(
                    name.into(),
                    "The registered template has no local layout file.".into(),
                );
                continue;
            };
            list.push(Candidate {
                name: name.into(),
                title: item["title"].as_str().unwrap_or_default().to_owned(),
                file,
                types,
            });
        }
        if items.len() > assigned::MAX {
            self.limit("Only the first 32 custom template registrations were considered.");
        }
        Ok(list)
    }

    fn classic_candidates(&mut self) -> Vec<Candidate> {
        let mut list = Vec::new();
        let mut bytes = 0usize;
        let files = self
            .src
            .files
            .keys()
            .filter(|s| {
                s.ends_with(".php") && s.as_str() != "functions.php" && assigned::valid_name(s)
            })
            .cloned()
            .collect::<Vec<_>>();
        for file in files {
            let Ok(raw) = self.src.read(&file) else {
                self.limit(format!(
                    "{file}: could not inspect the classic template header."
                ));
                continue;
            };
            bytes += raw.len();
            if bytes > 4 * 1024 * 1024 || list.len() >= assigned::MAX {
                self.limit("Classic header inventory stopped at the 4 MiB or 32 template registration bound.");
                break;
            }
            let end = raw.floor_char_boundary(raw.len().min(8192));
            let start = &raw[..end];
            let title = header(start, "Template Name");
            if title.is_empty() {
                continue;
            }
            let declared = header(start, "Template Post Type");
            let types = if declared.is_empty() {
                vec!["page".into()]
            } else {
                declared.split(',').map(|s| s.trim().to_owned()).collect()
            };
            list.push(Candidate {
                name: file.clone(),
                title,
                types,
                file,
            });
        }
        list
    }

    fn assigned_layout(&mut self, item: Candidate, block: bool) -> Result<Assignment> {
        let not_found = block && item.name == "404";
        let layout = self.project_layout(&item.file, block, not_found)?;
        let body = if not_found && !self.body {
            Some(crate::themes::generated::Body::MissingPage {})
        } else {
            self.generated_body.take()
        };
        if body.is_some() {
            self.limit(format!("{}: a native generated page body replaces the stored article body. Inspect headings and styling; original page content is retained in the editor.",item.name));
        }
        if block && !self.article && body.is_none() {
            return Err(Fault::bad(
                "The custom template does not place the selected article's post-content first.",
            ));
        }
        let mut template = Assignment {
            name: item.name,
            title: item.title,
            post_types: item.types,
            hide_title: block && !self.article_title && !not_found,
            body,
            layout,
        };
        template.validate()?;
        Ok(template)
    }

    pub(super) fn custom_templates(&mut self, block: bool) -> Result<Vec<Assignment>> {
        let items = if block {
            self.block_candidates()?
        } else {
            self.classic_candidates()
        };
        let mut seen = BTreeSet::new();
        let mut choices = Vec::new();
        for item in items {
            let key = item.name.clone();
            let file = item.file.clone();
            if !seen.insert(key.clone()) {
                self.limit(format!(
                    "Duplicate registration for {key}; only the first was considered."
                ));
                continue;
            }
            match self.assigned_layout(item, block) {
                Ok(choice) => {
                    self.report.excluded_templates.remove(&file);
                    self.report.custom_templates.insert(key, file);
                    choices.push(choice);
                }
                Err(fault) => {
                    self.report.excluded_custom_templates.insert(key, fault.2);
                }
            }
        }
        Ok(choices)
    }
}
