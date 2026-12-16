//! Public site identity comes only from this site's image library. Never trust a
//! stored option as a URL or keep an attachment visible after its status changes.
use super::{decode, encode, mime};
use crate::{
    data::esc,
    db,
    error::{Fault, Result},
    web::Ctx,
};
use axum::{http::StatusCode, response::Response};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) const ICON_SIZES: [u32; 4] = [32, 180, 192, 270];
pub(super) const MIN_ICON: i64 = 512;
const FALLBACK: &str = "/wp-includes/images/w-logo-gray-white-bg.png";

struct Image {
    id: i64,
    file: String,
    mime: String,
    alt: String,
    width: i64,
    height: i64,
}
impl Image {
    fn url(&self, c: &Ctx) -> String {
        format!("{}/wp-content/uploads/{}", c.base, self.file)
    }
    fn valid_icon(&self) -> bool {
        self.width == self.height && self.width >= MIN_ICON
    }
}
fn image(db: &Connection, id: i64) -> Result<Option<Image>> {
    if id <= 0 {
        return Ok(None);
    }
    Ok(db
        .query_row(
            "SELECT m.filename,p.post_mime_type,substr(m.alt_text,1,4096),m.width,m.height
         FROM media m JOIN wp_posts p ON p.ID=m.attachment
         WHERE p.ID=? AND p.post_type='attachment' AND p.post_status='inherit'
           AND p.post_mime_type IN ('image/jpeg','image/png','image/webp','image/gif')
           AND m.width BETWEEN 1 AND 8192 AND m.height BETWEEN 1 AND 8192
           AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)",
            [id],
            |r| {
                Ok(Image {
                    id,
                    file: r.get(0)?,
                    mime: r.get(1)?,
                    alt: r.get(2)?,
                    width: r.get(3)?,
                    height: r.get(4)?,
                })
            },
        )
        .optional()?)
}
fn selected(c: &Ctx, key: &str) -> Result<Option<Image>> {
    let id = c.opt(key, "0")?.parse().unwrap_or(0);
    Ok(image(c.db, id)?.filter(|img| key != "site_icon" || img.valid_icon()))
}

/// Generated once, in the same transaction as the settings change. An icon
/// selected repeatedly does not re-encode or invalidate existing media URLs.
fn renditions(db: &Connection, img: &Image) -> Result<BTreeMap<u32, String>> {
    let mut q=db.prepare("SELECT size,filename,width FROM media_sizes WHERE attachment=? AND size LIKE 'site_icon-%' AND width=height")?;
    let mut rows = q.query([img.id])?;
    let mut files = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let px: u32 = r.get(2)?;
        if ICON_SIZES.contains(&px) && r.get::<_, String>(0)? == format!("site_icon-{px}") {
            files.insert(px, r.get(1)?);
        }
    }
    Ok(files)
}
fn generate(db: &Connection, img: &Image) -> Result<()> {
    let ready = renditions(db, img)?;
    if ready.len() == ICON_SIZES.len() {
        return Ok(());
    }
    let bytes: Vec<u8> = db.query_row(
        "SELECT bytes FROM media WHERE attachment=?",
        [img.id],
        |r| r.get(0),
    )?;
    let (bitmap, format) = decode(&bytes, &img.mime)?;
    if bitmap.width() != bitmap.height() || bitmap.width() < MIN_ICON as u32 {
        return Err(Fault::bad("Invalid icon dimensions."));
    }
    let (_, ext) = mime(format)?;
    let root = &crate::auth::random()[..12];
    for px in ICON_SIZES {
        if ready.contains_key(&px) {
            continue;
        }
        let small = bitmap.thumbnail(px, px);
        let name = format!("site-icon-{root}-{px}x{px}.{ext}");
        let v = encode("site_icon", name, &small, format)?;
        db.execute("INSERT INTO media_sizes(attachment,size,filename,width,height,bytes) VALUES(?,?,?,?,?,?)",
        params![img.id,format!("site_icon-{px}"),v.filename,v.width,v.height,v.bytes])?;
    }
    Ok(())
}

