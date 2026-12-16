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

use super::policy::Policy;
use std::collections::BTreeSet;

/// Use the same geometry as upload and recovery, including one-axis sizes
/// and the near-identical size rule. Never read attachment blobs into memory.
pub(crate) fn missing_count(db: &rusqlite::Connection) -> Result<i64> {
    let policy = Policy::load(db)?;
    let mut stmt = db.prepare(
        "SELECT m.width,m.height,coalesce(group_concat(s.size,','),'')
        FROM wp_posts p JOIN media m ON p.ID=m.attachment
        LEFT JOIN media_sizes s ON s.attachment=m.attachment
        WHERE p.post_type='attachment' AND p.post_status='inherit'
            AND p.post_mime_type LIKE 'image/%' AND length(m.bytes)>0
        GROUP BY m.attachment",
    )?;
    let mut rows = stmt.query([])?;
    let mut count = 0;
    while let Some(r) = rows.next()? {
        let sizes: String = r.get(2)?;
        if policy
            .expected(r.get(0)?, r.get(1)?)
            .any(|target| !sizes.split(',').any(|s| s == target.label))
        {
            count += 1;
        }
    }
    Ok(count)
}

pub(super) fn derive(
    policy: &Policy,
    img: &DynamicImage,
    format: ImageFormat,
    root: &str,
    mut used: BTreeSet<String>,
    wanted: impl Fn(&str) -> bool,
) -> Result<Vec<Rendition>> {
    let (_, ext) = mime(format)?;
    let (w, h) = img.dimensions();
    let mut output = Vec::new();
    for target in policy.expected(w, h) {
        let label = target.label;
        if !wanted(label) {
            continue;
        }
        let filter = image::imageops::FilterType::Triangle;
        let (x, y) = (target.width, target.height);
        let (cw, ch) = (target.crop_w, target.crop_h);
        // Crop before resampling, avoiding huge temporary expansion for a
        // long, narrow panorama or scan.
        let small = if (cw, ch) == (w, h) {
            img.resize_exact(x, y, filter)
        } else {
            let crop = img.crop_imm((w - cw) / 2, (h - ch) / 2, cw, ch);
            if (cw, ch) == (x, y) {
                crop
            } else {
                crop.resize_exact(x, y, filter)
            }
        };
        let mut file = format!("{root}-{x}x{y}.{ext}");
        if !used.insert(file.clone()) {
            // Several configured labels may resolve to identical dimensions.
            file = format!("{root}-{label}-{x}x{y}.{ext}");
            if !used.insert(file.clone()) {
                return Err(Fault::conflict("Conflicting rendition names."));
            }
        }
        output.push(encode(label, file, &small, format)?);
    }
    Ok(output)
}

struct Source {
    policy: Policy,
    filenames: BTreeSet<String>,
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
        c.db.prepare_cached("SELECT size,filename FROM media_sizes WHERE attachment=?")?;
    let mut rows = stmt.query([post.id])?;
    let mut existing = BTreeSet::<String>::new();
    let mut filenames = BTreeSet::<String>::new();
    while let Some(row) = rows.next()? {
        existing.insert(row.get(0)?);
        filenames.insert(row.get(1)?);
    }
    let policy = Policy::load(c.db)?;
    let missing = policy
        .expected(w, h)
        .map(|target| target.label)
        .filter(|key| !existing.contains(*key))
        .collect();
    Ok(Source {
        policy,
        filenames,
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
    let images = derive(
        &source.policy,
        &img,
        format,
        base,
        source.filenames.clone(),
        |label| source.missing.contains(&label),
    )?;
    db::atomic(c.db, || {
        let current = posts::get(c.db, "attachment", id)?;
        let latest = read(c, &current)?;
        if current.version != original.version
            || current.mime != original.mime
            || source.file != latest.file
            || (source.w, source.h) != (latest.w, latest.h)
            || source.missing != latest.missing
            || source.policy != latest.policy
            || source.filenames != latest.filenames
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
