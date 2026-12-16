//! Offline source inventory only. No site, extension activation, or execution.
//! All output keys are fixed: never expose a field, table, option name or value.
mod block_profile;
use crate::{
    error::{Fault, Result},
    extensions, mysql, paths, wxr,
};
use serde::Serialize;
use std::{collections::HashMap, path::Path};

const USAGE: &str = "Use plugin-inventory wxr FILE or plugin-inventory mysql FILE [--prefix wp_]. Append --check-blocks MANIFEST.json for an offline comparison.";
pub fn command(args: &[String]) -> Result<()> {
    let (args, candidate) = match args {
        [rest @ .., flag, path] if flag == "--check-blocks" => (rest, Some(path)),
        _ => (args, None),
    };
    let (file, prefix) = match args {
        [mode, file] if mode == "wxr" => (file, None),
        [mode, file] if mode == "mysql" => (file, Some("wp_")),
        [mode, file, flag, prefix] if mode == "mysql" && flag == "--prefix" => {
            (file, Some(prefix.as_str()))
        }
        _ => return Err(Fault::bad(USAGE)),
    };
    let registry = candidate
        .map(|path| extensions::check_manifest(Path::new(path)))
        .transpose()?;
    let file = paths::ordinary(Path::new(file))?;
    if !file.is_file() {
        return Err(Fault::bad("Expected a local regular file."));
    }
    let bytes = wxr::limited_read(&file, 64 * 1024 * 1024)?;
    let input = std::str::from_utf8(&bytes).map_err(|_| Fault::bad("Expected a UTF-8 export."))?;
    let report = match prefix {
        Some(prefix) => mysql::inventory(input, prefix, registry.as_ref())?,
        None => wxr::inventory(input, registry.as_ref())?,
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(Fault::internal)?
    );
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct Inventory {
    format: &'static str,
    source: &'static str,
    dry_run: bool,
    posts: usize,
    acf_definition_posts: usize,
    woo_product_posts: usize,
    woo_order_posts: usize,
    pub(crate) postmeta: Metadata,
    pub(crate) termmeta: Metadata,
    pub(crate) commentmeta: Metadata,
    pub(crate) mysql: Option<Mysql>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) blocks: Option<block_profile::Audit>,
}
impl Inventory {
    pub(crate) fn new(source: &'static str, check_blocks: bool) -> Self {
        Self {
            format: "wordpress-rust/plugin-inventory-v1",
            source,
            dry_run: true,
            posts: 0,
            acf_definition_posts: 0,
            woo_product_posts: 0,
            woo_order_posts: 0,
            postmeta: Metadata::default(),
            termmeta: Metadata::default(),
            commentmeta: Metadata::default(),
            mysql: None,
            blocks: check_blocks.then(block_profile::Audit::default),
        }
    }
    pub(crate) fn post(&mut self, kind: &str) {
        self.posts += 1;
        match kind {
            "acf-field" | "acf-field-group" => self.acf_definition_posts += 1,
            "product" | "product_variation" => self.woo_product_posts += 1,
            "shop_order" | "shop_order_refund" => self.woo_order_posts += 1,
            _ => (),
        }
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Mysql {
    #[serde(skip)]
    pub(crate) read_blocks: bool,
    pub(crate) excluded_options: usize,
    pub(crate) plugin_like_excluded_options: usize,
    pub(crate) ignored_inserts: usize,
    pub(crate) woo_hpos_inserts: usize,
    pub(crate) usermeta_inserts: usize,
    pub(crate) postmeta_without_importable_owner: usize,
}

#[derive(Default, Serialize)]
pub(crate) struct Metadata {
    rows: usize,
    filtered_keys: usize,
    acf_reference_rows: usize,
    acf_value_rows: usize,
    woo_like_rows: usize,
    yoast_like_rows: usize,
    known_core_rows: usize,
    unclassified_rows: usize,
    // These are overlapping review signals, not further categories.
    duplicate_extra_rows: usize,
    structured_looking_rows: usize,
    acf_string_candidates: usize,
    acf_references_needing_review: usize,
}

#[derive(Default)]
struct Group<'a> {
    rows: usize,
    references: usize,
    referenced: bool,
    first: &'a str,
}
fn field_reference(value: &str) -> bool {
    value.strip_prefix("field_").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix.len() <= 128
            && suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}
// Review hint only. Never decode serialized input or infer a PHP field's type.
fn structured(value: &str) -> bool {
    let trimmed = value.trim_start();
    trimmed.starts_with(['[', '{'])
        || trimmed == "N;"
        || matches!(
            trimmed.as_bytes(),
            [
                b'a' | b'O' | b'C' | b'E' | b's' | b'i' | b'd' | b'b' | b'R' | b'r',
                b':',
                ..
            ]
        )
}
impl Metadata {
    // Scope reference matching to one object, not a global map of field names.
    pub(crate) fn owner<'a>(&mut self, kind: &str, rows: impl Iterator<Item = (&'a str, &'a str)>) {
        let mut groups = HashMap::<&str, Group<'_>>::new();
        for (key, value) in rows {
            self.rows += 1;
            if !wxr::retained_key(key) {
                self.filtered_keys += 1;
                continue;
            }
            self.structured_looking_rows += usize::from(structured(value));
            let group = groups.entry(key).or_default();
            if group.rows == 0 {
                group.first = value;
            } else {
                self.duplicate_extra_rows += 1;
            }
            group.rows += 1;
            if let Some(name) = key.strip_prefix('_')
                && !name.is_empty()
                && !name.starts_with('_')
                && field_reference(value)
            {
                group.references += 1;
                groups.entry(name).or_default().referenced = true;
            }
        }
        for (&key, group) in &groups {
            let count = group.rows - group.references;
            if group.references > 0 {
                self.acf_reference_rows += group.references;
                let name = &key[1..];
                let candidate = matches!(kind, "post" | "page")
                    && group.rows == 1
                    && extensions::id_ok(name, 64)
                    && groups.get(name).is_some_and(|data| {
                        data.rows == 1
                            && data.first.len() <= 65536
                            && !data.first.contains('\0')
                            && !structured(data.first)
                    });
                if candidate {
                    self.acf_string_candidates += 1;
                } else {
                    self.acf_references_needing_review += group.references;
                }
            }
            if count == 0 {
                continue;
            }
            if group.referenced {
                self.acf_value_rows += count;
            } else if key.starts_with("_yoast_wpseo_") {
                self.yoast_like_rows += count;
            } else if key.starts_with("_wc_")
                || key.starts_with("_woocommerce_")
                || matches!(kind, "product" | "product_variation")
                    && matches!(
                        key,
                        "_sku"
                            | "_price"
                            | "_regular_price"
                            | "_sale_price"
                            | "_stock"
                            | "_stock_status"
                    )
            {
                self.woo_like_rows += count;
            } else if matches!(
                key,
                "_thumbnail_id"
                    | "_wp_page_template"
                    | "_edit_last"
                    | "_wp_attached_file"
                    | "_wp_attachment_metadata"
                    | "_wp_attachment_image_alt"
            ) {
                self.known_core_rows += count;
            } else {
                self.unclassified_rows += count;
            }
        }
    }
}
