//! Non-image media: allow only explicit families, validate a minimum file
//! structure, keep stored bytes opaque and never select a decoder or program.
use crate::error::{Fault, Result};
use crate::{data::Data, web::content};
use axum::{
    body::Bytes,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
pub const LIMIT: usize = 10 * 1024 * 1024;

pub struct MultipartFile {
    pub filename: String,
    pub mime: String,
    pub bytes: Bytes,
    pub fields: Data,
}
pub async fn multipart(bytes: Bytes, ctype: &str) -> Result<MultipartFile> {
    let boundary =
        multer::parse_boundary(ctype).map_err(|_| Fault::bad("Invalid multipart boundary."))?;
    if boundary.is_empty() || boundary.len() > 70 {
        return Err(Fault::bad("Invalid multipart boundary."));
    }
    let stream = futures_util::stream::once(async move { Ok::<Bytes, std::io::Error>(bytes) });
    let limits = multer::SizeLimit::new()
        .whole_stream((LIMIT + 128 * 1024) as u64)
        .per_field(64 * 1024)
        .for_field("file", LIMIT as u64);
    let mut parts = multer::Multipart::with_constraints(
        stream,
        boundary,
        multer::Constraints::new().size_limit(limits),
    );
    let fail = |_: multer::Error| Fault::bad("Malformed or oversized upload.");
    let mut fields = Data::default();
    let mut file = None;
    while let Some(field) = parts.next_field().await.map_err(fail)? {
        let name = field.name().unwrap_or_default().to_string();
        if name == "file" {
            if file.is_some() {
                return Err(Fault::bad("Upload one file per request."));
            }
            let filename = field
                .file_name()
                .ok_or_else(|| Fault::bad("Missing filename."))?
                .to_string();
            let mime = field
                .content_type()
                .ok_or_else(|| Fault::bad("Missing media type."))?
                .essence_str()
                .to_string();
            file = Some((filename, mime, field.bytes().await.map_err(fail)?));
        } else if matches!(
            name.as_str(),
            "title"
                | "alt_text"
                | "description"
                | "caption"
                | "slug"
                | "post"
                | "author"
                | "comment_status"
                | "_wpnonce"
        ) {
            if fields.has(&name) || field.file_name().is_some() {
                return Err(Fault::bad("Unexpected form field."));
            }
            let raw = field.bytes().await.map_err(fail)?;
            fields.set(
                &name,
                std::str::from_utf8(&raw).map_err(|_| Fault::bad("A form field is not UTF-8."))?,
            );
        } else {
            return Err(Fault::bad("Unsupported multipart field."));
        }
    }
    let (filename, mime, bytes) = file.ok_or_else(|| Fault::bad("Expected the file field."))?;
    Ok(MultipartFile {
        filename,
        mime,
        bytes,
        fields,
    })
}
fn mp4(input: &[u8]) -> bool {
    let mut pos = 0;
    let mut moov = false;
    let mut mdat = false;
    for _ in 0..2048 {
        if pos == input.len() {
            return moov && mdat;
        }
        let Some(header) = input.get(pos..pos + 8) else {
            return false;
        };
        let size = u32::from_be_bytes(header[0..4].try_into().unwrap()) as usize;
        let kind = &header[4..8];
        if size < 8 || size > input.len() - pos {
            return false;
        }
        if pos == 0 && (kind != b"ftyp" || size < 16) {
            return false;
        }
        moov |= kind == b"moov" && size > 8;
        mdat |= kind == b"mdat" && size > 8;
        pos += size;
    }
    false
}
fn mp3(input: &[u8]) -> bool {
    let offset = if input.starts_with(b"ID3") {
        if input.len() < 10 || input[6..10].iter().any(|b| b & 128 != 0) {
            return false;
        }
        10 + input[6..10]
            .iter()
            .fold(0usize, |acc, x| acc * 128 + *x as usize)
    } else {
        0
    };
    input.get(offset..offset + 4).is_some_and(|frame| {
        frame[0] == 255 && frame[1] & 0xe6 == 0xe2 && frame[2] & 0xf0 != 0xf0 && frame[2] & 12 != 12
    })
}
pub fn identify(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() < 16 || bytes.len() > LIMIT {
        return None;
    }
    let head = &bytes[..bytes.len().min(256)];
    if bytes.starts_with(b"%PDF-")
        && bytes[bytes.len().saturating_sub(1024)..]
            .windows(5)
            .any(|s| s == b"%%EOF")
    {
        return Some(("application/pdf", "pdf"));
    }
    if bytes.len() >= 44
        && bytes.starts_with(b"RIFF")
        && bytes.get(8..16) == Some(b"WAVEfmt ")
        && head.windows(4).any(|s| s == b"data")
    {
        return Some(("audio/wav", "wav"));
    }
    if bytes.starts_with(b"OggS\0")
        && (head.windows(8).any(|s| s == b"OpusHead") || head.windows(6).any(|s| s == b"vorbis"))
    {
        return Some(("audio/ogg", "ogg"));
    }
    if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) && head.windows(4).any(|s| s == b"webm") {
        return Some(("video/webm", "webm"));
    }
    if bytes[4..8] == *b"ftyp" && mp4(bytes) {
        return Some(("video/mp4", "mp4"));
    }
    if mp3(bytes) {
        return Some(("audio/mpeg", "mp3"));
    }
    None
}
pub fn allowed(s: &str) -> Option<&'static str> {
    [
        "image/jpeg",
        "image/png",
        "image/webp",
        "image/gif",
        "application/pdf",
        "audio/wav",
        "audio/ogg",
        "audio/mpeg",
        "video/mp4",
        "video/webm",
    ]
    .into_iter()
    .find(|x| *x == s)
}
fn range(value: &str, len: usize) -> Option<(usize, usize)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    if len == 0 || !start.bytes().chain(end.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    if start.is_empty() {
        let count = end.parse::<usize>().ok()?.min(len);
        return (count > 0).then_some((len - count, len - 1));
    }
    let a = start.parse::<usize>().ok()?;
    let b = if end.is_empty() {
        len - 1
    } else {
        end.parse::<usize>().ok()?.min(len - 1)
    };
    (a <= b).then_some((a, b))
}
fn header_value(s: &str) -> Result<HeaderValue> {
    HeaderValue::from_str(s).map_err(Fault::internal)
}
pub fn response(mime: &str, bytes: Vec<u8>, range_header: &str) -> Result<Response> {
    let ty = allowed(mime).ok_or_else(Fault::not_found)?;
    let len = bytes.len();
    let (mut reply, count) = if range_header.is_empty() {
        (content(ty, bytes), len)
    } else if let Some((a, b)) = range(range_header, len) {
        let mut r = content(ty, Bytes::from(bytes).slice(a..=b));
        *r.status_mut() = StatusCode::PARTIAL_CONTENT;
        r.headers_mut().insert(
            header::CONTENT_RANGE,
            header_value(&format!("bytes {a}-{b}/{len}"))?,
        );
        (r, b - a + 1)
    } else {
        let mut r = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        r.headers_mut().insert(
            header::CONTENT_RANGE,
            header_value(&format!("bytes */{len}"))?,
        );
        return Ok(r);
    };
    let h = reply.headers_mut();
    h.insert(header::CONTENT_LENGTH, header_value(&count.to_string())?);
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'; frame-ancestors 'none'"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static(if ty == "application/pdf" {
            "attachment; filename=\"document.pdf\""
        } else {
            "inline"
        }),
    );
    Ok(reply)
}
