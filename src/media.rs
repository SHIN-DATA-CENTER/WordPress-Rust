use crate::{
    auth::Role,
    data::{Data, esc, slug},
    db,
    error::{Fault, Result},
    posts::{self, Post},
    web::{Ctx, Http, content, created},
};
use axum::{
    http::{HeaderValue, header},
    response::Response,
};
use image::{DynamicImage, GenericImageView, ImageFormat, ImageReader, Limits};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::io::Cursor;

struct Rendition {
    label: &'static str,
    filename: String,
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}
fn encode(
    label: &'static str,
    filename: String,
    img: &DynamicImage,
    format: ImageFormat,
) -> Result<Rendition> {
    let mut bytes = Cursor::new(Vec::new());
    img.write_to(&mut bytes, format)
        .map_err(|_| Fault::bad("Image encoding failed."))?;
    let bytes = bytes.into_inner();
    if bytes.len() > 24 * 1024 * 1024 {
        return Err(Fault::bad("Encoded image is too large."));
    }
    Ok(Rendition {
        label,
        filename,
        width: img.width(),
        height: img.height(),
        bytes,
    })
}
fn mime(format: ImageFormat) -> Result<(&'static str, &'static str)> {
    match format {
        ImageFormat::Png => Ok(("image/png", "png")),
        ImageFormat::Jpeg => Ok(("image/jpeg", "jpg")),
        ImageFormat::WebP => Ok(("image/webp", "webp")),
        ImageFormat::Gif => Ok(("image/gif", "gif")),
        _ => Err(Fault::bad(
            "Only JPEG, PNG, WebP and GIF images are supported.",
        )),
    }
}
fn decode(bytes: &[u8], declared: &str) -> Result<(DynamicImage, ImageFormat)> {
    let format = image::guess_format(bytes).map_err(|_| Fault::bad("Unknown image format."))?;
    if mime(format)?.0 != declared {
        return Err(Fault::bad(
            "The image does not match its declared MIME type.",
        ));
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(96 * 1024 * 1024);
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits.clone());
    let (w, h) = reader
        .into_dimensions()
        .map_err(|_| Fault::bad("Invalid image."))?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > 16_000_000 {
        return Err(Fault::bad("Image dimensions are too large."));
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    Ok((
        reader
            .decode()
            .map_err(|_| Fault::bad("Could not decode the image."))?,
        format,
    ))
}
struct Images {
    mime: &'static str,
    full: Rendition,
    variants: Vec<Rendition>,
}
fn process(bytes: &[u8], declared: &str, name: &str) -> Result<Images> {
    let (img, format) = decode(bytes, declared)?;
    let (mtype, ext) = mime(format)?;
    let root = format!("{}-{}", name, &crate::auth::random()[..12]);
    let full = encode("full", format!("{root}.{ext}"), &img, format)?;
    let (w, h) = img.dimensions();
    let mut variants = vec![];
    for (label, px) in [
        ("thumbnail", 150),
        ("medium", 300),
        ("medium_large", 768),
        ("large", 1024),
    ] {
        if w.max(h) <= px {
            continue;
        }
        let small = if label == "thumbnail" && w.min(h) >= px {
            img.resize_to_fill(px, px, image::imageops::FilterType::Triangle)
        } else {
            img.thumbnail(px, px)
        };
        let filename = format!("{root}-{}x{}.{ext}", small.width(), small.height());
        variants.push(encode(label, filename, &small, format)?)
    }

    Ok(Images {
        mime: mtype,
        full,
        variants,
    })
}
fn store(db: &rusqlite::Connection, id: i64, alt: &str, images: Images) -> Result<()> {
    let Images {
        mime: mtype,
        full,
        variants,
    } = images;
    db.execute(
        "UPDATE wp_posts SET post_mime_type=? WHERE ID=?",
        params![mtype, id],
    )?;
    db.execute(
        "INSERT INTO media(attachment,filename,alt_text,width,height,bytes) VALUES(?,?,?,?,?,?)",
        params![id, full.filename, alt, full.width, full.height, full.bytes],
    )?;
    for v in variants {
        db.execute("INSERT INTO media_sizes(attachment,size,filename,width,height,bytes) VALUES(?,?,?,?,?,?)",params![id,v.label,v.filename,v.width,v.height,v.bytes])?;
    }

    Ok(())
}
/// Import only a caller-supplied local image. No remote source is ever requested.
pub fn import_image(
    db: &rusqlite::Connection,
    id: i64,
    name: &str,
    bytes: &[u8],
    alt: &str,
) -> Result<String> {
    let format = image::guess_format(bytes).map_err(|_| Fault::bad("Unknown image format."))?;
    let images = process(bytes, mime(format)?.0, name)?;
    let file = images.full.filename.clone();
    store(db, id, alt, images)?;
    Ok(file)
}
pub fn upload(c: &Ctx, r: &Http) -> Result<Response> {
    c.require(Role::Author)?;
    let file = r
        .header("content-disposition")
        .split(';')
        .filter_map(|part| part.trim().split_once('='))
        .find_map(|(k, v)| {
            k.eq_ignore_ascii_case("filename")
                .then_some(v.trim_matches('"'))
        })
        .ok_or_else(|| Fault::bad("Expected Content-Disposition with filename."))?;
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let name = slug(stem);
    if name.is_empty() {
        return Err(Fault::bad("Invalid filename."));
    }
    let images = process(
        &r.raw,
        r.header("content-type").split(';').next().unwrap_or(""),
        &name,
    )?;
    db::atomic(c.db, || {
        let mut d = Data::default();
        d.set("title", r.q.text("title", stem));
        d.set("slug", name);
        d.set("caption", r.q.text("caption", ""));
        d.set("description", r.q.text("description", ""));
        d.set("post", r.q.number("post", 0)?);
        let p = posts::save(c, "attachment", None, &d)?;
        c.db.execute(
            "UPDATE wp_posts SET guid=? WHERE ID=?",
            params![
                format!("{}/wp-content/uploads/{}", c.base, images.full.filename),
                p.id
            ],
        )?;
        store(c.db, p.id, r.q.text("alt_text", ""), images)?;
        Ok(created(
            posts::get(c.db, "attachment", p.id)?.json(c, true, false)?,
        ))
    })
}
pub fn add_fields(c: &Ctx, p: &Post, v: &mut Value, edit: bool) -> Result<()> {
    let (filename, alt, w, h, bytes): (String, String, i64, i64, i64) = c.db.query_row(
        "SELECT filename,alt_text,width,height,length(bytes) FROM media WHERE attachment=?",
        [p.id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let url = |s: &str| format!("{}/wp-content/uploads/{s}", c.base);
    let mut sizes = json!({"full":{"file":filename,"width":w,"height":h,"mime_type":p.mime,"source_url":url(&filename),"filesize":bytes}});
    let mut statement = c.db.prepare(
        "SELECT size,filename,width,height,length(bytes) FROM media_sizes WHERE attachment=?",
    )?;
    let mut rows = statement.query([p.id])?;
    while let Some(row) = rows.next()? {
        let label: String = row.get(0)?;
        let f: String = row.get(1)?;
        sizes[label] = json!({"file":f,"width":row.get::<_,i64>(2)?,"height":row.get::<_,i64>(3)?,"mime_type":p.mime,"source_url":url(&f),"filesize":row.get::<_,i64>(4)?});
    }
    v["source_url"] = json!(url(&filename));
    v["media_type"] = json!("image");
    v["mime_type"] = json!(p.mime);
    v["media_details"] =
        json!({"file":filename,"filesize":bytes,"width":w,"height":h,"sizes":sizes});
    v["alt_text"] = json!(alt);
    v["post"] = if p.parent > 0 {
        json!(p.parent)
    } else {
        Value::Null
    };
    v["caption"] = json!({"rendered":posts::render(&p.excerpt)});
    v["description"] = json!({"rendered":posts::render(&p.content)});
    if edit {
        v["caption"]["raw"] = json!(p.excerpt);
        v["description"]["raw"] = json!(p.content)
    }
    Ok(())
}
pub fn featured(c: &Ctx, id: i64) -> Result<String> {
    if id == 0 {
        return Ok(String::new());
    }
    let value =
        c.db.query_row(
            "SELECT filename,alt_text,width,height FROM media WHERE attachment=?",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?;
    Ok(match value {
        Some((filename, alt, w, h)) => format!(
            "<img class=\"featured\" loading=\"lazy\" src=\"{}/wp-content/uploads/{}\" width=\"{}\" height=\"{}\" alt=\"{}\">",
            c.prefix,
            esc(&filename),
            w,
            h,
            esc(&alt)
        ),
        None => String::new(),
    })
}
pub fn serve(c: &Ctx, filename: &str) -> Result<Response> {
    if filename.len() > 256 || filename.contains('/') || filename.contains("..") {
        return Err(Fault::not_found());
    }
    let (mime,bytes):(String,Vec<u8>)=c.db.query_row("SELECT p.post_mime_type,m.bytes FROM media m JOIN wp_posts p ON p.ID=m.attachment WHERE m.filename=?1 AND p.post_status='inherit'
         UNION ALL SELECT p.post_mime_type,s.bytes FROM media_sizes s JOIN wp_posts p ON p.ID=s.attachment WHERE s.filename=?1 AND p.post_status='inherit'",[filename],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or_else(Fault::not_found)?;
    let ty = match mime.as_str() {
        "image/jpeg" => "image/jpeg",
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        "image/gif" => "image/gif",
        _ => return Err(Fault::not_found()),
    };
    let mut resp = content(ty, bytes);
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("inline"),
    );
    Ok(resp)
}
