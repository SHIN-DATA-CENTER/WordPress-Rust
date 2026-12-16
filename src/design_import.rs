//! Explicit, administrator-reviewed promotion of *inert* WordPress design rows.
//! WXR and MySQL import never switch themes, publish design records, or run PHP.
pub(crate) mod transfer;
use crate::{
    auth::{self, Role},
    data::{Page, positive},
    db,
    error::{Fault, Result},
    layouts, styles, themes,
    web::{Ctx, Http, ok, paged},
};
use axum::response::Response;
use rusqlite::{OptionalExtension, Row, params};
use serde_json::{Value, json};

const FROM: &str = "FROM wp_posts p JOIN wp_postmeta marker ON marker.post_id=p.ID AND marker.meta_key='_wpr_design_state' JOIN wp_postmeta slug ON slug.post_id=p.ID AND slug.meta_key='_wpr_design_slug' WHERE p.post_status='private' AND p.post_type IN ('wp_template','wp_template_part','wp_global_styles')";
const FIELDS: &str = "p.ID,p.post_type,substr(slug.meta_value,1,128),marker.meta_value,substr(p.post_title,1,160),substr(p.post_content,1,65537),(SELECT substr(t.name,1,128) FROM wp_term_relationships r JOIN wp_term_taxonomy x USING(term_taxonomy_id) JOIN wp_terms t USING(term_id) WHERE r.object_id=p.ID AND x.taxonomy='wp_theme' LIMIT 1)";
struct Design {
    id: i64,
    kind: String,
    slug: String,
    state: String,
    title: String,
    content: String,
    source_theme: Option<String>,
}
impl Design {
    fn row(row: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            kind: row.get(1)?,
            slug: row.get(2)?,
            state: row.get(3)?,
            title: row.get(4)?,
            content: row.get(5)?,
            source_theme: row.get(6)?,
        })
    }
    fn prepare(&self) -> Result<(&str, String, String)> {
        if self.state != "published" {
            return Err(Fault::bad(
                "Only originally published, unprotected design records can be promoted.",
            ));
        }
        if self.content.len() > 65536 || self.content.contains('\0') {
            return Err(Fault::bad("Design record is too large or invalid."));
        }
        if self.kind == "wp_global_styles" {
            let style = styles::from_wordpress(&self.content)?;
            return Ok(("global-styles", style.clone(), style));
        }
        let part = self.kind == "wp_template_part";
        if !layouts::supported(part, &self.slug) {
            return Err(Fault::bad(
                "This template identifier has no native equivalent.",
            ));
        }
        if !self.content.contains("<!-- wp:") {
            return Err(Fault::bad("Expected a WordPress block template."));
        }
        let normalized = layouts::compile(&self.content, part)?;
        Ok((&self.slug, self.content.clone(), normalized))
    }
    fn report(&self, c: &Ctx, theme: &str, preview: bool) -> Result<Value> {
        let mut report = json!({"id":self.id,"type":self.kind,"slug":self.slug,"title":self.title,"source_theme":self.source_theme,"target_theme":theme,"compatible":false});
        match self.prepare() {
            Err(e) => report["reason"] = json!(e.2),
            Ok((target, _, rendered)) => {
                let previous = layouts::selected(c.db, theme, target)?;
                report["compatible"] = json!(true);
                report["target"] = json!(target);
                report["version"] = json!(previous.version);
                report["has_override"] = json!(previous.raw.is_some());
                if preview {
                    report["preview"] = json!(rendered);
                    report["source_digest"] = json!(auth::digest(&self.content));
                }
            }
        }
        Ok(report)
    }
}
pub fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    c.require(Role::Administrator)?;
    let theme = themes::active(c.db)?.slug;
    if parts.is_empty() && r.read() {
        let page = Page::new(&r.q)?;
        let total =
            c.db.query_row(&format!("SELECT count(*) {FROM}"), [], |row| {
                row.get::<_, i64>(0)
            })?;
        let mut statement = c.db.prepare(&format!(
            "SELECT {FIELDS} {FROM} ORDER BY p.ID DESC LIMIT ? OFFSET ?"
        ))?;
        let records = statement.query_map(params![page.size, page.offset], Design::row)?;
        let list = records
            .map(|item| item?.report(c, &theme, false))
            .collect::<Result<Vec<_>>>()?;
        return paged(&r.q, page, total, list);
    }
    let [id] = parts else {
        return Err(Fault::not_found());
    };
    let id = positive(id)?;
    let load = || {
        c.db.query_row(
            &format!("SELECT {FIELDS} {FROM} AND p.ID=?"),
            [id],
            Design::row,
        )
        .optional()?
        .ok_or_else(Fault::not_found)
    };
    if r.read() {
        return Ok(ok(r.q.project(load()?.report(c, &theme, true)?)?));
    }
    if r.method != axum::http::Method::POST {
        return Err(Fault::not_found());
    }
    db::atomic(c.db, || {
        let design = load()?;
        let (target, source, _) = design.prepare()?;
        if r.body.required("target_theme", 64)? != theme
            || r.body.required("target", 64)? != target
            || r.body.required("source_digest", 64)? != auth::digest(&design.content)
            || !r.body.has("version")
        {
            return Err(Fault::conflict(
                "Review the source and current destination before applying.",
            ));
        }
        let saved = layouts::save(c, r, &theme, target, Some(source))?;
        Ok(ok(
            json!({"applied":true,"target_theme":theme,"target":target,"version":saved.version}),
        ))
    })
}
