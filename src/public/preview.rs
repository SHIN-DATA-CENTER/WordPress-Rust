//! A private in-memory rendering of the editor's unsaved text. The PHP
//! preview workflow saves a draft/autosave; this endpoint never does.
use super::{Ctx, Data, Fault, HeaderValue, Http, Response, Result};
use crate::posts;
use axum::http::Method;

pub(crate) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    if r.method != Method::POST || !r.q.0.is_empty() {
        return Err(Fault::not_found());
    }
    let actor = c.actor()?;
    if actor.application {
        return Err(Fault::denied());
    }
    if r.body.0.keys().any(|key| {
        !matches!(
            key.as_str(),
            "_wpnonce"
                | "post_type"
                | "id"
                | "version"
                | "title"
                | "content"
                | "excerpt"
                | "template"
                | "footnotes"
                | "page"
        )
    }) {
        return Err(Fault::bad(
            "Only preview text, footnotes, template and page selection are accepted.",
        ));
    }
    let tx = c.db.unchecked_transaction()?;
    let mut page = posts::preview_record(c, &r.body)?;
    let static_home =
        page.kind == "page" && page.id > 0 && c.opt("show_on_front", "posts")? == "page";
    let view = if static_home && c.opt("page_on_front", "0")? == page.id.to_string() {
        "front-static"
    } else if static_home && c.opt("page_for_posts", "0")? == page.id.to_string() {
        return Err(Fault::bad(
            "The posts page displays an archive, not this page's text.",
        ));
    } else if page.kind == "page" {
        "page"
    } else {
        "single"
    };
    // Do not advertise a public alternate or a comment form for an unsaved copy.
    page.status = "draft".into();
    let mut query = Data::default();
    if r.body.has("page") {
        query.set("page", r.body.number("page", 1)?);
    }
    let mut response = super::render_singular(c, &page, view, &query, None, true)?;
    tx.commit()?;
    let headers = response.headers_mut();
    headers.insert(
        "cache-control",
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow, noarchive"),
    );
    headers.insert("content-security-policy",HeaderValue::from_static("default-src 'none'; style-src 'self'; img-src 'self'; media-src 'self'; font-src 'self'; script-src 'none'; connect-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"));
    Ok(response)
}
