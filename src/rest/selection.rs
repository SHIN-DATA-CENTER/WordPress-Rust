//! Keep linked resources in embed context and support named link relations.
use crate::{data::Data, error::Result};
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Selection {
    brief: bool,
    relations: Option<Vec<String>>,
    fields: Vec<String>,
}
impl Selection {
    pub(crate) fn full(embed: bool) -> Self {
        Self {
            relations: embed.then(Vec::new),
            ..Self::default()
        }
    }
    pub(crate) fn brief() -> Self {
        Self {
            brief: true,
            ..Self::default()
        }
    }
    pub(crate) fn from_query(q: &Data) -> Result<Self> {
        let mut relations = None;
        if q.has("_embed") {
            let mut requested = q.list("_embed")?;
            if requested.len() == 1 && matches!(requested[0].as_str(), "1" | "true" | "0" | "") {
                requested.clear()
            }
            relations = Some(requested);
        }
        Ok(Self {
            brief: q.text("context", "view") == "embed",
            relations,
            fields: q.list("_fields")?,
        })
    }
    pub(crate) fn field(&self, key: &str) -> bool {
        if self.brief && !allowed("post", key) {
            return false;
        }
        self.fields.is_empty()
            || self
                .fields
                .iter()
                .any(|field| field.split('.').next() == Some(key))
    }
    pub(crate) fn relation(&self, rel: &str) -> bool {
        if !self.field("_embedded") {
            return false;
        }
        self.relations.as_ref().is_some_and(|requested| {
            requested.is_empty()
                || requested.iter().any(|v| {
                    v == rel
                        || rel.strip_prefix("wp:").is_some_and(|short| {
                            v.strip_prefix("https://api.w.org/") == Some(short)
                        })
                })
        })
    }
    pub(crate) fn finish(&self, value: Value) -> Value {
        if self.brief {
            embedded("post", value)
        } else {
            value
        }
    }
}
fn allowed(kind: &str, key: &str) -> bool {
    matches!(key, "id" | "link" | "_links" | "_embedded")
        || match kind {
            "user" => matches!(key, "name" | "url" | "description" | "slug" | "avatar_urls"),
            "term" => matches!(key, "name" | "slug" | "taxonomy"),
            "comment" => matches!(
                key,
                "author"
                    | "author_name"
                    | "author_url"
                    | "content"
                    | "date"
                    | "parent"
                    | "type"
                    | "author_avatar_urls"
            ),
            "post" => matches!(
                key,
                "date"
                    | "slug"
                    | "type"
                    | "title"
                    | "author"
                    | "excerpt"
                    | "featured_media"
                    | "alt_text"
                    | "caption"
                    | "media_type"
                    | "mime_type"
                    | "media_details"
                    | "source_url"
            ),
            _ => false,
        }
}
pub(crate) fn embedded(kind: &str, mut value: Value) -> Value {
    if let Some(obj) = value.as_object_mut() {
        obj.retain(|key, _| allowed(kind, key));
    }
    value
}
pub(crate) fn contextual(q: &Data, kind: &str, value: Value) -> Value {
    if q.text("context", "view") == "embed" {
        embedded(kind, value)
    } else {
        value
    }
}
