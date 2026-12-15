//! Local oEmbed provider. A preview is always eligible on its own at the
//! selected site. Resolution is read-only and never initiates a network fetch.
use crate::{
    blocks::Block,
    data::{esc, plain_html, positive},
    error::{Fault, Result},
    media, permalink,
    posts::{self, Post},
    web::{Ctx, Http, content, ok},
    wxr::tag,
};
use axum::{
    http::{HeaderValue, Method, StatusCode},
    response::Response,
};
use percent_encoding::percent_decode_str;
use regex::Regex;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::sync::LazyLock;
use url::Url;

const NS: &str = "oembed/1.0";
pub(crate) const PATH: &str = "/oembed/1.0/embed";
pub(crate) fn describe() -> Value {
    json!({"namespace":NS,"methods":["GET"],"endpoints":[{"methods":["GET"],"args":{
        "url":{"required":true,"type":"string","format":"uri"},
        "format":{"default":"json","required":false},
        "maxwidth":{"default":600,"required":false}
    }}]})
}
fn eligible(c: &Ctx, p: &Post) -> bool {
    p.status == "publish"
        && !p.protected
        && matches!(p.kind.as_str(), "post" | "page")
        && c.registry.public(&p.kind)
}
pub(crate) fn discovery(c: &Ctx, article: Option<&Post>) -> Result<String> {
    let Some(p) = article.filter(|p| eligible(c, p)) else {
        return Ok(String::new());
    };
    let encoded = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("url", &p.link(c)?)
        .finish();
    let href = esc(&format!("{}/wp-json{PATH}?{encoded}", c.base));
    Ok(format!(
        r#"<link rel="alternate" type="application/json+oembed" title="oEmbed (JSON)" href="{href}"><link rel="alternate" type="text/xml+oembed" title="oEmbed (XML)" href="{href}&amp;format=xml">"#
    ))
}

fn invalid() -> Fault {
    Fault(
        StatusCode::NOT_FOUND,
        "oembed_invalid_url",
        "Not Found".into(),
    )
}
/// Parse an absolute URL with the exact configured origin and site prefix.
/// Do not traverse subsites, old-path redirects, archives or external URLs.
fn locate(c: &Ctx, raw: &str) -> Result<Option<Post>> {
    if raw.len() > 4096 || raw.contains('\\') || raw.chars().any(char::is_control) {
        return Ok(None);
    }
    let Ok(url) = Url::parse(raw) else {
        return Ok(None);
    };
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || format!("{}{}", url.origin().ascii_serialization(), c.prefix) != c.base
    {
        return Ok(None);
    }
    let Some(path) = url
        .path()
        .strip_prefix(&c.prefix)
        .and_then(|s| s.strip_prefix('/'))
    else {
        return Ok(None);
    };
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.starts_with('/') || path.contains("//") || path.split('/').count() > 64 {
        return Ok(None);
    }
    let p = if path.is_empty() {
        let mut pairs = url.query_pairs();
        let (kind, id) = if let Some((key, id)) = pairs.next() {
            let kind = match key.as_ref() {
                "p" => "post",
                "page_id" => "page",
                _ => return Ok(None),
            };
            if pairs.next().is_some() {
                return Ok(None);
            }
            (kind, id.into_owned())
        } else if c.opt("show_on_front", "posts")? == "page" {
            ("page", c.opt("page_on_front", "0")?)
        } else {
            return Ok(None);
        };
        let Ok(id) = positive(&id) else {
            return Ok(None);
        };
        match posts::get(c.db, kind, id) {
            Ok(p) => p,
            Err(Fault(StatusCode::NOT_FOUND, _, _)) => return Ok(None),
            Err(e) => return Err(e),
        }
    } else {
        if url.query().is_some() {
            return Ok(None);
        }
        let Ok(decoded) = percent_decode_str(path).decode_utf8() else {
            return Ok(None);
        };
        if decoded.split('/').count() != path.split('/').count()
            || decoded.contains(['\\', '\0', '?', '#'])
            || decoded.split('/').next() == Some("sites")
        {
            return Ok(None);
        }
        let Some((p, false)) = permalink::resolve(c, &decoded)? else {
            return Ok(None);
        };
        p
    };
    if !eligible(c, &p)
        || p.kind == "page"
            && c.opt("show_on_front", "posts")? == "page"
            && c.opt("page_for_posts", "0")? == p.id.to_string()
    {
        return Ok(None);
    }
    Ok(Some(p))
}

