//! Fixed native rendering for explicitly named, local dynamic blocks.
//! No callbacks, runtime scripts, HTML templates, query language or file paths.
use super::{Manifest, Map, Registry, id_ok, label, shortcode};
use crate::{
    error::{Fault, Result},
    posts::Post,
    web::Ctx,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Definition {
    title: String,
    post_type: String,
    template: String,
    #[serde(default)]
    attributes: Map<String, String>,
}
#[derive(Clone)]
pub(super) struct Compiled {
    kind: String,
    title: String,
    body: shortcode::Compiled,
    schema: Value,
}

fn component(s: &str) -> bool {
    id_ok(s, 64) && !s.contains('_') && !s.contains("--") && !s.ends_with('-')
}

impl Definition {
    pub(super) fn compile(&self, manifest: &Manifest, name: &str) -> Result<Compiled> {
        let Some((namespace, key)) = name.split_once('/') else {
            return Err(Fault::bad(
                "Use plugin-id/block-name for each extension block.",
            ));
        };
        if !label(&self.title)
            || namespace != manifest.id
            || !component(namespace)
            || !component(key)
            || matches!(
                namespace,
                "core" | "core-embed" | "wordpress" | "wpr" | "wp"
            )
        {
            return Err(Fault::bad(
                "Blocks require a non-reserved plugin namespace and a lowercase block slug.",
            ));
        }
        let body = shortcode::Definition {
            post_type: self.post_type.clone(),
            template: self.template.clone(),
            attributes: self.attributes.clone(),
        }
        .compile_text(manifest)?;
        let mut attrs = json!({});
        for (name, default) in &self.attributes {
            attrs[name] = json!({"type":"string","default":default,"maxLength":256});
        }
        let schema = json!({"name":name,"title":self.title,"attributes":attrs,"api_version":3,
            "category":"widgets","description":"","keywords":[],"supports":{"html":false,"inserter":false},
            "is_dynamic":true,"wpr_post_type":self.post_type,"uses_context":["postId","postType"],
            "provides_context":{},"styles":[],"textdomain":namespace});
        Ok(Compiled {
            kind: self.post_type.clone(),
            title: self.title.clone(),
            schema,
            body,
        })
    }
}
impl Registry {
    pub(crate) fn block_types(&self, namespace: Option<&str>) -> Vec<Value> {
        self.blocks
            .iter()
            .filter(|(name, _)| {
                namespace.is_none_or(|ns| name.split_once('/').is_some_and(|(slug, _)| slug == ns))
            })
            .map(|(_, b)| b.schema.clone())
            .collect()
    }
    pub(crate) fn choices(&self, kind: &str) -> Vec<Value> {
        self.blocks
            .iter()
            .filter(|(_, b)| b.kind == kind)
            .map(|(name, b)| json!({"name":name,"title":b.title}))
            .collect()
    }
    pub(crate) fn block(&self, name: &str) -> Option<&Value> {
        self.blocks.get(name).map(|entry| &entry.schema)
    }
    pub(crate) fn block_attributes(&self, name: &str, attrs: &Value) -> Option<&str> {
        let compiled = self.blocks.get(name)?;
        compiled.body.block_attributes(attrs)?;
        Some(&compiled.kind)
    }
    pub(crate) fn render_block(
        &self,
        c: &Ctx,
        p: &Post,
        name: &str,
        attrs: &Value,
    ) -> Result<Option<String>> {
        let Some(entry) = self.blocks.get(name) else {
            return Ok(None);
        };
        if p.kind != entry.kind || !p.visible(c) || !p.unlocked(c) {
            return Ok(None);
        }
        let Some(body) = entry.body.block_text(c, p, attrs)? else {
            return Ok(None);
        };
        let class = name.replace('/', "-");
        Ok(Some(format!(
            r#"<div class="wp-block-{class}">{body}</div>"#
        )))
    }
}
