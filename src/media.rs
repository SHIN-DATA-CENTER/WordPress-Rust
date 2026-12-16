pub(crate) mod binary;
pub(crate) mod branding;
pub(crate) mod compare;
pub(crate) mod policy;
pub(crate) mod subsizes;
use crate::{
    auth::Role,
    data::{Data, esc, slug},
    db,
    error::{Fault, Result},
    posts::{self, Post},
    web::{Ctx, Http, created},
};
use axum::response::Response;
use image::{DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Limits};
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
    let mut header = reader
        .into_decoder()
        .map_err(|_| Fault::bad("Invalid image."))?;
    let (w, h) = header.dimensions();
    if w == 0 || h == 0 || w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > 16_000_000 {
        return Err(Fault::bad("Image dimensions are too large."));
    }
    // WP_Image_Editor::maybe_exif_rotate handles JPEG at upload. Normalize
    // pixels before deriving sizes; never carry source EXIF into public bytes.
    let orientation = if format == ImageFormat::Jpeg {
        Some(
            header
                .orientation()
                .map_err(|_| Fault::bad("Invalid image orientation."))?,
        )
    } else {
        None
    };
    drop(header);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let mut pixels = reader
        .decode()
        .map_err(|_| Fault::bad("Could not decode the image."))?;
    if let Some(orientation) = orientation {
        pixels.apply_orientation(orientation);
    }
    Ok((pixels, format))
}
struct Asset {
    policy: Option<policy::Policy>,
    mime: &'static str,
    full: Rendition,
    variants: Vec<Rendition>,
}
fn process(db: &rusqlite::Connection, bytes: &[u8], declared: &str, name: &str) -> Result<Asset> {
    let (img, format) = decode(bytes, declared)?;
    variants(db, img, format, name)
}
fn variants(
    db: &rusqlite::Connection,
    img: DynamicImage,
    format: ImageFormat,
    name: &str,
) -> Result<Asset> {
    let (mtype, ext) = mime(format)?;
    let root = format!(
        "{}-{}",
        name.chars().take(48).collect::<String>(),
        &crate::auth::random()[..12]
    );
    let full = encode("full", format!("{root}.{ext}"), &img, format)?;
    let policy = policy::Policy::load(db)?;
    let variants = subsizes::derive(&policy, &img, format, &root, Default::default(), |_| true)?;
    Ok(Asset {
        policy: Some(policy),
        mime: mtype,
        full,
        variants,
    })
}
fn store(db: &rusqlite::Connection, id: i64, alt: &str, images: Asset) -> Result<()> {
    let Asset {
        policy,
        mime: mtype,
        full,
        variants,
    } = images;
    if let Some(planned) = policy
        && planned != policy::Policy::load(db)?
    {
        return Err(Fault::conflict(
            "Image sizes changed. Please repeat the upload.",
        ));
    }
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
fn prepare(db: &rusqlite::Connection, bytes: &[u8], declared: &str, name: &str) -> Result<Asset> {
    if bytes.is_empty() || bytes.len() > binary::LIMIT {
        return Err(Fault::bad("Expected a file no larger than 10 MiB."));
    }
    if declared.starts_with("image/") {
        return process(db, bytes, declared, name);
    }
    let (kind, ext) =
        binary::identify(bytes).ok_or_else(|| Fault::bad("Unsupported media format."))?;
    if kind != declared {
        return Err(Fault::bad(
            "File type does not match the declared MIME type.",
        ));
    }
    Ok(Asset {
        policy: None,
        mime: kind,
        full: Rendition {
            label: "full",
            filename: format!(
                "{}-{}.{}",
                name.chars().take(48).collect::<String>(),
                &crate::auth::random()[..12],
                ext
            ),
            width: 0,
            height: 0,
            bytes: bytes.to_vec(),
        },
        variants: vec![],
    })
}
pub fn supported(bytes: &[u8]) -> Option<&'static str> {
    image::guess_format(bytes)
        .ok()
        .and_then(|f| mime(f).ok())
        .or_else(|| binary::identify(bytes))
        .map(|t| t.0)
}
/// Import a caller-supplied local file. No remote source is ever requested.
pub fn import_file(
    db: &rusqlite::Connection,
    id: i64,
    name: &str,
    bytes: &[u8],
    alt: &str,
) -> Result<(String, bool)> {
    let declared = supported(bytes).ok_or_else(|| Fault::bad("Unsupported attachment."))?;
    let asset = prepare(db, bytes, declared, name)?;
    let file = asset.full.filename.clone();
    store(db, id, alt, asset)?;
    Ok((file, declared.starts_with("image/")))
}
pub fn upload(c: &Ctx, r: &Http) -> Result<Response> {
    c.require(Role::Author)?;
    let (file, declared, bytes) = if let Some(part) = &r.multipart {
        (
            part.filename.as_str(),
            part.mime.as_str(),
            part.bytes.as_ref(),
        )
    } else {
        let filename = r
            .header("content-disposition")
            .split(';')
            .filter_map(|part| part.trim().split_once('='))
            .find_map(|(k, v)| {
                k.eq_ignore_ascii_case("filename")
                    .then_some(v.trim_matches('"'))
            })
            .ok_or_else(|| Fault::bad("Expected Content-Disposition with filename."))?;
        (
            filename,
            r.header("content-type").split(';').next().unwrap_or(""),
            r.raw.as_ref(),
        )
    };
    if file.is_empty()
        || file.len() > 255
        || file.contains(['/', '\\', '\0', ':'])
        || file.chars().any(char::is_control)
    {
        return Err(Fault::bad("Invalid filename."));
    }
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let mut fields = r.q.clone();
    if let Some(upload) = &r.multipart {
        fields.0.extend(upload.fields.0.clone());
    }
    let name = slug(fields.text("slug", stem));
    if name.is_empty() || fields.text("alt_text", "").len() > 4096 {
        return Err(Fault::bad("Invalid filename or alternative text."));
    }
    let asset = prepare(c.db, bytes, declared, &name)?;
    create(c, &fields, asset, stem, name)
}
fn create(c: &Ctx, fields: &Data, asset: Asset, stem: &str, name: String) -> Result<Response> {
    let actor = c.require(Role::Author)?;
    db::atomic(c.db, || {
        let mut d = Data::default();
        d.set("title", fields.text("title", stem));
        d.set("slug", name);
        d.set("caption", fields.text("caption", ""));
        d.set("description", fields.text("description", ""));
        d.set("post", fields.number("post", 0)?);
        d.set("author", fields.number("author", actor.id)?);
        d.set("comment_status", fields.text("comment_status", "closed"));
        let p = posts::save(c, "attachment", None, &d)?;
        c.db.execute(
            "UPDATE wp_posts SET guid=? WHERE ID=?",
            params![
                format!("{}/wp-content/uploads/{}", c.base, asset.full.filename),
                p.id
            ],
        )?;
        store(c.db, p.id, fields.text("alt_text", ""), asset)?;
        let mut response = created(posts::get(c.db, "attachment", p.id)?.json(c, true, false)?);
        response.headers_mut().insert(
            "location",
            format!("{}/wp-json/wp/v2/media/{}", c.base, p.id)
                .parse()
                .map_err(Fault::internal)?,
        );
        response.headers_mut().insert(
            "x-wp-upload-attachment-id",
            p.id.to_string().parse().map_err(Fault::internal)?,
        );
        Ok(response)
    })
}
pub fn add_fields(c: &Ctx, p: &Post, v: &mut Value, edit: bool) -> Result<()> {
    let details =
        c.db.query_row(
            "SELECT filename,alt_text,width,height,length(bytes) FROM media WHERE attachment=?",
            [p.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((filename, alt, w, h, bytes)): Option<(String, String, i64, i64, i64)> = details
    else {
        // Incomplete WXR imports stay private but remain inspectable by their editor.
        v["source_url"] = Value::Null;
        v["media_type"] = json!("file");
        v["mime_type"] = json!("");
        v["media_details"] = json!({"pending":true});
        if edit {
            v["missing_image_sizes"] = json!([]);
        }
        return Ok(());
    };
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
    if edit {
        let missing = policy::Policy::load(c.db)?
            .expected(u32::try_from(w).unwrap_or(0), u32::try_from(h).unwrap_or(0))
            .map(|target| target.label)
            .filter(|key| sizes.get(*key).is_none())
            .collect::<Vec<_>>();
        v["missing_image_sizes"] = json!(missing);
    }
    v["source_url"] = json!(url(&filename));
    v["media_type"] = json!(if p.mime.starts_with("image/") {
        "image"
    } else {
        "file"
    });
    v["mime_type"] = json!(p.mime);
    v["media_details"] =
        json!({"file":filename,"filesize":bytes,"width":w,"height":h,"sizes":sizes});
    if !p.mime.starts_with("image/") {
        v["media_details"] = json!({"file":filename,"filesize":bytes});
    }
    v["alt_text"] = json!(alt);
    v["post"] = if p.parent > 0 {
        json!(p.parent)
    } else {
        Value::Null
    };
    v["caption"] = json!({"rendered":crate::smilies::display(c,posts::render(&p.excerpt))?});
    v["description"] = json!({"rendered":posts::render(&p.content)});
    if edit {
        v["caption"]["raw"] = json!(p.excerpt);
        v["description"]["raw"] = json!(p.content)
    }
    Ok(())
}
pub(crate) struct PublicImage {
    pub(crate) filename: String,
    pub(crate) alt: String,
    pub(crate) width: i64,
    pub(crate) height: i64,
}

/// Shared visibility check for public featured images and oEmbed thumbnails.
/// This path never inherits elevated editor or post-password access.
pub(crate) fn public_image(c: &Ctx, id: i64) -> Result<Option<PublicImage>> {
    public_file(c.db, id)
}
pub(crate) fn public_file(db: &rusqlite::Connection, id: i64) -> Result<Option<PublicImage>> {
    if id <= 0 {
        return Ok(None);
    }
    Ok(db
        .query_row(
            "SELECT m.filename,m.alt_text,m.width,m.height FROM media m
             JOIN wp_posts p ON p.ID=m.attachment
             WHERE m.attachment=? AND m.width>0 AND m.height>0
               AND p.post_type='attachment' AND p.post_status='inherit'
               AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)",
            [id],
            |row| {
                Ok(PublicImage {
                    filename: row.get(0)?,
                    alt: row.get(1)?,
                    width: row.get(2)?,
                    height: row.get(3)?,
                })
            },
        )
        .optional()?)
}
/// Resolve a named image size only after the same public attachment check
/// used by full-size and oEmbed output. Never select a private icon rendition.
pub(crate) fn public_rendition(
    db: &rusqlite::Connection,
    id: i64,
    size: &str,
) -> Result<Option<PublicImage>> {
    let Some(mut image) = public_file(db, id)? else {
        return Ok(None);
    };
    if matches!(size,"thumbnail"|"medium"|"medium_large"|"large")
        && let Some((filename,width,height))=db.query_row(
            "SELECT filename,width,height FROM media_sizes WHERE attachment=? AND size=? AND width>0 AND height>0",
            params![id,size],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))).optional()?{
        image.filename=filename;
        image.width=width;
        image.height=height;
    }
    image.alt.truncate(image.alt.floor_char_boundary(8192));
    Ok(Some(image))
}
pub fn featured(c: &Ctx, id: i64) -> Result<String> {
    Ok(match public_image(c, id)? {
        Some(image) => format!(
            "<img class=\"featured\" loading=\"lazy\" src=\"{}/wp-content/uploads/{}\" width=\"{}\" height=\"{}\" alt=\"{}\">",
            c.prefix,
            esc(&image.filename),
            image.width,
            image.height,
            esc(&image.alt)
        ),
        None => String::new(),
    })
}
pub fn display(c: &Ctx, p: &Post) -> Result<String> {
    if p.mime.starts_with("image/") {
        return featured(c, p.id);
    }
    let name: String = c.db.query_row(
        "SELECT filename FROM media WHERE attachment=?",
        [p.id],
        |r| r.get(0),
    )?;
    let url = format!("{}/wp-content/uploads/{}", c.prefix, esc(&name));
    Ok(match p.mime.split('/').next() {
        Some(kind @ ("audio" | "video")) => {
            format!("<{kind} controls preload=\"metadata\" src=\"{url}\"></{kind}>")
        }
        _ => format!(
            "<p><a download href=\"{url}\">Download {}</a></p>",
            esc(&p.title)
        ),
    })
}
pub fn serve(c: &Ctx, filename: &str, range: &str) -> Result<Response> {
    if filename.len() > 256 || filename.contains('/') || filename.contains("..") {
        return Err(Fault::not_found());
    }
    let (mime,bytes):(String,Vec<u8>)=c.db.query_row("SELECT p.post_mime_type,m.bytes FROM media m JOIN wp_posts p ON p.ID=m.attachment WHERE m.filename=?1 AND p.post_type='attachment' AND p.post_status='inherit' AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)
         UNION ALL SELECT p.post_mime_type,s.bytes FROM media_sizes s JOIN wp_posts p ON p.ID=s.attachment WHERE s.filename=?1 AND p.post_type='attachment' AND p.post_status='inherit' AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)",[filename],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or_else(Fault::not_found)?;
    binary::response(&mime, bytes, range)
}
/// WordPress's /media/{id}/edit creates a new attachment, never edits the source in place.
pub fn edit(c: &Ctx, r: &Http, id: i64) -> Result<Response> {
    let actor = c.require(Role::Author)?;
    let original = posts::get(c.db, "attachment", id)?;
    if !original.editable(actor) || original.status != "inherit" {
        return Err(Fault::denied());
    }
    if !original.mime.starts_with("image/") {
        return Err(Fault::bad("Expected an image attachment."));
    }
    let (filename, alt, raw): (String, String, Vec<u8>) = c.db.query_row(
        "SELECT filename,alt_text,bytes FROM media WHERE attachment=?",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let source = format!("{}/wp-content/uploads/{}", c.base, filename);
    if r.body.text("src", "") != source {
        return Err(Fault::bad(
            "src must be the full image URL from this attachment.",
        ));
    }
    let modifiers = if let Some(items) = r.body.0.get("modifiers") {
        items
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 10)
            .cloned()
            .ok_or_else(|| Fault::bad("Use between one and ten edit modifiers."))?
    } else {
        let mut items = vec![];
        if let Some(flip) = r.body.0.get("flip") {
            items.push(json!({"type":"flip","args":{"flip":flip}}));
        }
        if let Some(angle) = r.body.0.get("rotation") {
            items.push(json!({"type":"rotate","args":{"angle":angle}}));
        }
        if r.body.has("x") {
            let v = &r.body.0;
            items.push(json!({"type":"crop","args":{"left":v.get("x"),"top":v.get("y"),"width":v.get("width"),"height":v.get("height")}}));
        }
        if items.is_empty() {
            return Err(Fault::bad("No image edits specified."));
        }
        items
    };
    let (mut img, format) = decode(&raw, &original.mime)?;
    for step in modifiers {
        let args = &step["args"];
        img = match step["type"].as_str() {
            Some("rotate") => {
                let angle = args["angle"]
                    .as_i64()
                    .ok_or_else(|| Fault::bad("Use an integer rotation angle."))?;
                match angle.rem_euclid(360) {
                    0 => img,
                    90 => img.rotate90(),
                    180 => img.rotate180(),
                    270 => img.rotate270(),
                    _ => return Err(Fault::bad("Only quarter turns are supported.")),
                }
            }
            Some("flip") => {
                let flags = &args["flip"];
                let horizontal = flags["horizontal"].as_bool().unwrap_or(false);
                let vertical = flags["vertical"].as_bool().unwrap_or(false);
                match (horizontal, vertical) {
                    (true, true) => img.rotate180(),
                    (true, false) => img.fliph(),
                    (false, true) => img.flipv(),
                    _ => return Err(Fault::bad("Choose a flip direction.")),
                }
            }
            Some("crop") => {
                let pixels = |key: &str, total: u32| -> Result<u32> {
                    let percent = args[key]
                        .as_f64()
                        .filter(|n| (0.0..=100.0).contains(n))
                        .ok_or_else(|| Fault::bad("Crop uses percentages from 0 to 100."))?;
                    Ok((f64::from(total) * percent / 100.).round() as u32)
                };
                let (w, h) = img.dimensions();
                let (x, y) = (pixels("left", w)?, pixels("top", h)?);
                let (width, height) = (pixels("width", w)?, pixels("height", h)?);
                if width == 0 || height == 0 || x + width > w || y + height > h {
                    return Err(Fault::bad("Crop must fit inside the source image."));
                }
                img.crop_imm(x, y, width, height)
            }
            _ => return Err(Fault::bad("Unknown image modifier.")),
        }
    }
    let mut fields = r.body.clone();
    for (key, value) in [
        ("alt_text", &alt),
        ("caption", &original.excerpt),
        ("description", &original.content),
    ] {
        if !fields.has(key) {
            fields.set(key, value.as_str());
        }
    }
    if !fields.has("post") {
        fields.set("post", original.parent);
    }
    let stem = format!("{}-edited", original.slug);
    let title = format!("{} (edited)", original.title);
    let name = slug(fields.text("slug", &stem));
    if name.is_empty() || fields.text("alt_text", "").len() > 4096 {
        return Err(Fault::bad("Invalid slug or alternative text."));
    }
    let asset = variants(c.db, img, format, &name)?;
    create(c, &fields, asset, &title, name)
}
