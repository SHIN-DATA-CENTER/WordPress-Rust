//! Mirrors the post, revision and autosave controllers' distinct routes.
//! Discovery advertises implemented operations; Allow is specific to the actor.
//! These hints never replace the handlers' own authorization checks.
use super::post_schema;
use crate::{
    error::{Fault, Result},
    posts,
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Resource {
    Collection,
    Item,
    Revisions,
    Revision,
    Autosaves,
    Autosave,
    Restore,
    MediaEdit,
    MediaProcess,
}

use Resource::*;

// The named segments below become the PHP controller's named digit captures in
// the index. Only match digits here, then let the handler validate ID bounds.
const ROUTES: &[(&str, Resource)] = &[
    ("", Collection),
    ("/:id", Item),
    ("/:parent/revisions", Revisions),
    ("/:parent/revisions/:id", Revision),
    ("/:id/autosaves", Autosaves),
    ("/:parent/autosaves/:id", Autosave),
    ("/:parent/revisions/:id/restore", Restore),
    ("/:parent/autosaves/:id/restore", Restore),
];

const MEDIA_PATHS: &[(&str, Resource)] = &[
    ("/:id/edit", MediaEdit),
    ("/:id/post-process", MediaProcess),
];
pub(super) fn kind<'a>(c: &Ctx, ep: &'a str) -> Option<&'a str> {
    if let Some(kind) = posts::type_name(ep) {
        Some(kind)
    } else {
        c.registry.types.contains_key(ep).then_some(ep)
    }
}
fn route_set(kind: &str) -> impl Iterator<Item = (&'static str, Resource)> {
    ROUTES
        .iter()
        .chain(if kind == "attachment" {
            MEDIA_PATHS
        } else {
            &[]
        })
        .copied()
}
fn resolve(kind: &str, parts: &[&str]) -> Option<Resource> {
    route_set(kind).find_map(|(suffix, resource)| {
        let mut actual = parts.iter();
        let matches = suffix.split('/').skip(1).all(|segment| {
            actual.next().is_some_and(|val| {
                if segment.starts_with(':') {
                    !val.is_empty() && val.bytes().all(|v| v.is_ascii_digit())
                } else {
                    *val == segment
                }
            })
        });
        (matches && actual.next().is_none()).then_some(resource)
    })
}

impl Resource {
    fn groups(self) -> &'static [&'static [&'static str]] {
        match self {
            Collection | Autosaves => &[&["GET"], &["POST"]],
            Item => &[&["GET"], &["POST", "PUT", "PATCH"], &["DELETE"]],
            Revisions => &[&["GET"]],
            // DELETE on a private working copy and explicit POST restoration
            // are extensions used by this port's editor.
            Revision | Autosave => &[&["GET"], &["DELETE"]],
            Restore | MediaEdit | MediaProcess => &[&["POST"]],
        }
    }

