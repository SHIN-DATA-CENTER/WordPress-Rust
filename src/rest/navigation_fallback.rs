//! Read-only fallback lookup. The upstream controller can create a new post
//! on GET. The native editor only returns an existing, unprotected menu.
use super::Selection;
use crate::{
    auth::Role,
    error::{Fault, Result},
    posts,
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, StatusCode, header},
    response::Response,
};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

pub(super) const PATH: &str = "/wp-block-editor/v1/navigation-fallback";
pub(super) fn describe(help: bool) -> Value {
    let mut value = json!({"namespace":"wp-block-editor/v1","methods":["GET"],"endpoints":[{"methods":["GET"],
        "args":{"context":{"type":"string","default":"view","enum":["view","embed","edit"]}}}]});
    if help {
        value["schema"] = json!({"$schema":"http://json-schema.org/draft-04/schema#","title":"navigation-fallback","type":"object",
            "properties":{"id":{"type":"integer","context":["view","edit","embed"],"readonly":true}}});
    }
    value
}
fn lookup(c: &Ctx, r: &Http) -> Result<Value> {
    r.q.only("context", &["view", "edit", "embed"], "view")?;
    // Keep the lookup and optional representation on the same snapshot.
    let snapshot = c.db.unchecked_transaction()?;
    let id: i64 = snapshot
        .query_row(
            "SELECT ID FROM wp_posts AS n WHERE post_type='wp_navigation' AND post_status='publish'
         AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=n.ID)
         ORDER BY post_date DESC,ID DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| {
            Fault(
                StatusCode::NOT_FOUND,
                "no_fallback_menu",
                "No fallback menu found.".into(),
            )
        })?;
    let mut data = json!({"id":id,"_links":{"self":[{"href":format!("{}/wp-json/wp/v2/navigation/{id}",c.base),"embeddable":true}]}});
    if Selection::from_query(&r.q)?.relation("self") {
        let menu = posts::get(c.db, "wp_navigation", id)?;
        data["_embedded"] = json!({"self":[menu.representation(c,false,&Selection::brief())?]});
    }
    snapshot.commit()?;
    Ok(data)
}

pub(super) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    if !r.read() {
        return Err(Fault::not_found());
    }
    let allowed = c.at_least(Role::Editor);
    let data = if r.method == Method::OPTIONS {
        describe(true)
    } else if allowed {
        lookup(c, r)?
    } else {
        return Err(Fault(
            if c.user.is_some() {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::UNAUTHORIZED
            },
            "rest_cannot_create",
            "You cannot manage navigation menus.".into(),
        ));
    };
    let mut response = ok(r.q.project(data)?);
    if allowed {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
    }
    Ok(response)
}