/// Static HTML is usable as a quotation even for consumers that do not
/// support iframes. Never include the body, execute other blocks, embed a
/// nonce/interactive control, or change the site's framing policy.
fn quote(c: &Ctx, p: &Post, site: &str) -> Result<String> {
    let title = if p.title.trim().is_empty() {
        site
    } else {
        p.title.as_str()
    };
    Ok(format!(
        r#"<blockquote class="wp-embedded-content"><p><a href="{}">{}</a></p><cite><a href="{}">{}</a></cite></blockquote>"#,
        esc(&p.link(c)?),
        esc(title).replace('[', "&#91;"),
        esc(&c.base),
        esc(site).replace('[', "&#91;")
    ))
}

fn payload(c: &Ctx, p: &Post, width: u64) -> Result<Value> {
    let provider = c.opt("blogname", "WordPress")?;
    let byline =
        c.db.query_row(
            "SELECT substr(display_name,1,250),user_nicename FROM wp_users WHERE ID=?",
            [p.author],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    let (name, by) = if let Some((name, slug)) =
        byline.filter(|(name, slug)| !name.is_empty() && !slug.is_empty())
    {
        (name, permalink::archive_url(c, "author", &slug))
    } else {
        (provider.clone(), c.base.clone())
    };
    let mut item = json!({"version":"1.0","type":"rich","title":p.title,"provider_name":provider,
        "provider_url":c.base,"author_name":name,"author_url":by,
        "width":width,"height":(width*9).div_ceil(16).max(200),"html":quote(c,p,&provider)?});
    if let Some(image) = media::public_image(c, p.featured)? {
        item["thumbnail_url"] = json!(format!("{}/wp-content/uploads/{}", c.base, image.filename));
        item["thumbnail_width"] = json!(image.width);
        item["thumbnail_height"] = json!(image.height);
    }
    Ok(item)
}
fn xml(data: &Value) -> Response {
    let mut body = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<oembed>\n".to_owned();
    // Only fixed provider metadata keys can become element names.
    if let Some(fields) = data.as_object() {
        for (k, v) in fields {
            if let Some(text) = v.as_str() {
                tag(&mut body, k, text);
            } else if let Some(n) = v.as_u64() {
                tag(&mut body, k, n);
            }
        }
    }
    body.push_str("</oembed>\n");
    content("text/xml; charset=utf-8", body)
}
pub(crate) fn route(c: &Ctx, r: &Http, namespace: bool) -> Result<Response> {
    if !r.read() {
        return Err(Fault::not_found());
    }
    if namespace {
        return Ok(ok(r
            .q
            .project(json!({"namespace":NS,"routes":{(PATH):describe()}}))?));
    }
    let mut response = if r.method == Method::OPTIONS {
        ok(describe())
    } else {
        let url = r.q.required("url", 4096)?;
        let p = locate(c, url)?.ok_or_else(invalid)?;
        let width = r.q.number("maxwidth", 600)?.unsigned_abs().clamp(200, 600);
        let result = r.q.project(payload(c, &p, width)?)?;
        if r.q.text("format", "json") == "xml" {
            xml(&result)
        } else {
            ok(result)
        }
    };
    response
        .headers_mut()
        .insert("allow", HeaderValue::from_static("GET"));
    Ok(response)
}

pub(crate) fn local_card(c: &Ctx, url: &str) -> Result<Option<String>> {
    let Some(p) = locate(c, url)? else {
        return Ok(None);
    };
    Ok(Some(quote(c, &p, &c.opt("blogname", "WordPress")?)?))
}

static CAPTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<figcaption(?:\s[^>]*)?>(.*?)</figcaption\s*>").unwrap());
pub(crate) fn block(c: &Ctx, attrs: &Value, inner: &[Block]) -> Result<Option<String>> {
    let Some(url) = attrs["url"].as_str() else {
        return Ok(None);
    };
    let Some(card) = local_card(c, url)? else {
        return Ok(None);
    };
    let saved = match inner {
        [Block::Text(raw)] if raw.len() <= 16384 => CAPTION
            .captures(raw)
            .and_then(|m| m.get(1))
            .map(|m| m.as_str()),
        _ => None,
    };
    let caption = saved
        .or_else(|| attrs["caption"].as_str())
        .filter(|s| s.len() <= 4096)
        .map(plain_html)
        .unwrap_or_default()
        .replace('[', "&#91;");
    let caption = if caption.trim().is_empty() {
        String::new()
    } else {
        format!("<figcaption>{caption}</figcaption>")
    };
    Ok(Some(format!(
        r#"<figure class="wp-block-embed is-provider-wordpress">{card}{caption}</figure>"#
    )))
}