/// Read-only import audits must never create missing icon renditions.
pub(crate) fn ready(db: &Connection, key: &str, id: i64) -> Result<bool> {
    if id == 0 {
        return Ok(true);
    }
    let Some(img) = image(db, id)? else {
        return Ok(false);
    };
    Ok(key != "site_icon" || img.valid_icon() && renditions(db, &img)?.len() == ICON_SIZES.len())
}
/// Validate and prepare only. The caller stores the mapped option after this
/// succeeds; a dump with a pending or private attachment reports it as skipped.
pub(crate) fn prepare(db: &Connection, key: &str, id: i64) -> Result<bool> {
    if id == 0 {
        return Ok(true);
    }
    let Some(img) = image(db, id)? else {
        return Ok(false);
    };
    if key == "site_icon" {
        if !img.valid_icon() {
            return Ok(false);
        }
        generate(db, &img)?;
    }
    Ok(true)
}
pub(crate) fn set(db: &Connection, key: &str, id: i64) -> Result<()> {
    if !prepare(db, key, id)? {
        return Err(Fault::bad(if key == "site_icon" {
            "Choose a public square image of at least 512 × 512 pixels or 0 to remove it."
        } else {
            "Choose a public logo image or 0 to remove it."
        }));
    }
    db::set(db, key, &id.to_string())
}
pub(crate) fn detach(db: &Connection, id: i64) -> Result<()> {
    db.execute("UPDATE wp_options SET option_value='0' WHERE option_name IN ('site_icon','site_logo') AND option_value=?",[id.to_string()])?;
    Ok(())
}
pub(crate) fn describe(c: &Ctx, body: &mut Value, public: bool) -> Result<()> {
    let mut links = vec![];
    for key in ["site_logo", "site_icon"] {
        let img = selected(c, key)?;
        body[key] = json!(img.as_ref().map_or(0, |v| v.id));
        if public {
            if key == "site_icon" {
                body["site_icon_url"] = json!(img.as_ref().map_or_else(String::new, |v| v.url(c)));
            }
            if let Some(img) = img {
                links.push(json!({"href":format!("{}/wp-json/wp/v2/media/{}",c.base,img.id),"embeddable":true,"type":key}));
            }
        }
    }
    if !links.is_empty() {
        body["_links"]["wp:featuredmedia"] = json!(links);
    }
    Ok(())
}

pub(crate) fn head(c: &Ctx) -> Result<String> {
    let Some(icon) = selected(c, "site_icon")? else {
        return Ok(String::new());
    };
    let files = renditions(c.db, &icon)?;
    let url = |px| {
        esc(&format!(
            "{}/wp-content/uploads/{}",
            c.base,
            files.get(&px).unwrap_or(&icon.file)
        ))
    };
    Ok(format!(
        r#"<link rel="icon" href="{}" sizes="32x32"><link rel="icon" href="{}" sizes="192x192"><link rel="apple-touch-icon" href="{}"><meta name="msapplication-TileImage" content="{}">"#,
        url(32),
        url(192),
        url(180),
        url(270)
    ))
}
pub(crate) fn favicon(c: &Ctx) -> Result<Response> {
    let target = if let Some(icon) = selected(c, "site_icon")? {
        let files = renditions(c.db, &icon)?;
        format!(
            "{}/wp-content/uploads/{}",
            c.base,
            files.get(&32).unwrap_or(&icon.file)
        )
    } else {
        format!("{}{FALLBACK}", c.base)
    };
    let mut response =
        crate::web::redirect(url::Url::parse(&target).map_err(Fault::internal)?.as_str())?;
    *response.status_mut() = StatusCode::FOUND;
    Ok(response)
}
pub(crate) fn logo(c: &Ctx, width: Option<i64>, linked: bool) -> Result<String> {
    let Some(img) = selected(c, "site_logo")? else {
        return Ok(String::new());
    };
    let w = width.filter(|&w| w > 0).unwrap_or(img.width).min(8192);
    let h = (w * img.height / img.width).max(1);
    let alt = if img.alt.trim().is_empty() {
        c.opt("blogname", "")?
    } else {
        img.alt.clone()
    };
    let tag = format!(
        r#"<img class="custom-logo" src="{}" width="{w}" height="{h}" alt="{}">"#,
        esc(&img.url(c)),
        esc(&alt)
    );
    Ok(if linked { link(c, &tag) } else { tag })
}
pub(crate) fn link(c: &Ctx, tag: &str) -> String {
    if tag.is_empty() {
        return String::new();
    }
    format!(
        r#"<a class="custom-logo-link" href="{}/" rel="home">{tag}</a>"#,
        esc(&c.base)
    )
}
