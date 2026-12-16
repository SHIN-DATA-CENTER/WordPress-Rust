//! Core post formats are a scalar in the REST response, but a post_format
//! taxonomy relationship in WordPress/WXR. Preserve unrelated imported terms.
use super::FORMATS;
use crate::{error::Result, terms, web::Ctx};
use rusqlite::Connection;

pub(crate) fn default(c: &Ctx) -> Result<String> {
    let chosen = c.opt("default_post_format", "0")?;
    Ok(if FORMATS.contains(&chosen.as_str()) {
        chosen
    } else {
        "standard".into()
    })
}

pub(crate) fn slug_type(slug: &str) -> Option<&str> {
    slug.strip_prefix("post-format-")
        .filter(|s| FORMATS.contains(s))
}

pub(super) fn assign(db: &Connection, id: i64, format: &str) -> Result<()> {
    let mut keep = Vec::new();
    for current in terms::relationships(db, id, "post_format")? {
        let term = terms::get(db, "post_format", current)?;
        if slug_type(&term.slug).is_none() {
            keep.push(current)
        }
    }
    if format != "standard" {
        let slug = format!("post-format-{format}");
        let entry = match terms::by_slug(db, "post_format", &slug)? {
            Some(v) => v,
            None => terms::insert(db, "post_format", format, &slug, "", 0)?,
        };
        keep.push(entry)
    }
    terms::assign(db, id, "post_format", &keep)
}
