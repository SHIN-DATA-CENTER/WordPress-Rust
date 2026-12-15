//! Shared image policy for uploads and explicit missing-size recovery.
//! Work from the stored, normalized full image only. Never fetch a supplied URL.
use super::{Rendition, decode, encode, mime};
use crate::{
    auth::Role,
    db,
    error::{Fault, Result},
    posts::{self, Post},
    web::{Ctx, Http, ok},
};
use axum::response::Response;
use image::{DynamicImage, GenericImageView, ImageFormat};
use rusqlite::{OptionalExtension, params};

const SIZES: &[(&str, u32)] = &[
    ("thumbnail", 150),
    ("medium", 300),
    ("medium_large", 768),
    ("large", 1024),
];
/// Count affected images, not missing files. Share exactly the eligibility
/// thresholds used by the upload and repair paths without reading any blob.
pub(crate) fn missing_count(db: &rusqlite::Connection) -> Result<i64> {
    use rusqlite::{params_from_iter, types::Value};
    let rows = vec!["(?,?)"; SIZES.len()].join(",");
    let bindings = SIZES
        .iter()
        .flat_map(|&(name, px)| [Value::Text(name.into()), Value::Integer(i64::from(px))]);
    let sql=format!("WITH expected(label,limit_px) AS (VALUES {rows})
        SELECT COUNT(*) FROM wp_posts p JOIN media m ON p.ID=m.attachment
        WHERE p.post_type='attachment' AND p.post_status='inherit' AND p.post_mime_type LIKE 'image/%'
        AND length(m.bytes)>0 AND EXISTS (
            SELECT 1 FROM expected e WHERE max(m.width,m.height)>e.limit_px
            AND NOT EXISTS(SELECT 1 FROM media_sizes s WHERE s.attachment=m.attachment AND s.size=e.label)
        )");
    Ok(db.query_row(&sql, params_from_iter(bindings), |row| row.get(0))?)
}

pub(super) fn expected(w: u32, h: u32) -> impl Iterator<Item = (&'static str, u32)> {
    SIZES.iter().copied().filter(move |&(_, px)| w.max(h) > px)
}
pub(super) fn derive(
    img: &DynamicImage,
    format: ImageFormat,
    root: &str,
    wanted: impl Fn(&str) -> bool,
) -> Result<Vec<Rendition>> {
    let (_, ext) = mime(format)?;
    let (w, h) = img.dimensions();
    let mut output = Vec::new();
    for (label, px) in expected(w, h) {
        if !wanted(label) {
            continue;
        }
        let small = if label == "thumbnail" && w.min(h) >= px {
            img.resize_to_fill(px, px, image::imageops::FilterType::Triangle)
        } else {
            img.thumbnail(px, px)
        };
        let file = format!("{root}-{}x{}.{ext}", small.width(), small.height());
        output.push(encode(label, file, &small, format)?);
    }
    Ok(output)
}

struct Source {
    file: String,
    w: u32,
    h: u32,
    missing: Vec<&'static str>,
}
fn read(c: &Ctx, post: &Post) -> Result<Source> {
    let actor = c.require(Role::Author)?;
    if !post.editable(actor) || post.status != "inherit" {
        return Err(Fault::denied());
    }
    if !post.mime.starts_with("image/") {
        return Err(Fault::bad("Choose a complete image attachment."));
    }
    let (file,w,h):(String,u32,u32)=c.db.query_row(
        "SELECT filename,width,height FROM media WHERE attachment=? AND length(bytes) BETWEEN 1 AND 25165824",
        [post.id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))
    ).optional()?.ok_or_else(||Fault::conflict("No usable full image."))?;
    let mut stmt =
        c.db.prepare_cached("SELECT size FROM media_sizes WHERE attachment=?")?;
    let existing = stmt
        .query_map([post.id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let missing = expected(w, h)
        .map(|(name, _)| name)
        .filter(|name| !existing.iter().any(|item| item.as_str() == *name))
        .collect();
    Ok(Source {
        file,
        w,
        h,
        missing,
    })
}
fn response(c: &Ctx, r: &Http, post: &Post) -> Result<Response> {
    Ok(ok(r.q.project(post.json(c, true, false)?)?))
}
pub(crate) fn post_process(c: &Ctx, r: &Http, id: i64) -> Result<Response> {
    c.require(Role::Author)?;
    if r.body.text("action", r.q.text("action", "")) != "create-image-subsizes" {
        return Err(Fault::bad("Expected action=create-image-subsizes."));
    }
    let original = posts::get(c.db, "attachment", id)?;
    let source = read(c, &original)?;
    if r.body
        .number("version", r.q.number("version", original.version)?)?
        != original.version
    {
        return Err(Fault::conflict(
            "This attachment has changed. Reload it first.",
        ));
    }
    if source.missing.is_empty() {
        return response(c, r, &original);
    }
    let bytes:Vec<u8>=c.db.query_row("SELECT bytes FROM media WHERE attachment=? AND filename=? AND length(bytes) BETWEEN 1 AND 25165824",
        params![id,source.file],|row|row.get(0)).optional()?.ok_or_else(||Fault::conflict("Full image changed."))?;
    let (img, format) = decode(&bytes, &original.mime)?;
    if img.dimensions() != (source.w, source.h) {
        return Err(Fault::conflict("Stored image dimensions do not match."));
    }
    let (base, _) = source
        .file
        .rsplit_once('.')
        .ok_or_else(|| Fault::conflict("Unexpected media filename."))?;
    if base.is_empty()
        || base.contains(['/', '\\', ':', '\0'])
        || base.chars().any(char::is_control)
    {
        return Err(Fault::conflict("Unexpected media filename."));
    }
    // Decode and resize outside the write transaction; recheck the complete
    // source and edit preconditions before inserting any generated file.
    let images = derive(&img, format, base, |label| source.missing.contains(&label))?;
    db::atomic(c.db, || {
        let current = posts::get(c.db, "attachment", id)?;
        let latest = read(c, &current)?;
        if current.version != original.version
            || current.mime != original.mime
            || source.file != latest.file
            || (source.w, source.h) != (latest.w, latest.h)
            || source.missing != latest.missing
            || !c.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM media WHERE attachment=? AND bytes=?)",
                params![id, bytes],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(Fault::conflict(
                "Attachment changed during resizing. Reload it first.",
            ));
        }
        for item in images {
            c.db.execute("INSERT INTO media_sizes(attachment,size,filename,width,height,bytes) VALUES(?,?,?,?,?,?)",
                params![id,item.label,item.filename,item.width,item.height,item.bytes])?;
        }
        c.db.execute("UPDATE wp_posts SET version=version+1 WHERE ID=?", [id])?;
        response(c, r, &posts::get(c.db, "attachment", id)?)
    })
}
