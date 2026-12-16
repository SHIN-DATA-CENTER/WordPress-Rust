//! A same-site, read-only subset of the link inspector. Resolve permalinks
//! directly rather than requesting a supplied URL, even on the local network.
use super::{Ctx, Fault, HeaderValue, Http, Response, Result, Role, Value, json, ok};
use crate::{data::plain_html, media, oembed};
use axum::http::{Method, StatusCode, header};

pub(super) const PATH: &str = "/wp-block-editor/v1/url-details";

pub(super) fn describe(help: bool) -> Value {
    let mut v = json!({"namespace":"wp-block-editor/v1","methods":["GET"],"endpoints":[{"methods":["GET"],
        "args":{"url":{"type":"string","format":"uri","required":true,"maxLength":4096,
        "description":"A published post or page URL from this site."}}}]});
    if help {
        let mut props = json!({});
        for key in ["title", "description", "icon", "image"] {
            props[key] = json!({"type":"string","readonly":true,"context":["view","edit","embed"]});
            if matches!(key, "icon" | "image") {
                props[key]["format"] = json!("uri");
            }
        }
        v["schema"] = json!({"$schema":"http://json-schema.org/draft-04/schema#","title":"url-details","type":"object","properties":props});
    }
    v
}

fn read(c: &Ctx, r: &Http) -> Result<Value> {
    let raw = r.q.required("url", 4096)?;
    let snapshot = c.db.unchecked_transaction()?;
    // Use identical visibility and local URL rules to the oEmbed provider.
    // Never borrow the caller's edit access to generate a shareable card.
    let post = oembed::locate(c, raw)?.ok_or_else(|| {
        Fault(
            StatusCode::NOT_FOUND,
            "rest_invalid_url",
            "No public article at this site URL.".into(),
        )
    })?;
    let mut brand = json!({});
    media::branding::describe(c, &mut brand, true)?;
    let image = media::public_image(c, post.featured)?
        .map(|img| format!("{}/wp-content/uploads/{}", c.base, img.filename))
        .unwrap_or_default();
    // Use text-only representations, not dynamic block rendering, HTML from
    // an external source, custom metadata or private links/author identity.
    let description = plain_html(&post.summary())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(320)
        .collect::<String>();
    let title = plain_html(&post.title)
        .chars()
        .take(512)
        .collect::<String>();
    let data = json!({"title":title,"description":description,"image":image,"icon":brand["site_icon_url"]});
    snapshot.commit()?;
    Ok(data)
}

pub(super) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    if !r.read() {
        return Err(Fault::not_found());
    }
    let allowed = c.at_least(Role::Contributor);
    let value = if r.method == Method::OPTIONS {
        describe(true)
    } else if allowed {
        read(c, r)?
    } else {
        return Err(Fault(
            if c.user.is_some() {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::UNAUTHORIZED
            },
            "rest_cannot_view_url_details",
            "You need permission to edit posts to see URL details.".into(),
        ));
    };
    let mut response = ok(r.q.project(value)?);
    if allowed {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
    }
    Ok(response)
}