    fn methods(self) -> impl Iterator<Item = &'static str> {
        self.groups().iter().flat_map(|group| group.iter().copied())
    }

    fn describe(self, c: &Ctx, kind: &str, help: bool) -> Value {
        let mut route = json!({
            "namespace":"wp/v2",
            "methods":self.methods().collect::<Vec<_>>(),
            "endpoints":self.groups().iter().map(|group| json!({
                "methods":group, "args":post_schema::arguments(kind,self,group[0]),
            })).collect::<Vec<_>>(),
        });
        if kind != "attachment"
            && matches!(self, Collection | Item)
            && let Some(entries) = route["endpoints"].as_array_mut()
        {
            for entry in entries.iter_mut().skip(1) {
                entry["allow_batch"] = json!({"v1":true});
            }
        }
        if self == Collection {
            route["_links"] = json!({"self":[{"href":format!("{}/wp-json/wp/v2/{}", c.base,posts::endpoint(kind))}]});
        }
        if help {
            route["schema"] = post_schema::schema(kind, self);
        }
        post_schema::details(c, kind, self, &mut route);
        route
    }

    // No rendering, deserialization of private content or mutation to determine
    // permissions. Use the same Post policy as GET, update and deletion.
    fn allowed(self, c: &Ctx, r: &Http, kind: &str, parts: &[&str]) -> Result<Vec<&'static str>> {
        let all = || self.methods().collect::<Vec<_>>();
        let edit = r.q.text("context", "view") == "edit";
        if self == Collection {
            return Ok(if c.at_least(posts::editable_kind(kind)) {
                all()
            } else if edit || matches!(kind, "wp_block" | "wp_navigation") {
                vec![]
            } else {
                vec!["GET"]
            });
        }
        // A completed write or history read already checked edit permission.
        // Never add another fallible database operation after committing a write.
        if !r.read() || self != Item && r.method != Method::OPTIONS {
            return Ok(all());
        }
        if r.method != Method::OPTIONS && c.user.is_none() {
            return Ok(vec!["GET"]);
        }
        let Ok(id) = parts[0].parse::<i64>() else {
            return Ok(vec![]);
        };
        let item =
            c.db.query_row(
                "SELECT post_author,post_status,post_mime_type FROM wp_posts WHERE ID=? AND post_type=?",
                params![id, kind],
                |row| {
                    Ok(posts::Post {
                        id,
                        kind: kind.to_owned(),
                        author: row.get(0)?,
                        status: row.get(1)?,
                        mime:row.get(2)?,
                        ..Default::default()
                    })
                },
            )
            .optional()?;
        let Some(item) = item else { return Ok(vec![]) };
        let Some(actor) = c.user.as_ref().filter(|a| item.editable(a)) else {
            return Ok(if self == Item && !edit && item.visible(c) {
                vec!["GET"]
            } else {
                vec![]
            });
        };
        if matches!(self, MediaEdit | MediaProcess)
            && (item.status != "inherit" || !item.mime.starts_with("image/"))
        {
            return Ok(vec![]);
        }
        if let Some(child) = parts.get(2) {
            let Ok(child) = child.parse::<i64>() else {
                return Ok(vec![]);
            };
            let exists:bool = c.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM revisions WHERE id=?1 AND post_id=?2 AND autosave=?3 AND (NOT ?3 OR author=?4))",
                params![child,id,parts[1]=="autosaves",actor.id], |row|row.get(0),
            )?;
            if !exists {
                return Ok(vec![]);
            }
        }
        Ok(all())
    }
}

pub(super) fn register(c: &Ctx, kind: &str, help: bool, routes: &mut Value) {
    let base = posts::endpoint(kind);
    for (suffix, resource) in route_set(kind) {
        let path = suffix
            .replace(":id", r"(?P<id>[\d]+)")
            .replace(":parent", r"(?P<parent>[\d]+)");
        routes[format!("/wp/v2/{base}{path}")] = resource.describe(c, kind, help);
    }
}

pub(super) fn route(c: &Ctx, r: &Http, kind: &str, parts: &[&str]) -> Result<Response> {
    let Some(resource) = resolve(kind, parts) else {
        // rest_handle_options_request returns an empty array for an unmatched path.
        return if r.method == Method::OPTIONS {
            Ok(ok(json!([])))
        } else {
            Err(Fault::not_found())
        };
    };
    let mut response = if r.method == Method::OPTIONS {
        ok(r.q.project(resource.describe(c, kind, true))?)
    } else {
        let method = if r.method == Method::HEAD {
            "GET"
        } else {
            r.method.as_str()
        };
        if !resource.methods().any(|m| m == method) {
            return Err(Fault::not_found());
        }
        posts::route(c, r, kind, parts)?
    };
    let allowed = resource.allowed(c, r, kind, parts)?;
    if !allowed.is_empty() {
        response.headers_mut().insert(
            header::ALLOW,
            HeaderValue::from_str(&allowed.join(", ")).map_err(Fault::internal)?,
        );
    }
    Ok(response)
}
