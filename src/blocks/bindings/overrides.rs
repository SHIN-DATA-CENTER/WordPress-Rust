//! One scoped, read-only projection per synced-pattern reference.
//! Keep only attributes this renderer understands; never interpret
//! objects, block markup, HTML, URLs or shortcodes as executable code.
use serde_json::Value;
use std::collections::BTreeMap;

const SOURCE: &str = "core/pattern-overrides";
const SUPPORTED: &[&str] = &[
    "content",
    "text",
    "url",
    "linkTarget",
    "id",
    "alt",
    "title",
    "caption",
    "datetime",
];

#[derive(Default)]
pub(in crate::blocks) struct Overrides {
    pub(super) owner: i64,
    entries: BTreeMap<String, BTreeMap<&'static str, String>>,
}
impl Overrides {
    pub(in crate::blocks) fn read(owner: i64, reference: &Value) -> Self {
        let mut out = Self {
            owner,
            ..Self::default()
        };
        let modern = !reference["content"].is_null();
        let key = if modern { "content" } else { "overrides" };
        let Some(items) = reference[key].as_object() else {
            return out;
        };
        if items.len() > 128 {
            return out;
        }
        let mut budget = 256 * 1024usize;
        for (name, entry) in items {
            if name.is_empty() || name.len() > 256 {
                continue;
            }
            // Prior block migrations used 'overrides' (v1), then a
            // content[name].values envelope (v2). See wp-includes/blocks/block.php.
            let fields = if modern && entry["values"].is_object() {
                &entry["values"]
            } else {
                entry
            };
            let mut values = BTreeMap::new();
            for &key in SUPPORTED {
                let value = match &fields[key] {
                    Value::String(text) if text.len() <= 65536 => text.clone(),
                    Value::Number(n) if key == "id" && n.as_i64().is_some() => n.to_string(),
                    _ => continue,
                };
                let Some(left) = budget.checked_sub(value.len()) else {
                    return Self::default();
                };
                budget = left;
                values.insert(key, value);
            }
            if !values.is_empty() {
                out.entries.insert(name.clone(), values);
            }
        }
        out
    }

    pub(in crate::blocks) fn value<'a>(
        &'a self,
        attrs: &Value,
        attribute: &str,
    ) -> Option<&'a str> {
        let meta = &attrs["metadata"];
        let bindings = &meta["bindings"];
        let explicit = &bindings[attribute];
        let chosen = if explicit.is_null() {
            &bindings["__default"]
        } else {
            explicit
        };
        // In particular an explicit metadata binding remains authoritative
        // even if it is unknown, hidden or has no available value.
        if chosen["source"] != SOURCE {
            return None;
        }
        let name = meta["name"].as_str()?;
        self.entries.get(name)?.get(attribute).map(String::as_str)
    }
}
