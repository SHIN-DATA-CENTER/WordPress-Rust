//! Offline package inventory and optional revision guards. The browser hook
//! is identified by its digest, never executed here. A digest proves identity
//! of the reviewed normalized package, not authorship or safety.
use super::{Fault, Package, Result, Value, asset_mime, auth, json};
use crate::paths;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::path::Path;

fn summary(input: &str) -> Value {
    json!({"bytes":input.len(),"sha256":auth::digest(input)})
}
impl Package {
    pub fn from_review_file(path: &Path) -> Result<Self> {
        if !path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(paths::component)
        {
            return Err(Fault::bad("Provide a regular local theme package."));
        }
        let source = paths::ordinary(path)?;
        if !source.is_file() {
            return Err(Fault::bad("Expected a regular theme package."));
        }
        Self::from_file(&source)
    }
    pub(super) fn encoded(&self) -> Result<String> {
        let encoded = serde_json::to_string(self).map_err(Fault::internal)?;
        if encoded.len() as u64 > super::LIMIT {
            return Err(Fault::bad("Normalized theme exceeds 1 MiB."));
        }
        Ok(encoded)
    }
    pub fn review(&self) -> Result<Value> {
        let encoded = self.encoded()?;
        let mut assets = Vec::new();
        for (filename, raw) in &self.assets {
            let bytes = STANDARD
                .decode(raw)
                .map_err(|_| Fault::bad("Invalid theme asset."))?;
            assets.push(
                json!({"name":filename,"bytes":bytes.len(),"mime":asset_mime(filename,&bytes)?,
                "sha256":hex::encode(Sha256::digest(&bytes))}),
            );
        }
        let patterns: Vec<_> = self
            .patterns
            .iter()
            .map(|p| {
                let name = format!("{}/{}", self.slug, p.slug);
                let images:Vec<_>=p.images().map(|(file,sha,alt)|json!({"file":file,"sha256":sha,"alt":alt})).collect();
                let content=images.is_empty().then(||p.body());
                json!({"name":name,"title":p.title,"content":content,"images":images,"block_count":p.blocks.len(),
                "placeholders":p.placeholders()})
            })
            .collect();
        let choices: Vec<_> = self
            .custom_templates
            .iter()
            .map(|a| {
                json!({"name":a.name,"title":a.title,
            "post_types":a.post_types,"hide_title":a.hide_title})
            })
            .collect();
        Ok(json!({
            "api_version":self.api_version,"slug":self.slug,"name":self.name,"author":self.author,
            "version":self.version,"revision":auth::digest(&encoded),"normalized_bytes":encoded.len(),
            "hierarchy":self.hierarchy,"templates":self.templates.keys().collect::<Vec<_>>(),
            "parts":self.parts.keys().collect::<Vec<_>>(),"custom_templates":choices,
            "patterns":patterns,"assets":assets,"browser_script":summary(&self.script),
            "stylesheet":summary(&self.style),"notice":summary(&self.notice)
        }))
    }
}
pub(super) fn check(expected: Option<&str>, actual: &str) -> Result<()> {
    if let Some(value) = expected {
        if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Fault::bad(
                "Expected a 64-digit revision from theme review FILE.",
            ));
        }
        if !actual.eq_ignore_ascii_case(value) {
            return Err(Fault::conflict(
                "Theme differs from the reviewed revision. Review the package again.",
            ));
        }
    }
    Ok(())
}
pub(super) fn flags(args: &[String], install: bool) -> Result<(bool, Option<&str>)> {
    let mut replace = false;
    let mut expected = None;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--replace" if install && !replace => replace = true,
            "--expect-revision" if expected.is_none() => {
                let Some(value) = args.next() else {
                    return Err(Fault::bad("Missing theme revision."));
                };
                expected = Some(value.as_str());
            }
            _ => return Err(Fault::bad("Unexpected or duplicated theme option.")),
        }
    }
    Ok((replace, expected))
}
