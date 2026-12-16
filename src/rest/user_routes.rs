//! Supported user operations are route-specific. The discovery schema describes
//! the native surface; Allow also reflects this request's actor and visibility.
use crate::{
    auth::Role,
    error::{Fault, Result},
    users::{
        self,
        collection::{self, CAPS, ROLES},
    },
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq)]
enum Route {
    Users,
    Item,
    Me,
    Keys,
    Key,
    Introspect,
}
const ROUTES: &[(Route, &str)] = &[
    (Route::Users, r"/wp/v2/users"),
    (Route::Item, r"/wp/v2/users/(?P<id>[\d]+)"),
    (Route::Me, r"/wp/v2/users/me"),
    (
        Route::Keys,
        r"/wp/v2/users/(?P<user_id>(?:[\d]+|me))/application-passwords",
    ),
    (
        Route::Introspect,
        r"/wp/v2/users/(?P<user_id>(?:[\d]+|me))/application-passwords/introspect",
    ),
    (
        Route::Key,
        r"/wp/v2/users/(?P<user_id>(?:[\d]+|me))/application-passwords/(?P<uuid>[\w\-]+)",
    ),
];
impl Route {
    fn groups(self) -> &'static [&'static [&'static str]] {
        match self {
            Self::Users => &[&["GET"], &["POST"]],
            Self::Keys => &[&["GET"], &["POST"], &["DELETE"]],
            Self::Item | Self::Key => &[&["GET"], &["POST", "PUT", "PATCH"], &["DELETE"]],
            // Native policy never lets an account delete itself.
            Self::Me => &[&["GET"], &["POST", "PUT", "PATCH"]],
            Self::Introspect => &[&["GET"]],
        }
    }
    fn describe(self, c: &Ctx, help: bool) -> Value {
        let groups = self.groups();
        let mut output = json!({
            "namespace":"wp/v2","methods":groups.iter().flat_map(|g|g.iter().copied()).collect::<Vec<_>>(),
            "endpoints":groups.iter().map(|g|json!({"methods":g,"args":self.args(c,g[0])})).collect::<Vec<_>>()
        });
        if matches!(self, Self::Users | Self::Me) {
            let suffix = if self == Self::Users { "" } else { "/me" };
            output["_links"] =
                json!({"self":[{"href":format!("{}/wp-json/wp/v2/users{suffix}",c.base)}]});
        }
        if help {
            output["schema"] = if matches!(self, Self::Keys | Self::Key | Self::Introspect) {
                key_schema()
            } else {
                schema()
            };
        }
        output
    }
    fn args(self, c: &Ctx, method: &str) -> Value {
        if matches!(self, Self::Keys | Self::Key | Self::Introspect) {
            return if method == "POST" {
                json!({"name":{"type":"string","required":self==Self::Keys,"maxLength":128,"minLength":1},
                       "app_id":{"type":"string","oneOf":[{"format":"uuid"},{"enum":[""]}]}})
            } else if method == "GET" {
                json!({"context":{"type":"string","enum":["view","edit","embed"],"default":"view"}})
            } else {
                json!({})
            };
        }
        if method == "DELETE" {
            return json!({"force":{"type":"boolean","default":false},"reassign":{"type":"integer","minimum":1,"required":true},
                "wpr_review":{"type":"string","pattern":"^[0-9a-f]{64}$"},"wpr_discard_private":{"type":"boolean","default":false}});
        }
        let roles = ROLES.iter().map(|r| r.as_str()).collect::<Vec<_>>();
        if method != "GET" {
            let create = self == Self::Users;
            let mut args = json!({
                "name":{"type":"string","maxLength":250},"email":{"type":"string","format":"email","required":create},
                "password":{"type":"string","minLength":12,"required":create},
                "roles":{"type":"array","minItems":1,"maxItems":1,"items":{"type":"string","enum":roles}},
                "locale":{"type":"string","enum":["","en_US","ja"]}
            });
            for field in [
                "first_name",
                "last_name",
                "nickname",
                "slug",
                "url",
                "description",
            ] {
                args[field] = json!({"type":"string"});
            }
            if create {
                args["username"] = json!({"type":"string","required":true,"maxLength":60})
            } else {
                args["current_password"] = json!({"type":"string","required":false});
                args["wpr_expected_role"] = json!({"type":"string","enum":roles,"required":false});
            }
            return args;
        }
        let mut args =
            json!({"context":{"type":"string","enum":["view","embed","edit"],"default":"view"}});
        if self == Self::Item {
            args["wpr_reassign"] = json!({"type":"integer","minimum":1,"required":false,"description":"Preview local content reassignment as an administrator in edit context."});
        }
        if self == Self::Users {
            let additional = json!({
                "page":{"type":"integer","minimum":1,"default":1},
                "per_page":{"type":"integer","minimum":1,"maximum":100,"default":10},
                "offset":{"type":"integer","minimum":0},
                "search":{"type":"string","maxLength":500},
                "search_columns":{"type":"array","items":{"type":"string","enum":["email","name","id","username","slug"]}},
                "order":{"type":"string","default":"asc","enum":["asc","desc"]},
                "orderby":{"type":"string","default":"name","enum":["id","include","name","registered_date","slug","include_slugs","email","url"]},
                "slug":{"type":"array","items":{"type":"string"}},
                "roles":{"type":"array","items":{"type":"string","enum":roles}},
                "capabilities":{"type":"array","items":{"type":"string","enum":CAPS.iter().map(|(key,_)|key).collect::<Vec<_>>()}},
                "who":{"type":"string","enum":["authors"]},
                "has_published_posts":{"type":["boolean","array"],"items":{"type":"string","enum":c.registry.public_types()}}
            });
            args.as_object_mut()
                .unwrap()
                .extend(additional.as_object().unwrap().clone());
            for field in ["include", "exclude"] {
                args[field] = json!({"type":"array","items":{"type":"integer","minimum":1}});
            }
        }
        args
    }
}
fn schema() -> Value {
    let mut props = json!({});
    for (name, kind) in [
        ("id", "integer"),
        ("name", "string"),
        ("slug", "string"),
        ("url", "string"),
        ("link", "string"),
        ("description", "string"),
        ("avatar_urls", "object"),
        ("meta", "object"),
        ("username", "string"),
        ("first_name", "string"),
        ("last_name", "string"),
        ("nickname", "string"),
        ("locale", "string"),
        ("wpr_locale_preference", "string"),
        ("wpr_account_kind", "string"),
        ("wpr_reassignment", "object"),
        ("email", "string"),
        ("registered_date", "string"),
        ("roles", "array"),
        ("capabilities", "object"),
        ("extra_capabilities", "object"),
    ] {
        let contexts = match name {
            "id" | "name" | "slug" | "url" | "link" | "description" | "avatar_urls" => {
                json!(["view", "embed", "edit"])
            }
            "meta" => json!(["view", "edit"]),
            _ => json!(["edit"]),
        };
        props[name] = json!({"type":kind,"context":contexts});
        if matches!(
            name,
            "id" | "link"
                | "avatar_urls"
                | "meta"
                | "wpr_locale_preference"
                | "wpr_account_kind"
                | "wpr_reassignment"
                | "registered_date"
                | "capabilities"
                | "extra_capabilities"
        ) {
            props[name]["readonly"] = json!(true);
        }
    }
    props["roles"]["items"] =
        json!({"type":"string","enum":ROLES.iter().map(|r|r.as_str()).collect::<Vec<_>>()});
    props["capabilities"]["properties"] = json!({});
    for &(key, _) in CAPS {
        props["capabilities"]["properties"][key] = json!({"type":"boolean","readonly":true});
    }
    props["capabilities"]["additionalProperties"] = json!(false);
    props["extra_capabilities"]["properties"] = json!({});
    for role in ROLES {
        props["extra_capabilities"]["properties"][role.as_str()] =
            json!({"type":"boolean","readonly":true});
    }
    props["extra_capabilities"]["additionalProperties"] = json!(false);
    props["password"] =
        json!({"type":"string","context":[],"description":"Write only. Never returned."});
    json!({"$schema":"http://json-schema.org/draft-04/schema#","title":"user","type":"object","properties":props})
}
fn key_schema() -> Value {
    json!({"$schema":"http://json-schema.org/draft-04/schema#","title":"application-password","type":"object","properties":{
        "uuid":{"type":"string","format":"uuid","readonly":true,"context":["view","edit","embed"]},
        "app_id":{"type":"string","oneOf":[{"format":"uuid"},{"enum":[""]}],"context":["view","edit","embed"]},
        "name":{"type":"string","minLength":1,"maxLength":128,"context":["view","edit","embed"]},
        "created":{"type":"string","format":"date-time","readonly":true,"context":["view","edit"]},
        "last_used":{"type":["string","null"],"format":"date-time","readonly":true,"context":["view","edit"]},
        "last_ip":{"type":["string","null"],"readonly":true,"context":["view","edit"],"description":"No IP is recorded. Always null."},
        "password":{"type":"string","readonly":true,"context":["edit"],"description":"Returned only on creation."}
    }})
}
pub(super) fn register(c: &Ctx, help: bool, routes: &mut Value) {
    for &(route, name) in ROUTES {
        routes[name] = route.describe(c, help);
    }
}
fn classify(parts: &[&str]) -> Option<Route> {
    let valid = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    match parts {
        [] => Some(Route::Users),
        ["me"] => Some(Route::Me),
        [id] if valid(id) => Some(Route::Item),
        [id, "application-passwords"] if *id == "me" || valid(id) => Some(Route::Keys),
        [id, "application-passwords", "introspect"] if *id == "me" || valid(id) => {
            Some(Route::Introspect)
        }
        [id, "application-passwords", key]
            if (*id == "me" || valid(id))
                && !key.is_empty()
                && key.len() <= 64
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) =>
        {
            Some(Route::Key)
        }
        _ => None,
    }
}
fn allow(c: &Ctx, r: &Http, route: Route, parts: &[&str]) -> Result<&'static str> {
    let admin = c.at_least(Role::Administrator);
    if route == Route::Users {
        return Ok(if admin {
            "GET, POST"
        } else if collection::allowed(c, &r.q) {
            "GET"
        } else {
            ""
        });
    }
    let id = if parts[0] == "me" {
        c.user.as_ref().map(|a| a.id)
    } else {
        parts[0].parse::<i64>().ok()
    };
    let Some(id) = id.filter(|value| *value > 0) else {
        return Ok("");
    };
    let owner = c.user.as_ref().is_some_and(|a| a.id == id);
    if route == Route::Introspect {
        return Ok(if owner && c.user.as_ref().is_some_and(|a| a.application) {
            "GET"
        } else {
            ""
        });
    }
    if matches!(route, Route::Key | Route::Keys) {
        if !c.user.as_ref().is_some_and(|a| owner && !a.application) {
            return Ok("");
        }
        if route == Route::Keys {
            return Ok("GET, POST, DELETE");
        }
        if r.method == Method::OPTIONS
            && !c.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_passwords WHERE user_id=? AND uuid=?)",
                rusqlite::params![id, parts[2]],
                |row| row.get::<_, bool>(0),
            )?
        {
            return Ok("");
        }
        return Ok("GET, POST, PUT, PATCH, DELETE");
    }
    if owner {
        return Ok("GET, POST, PUT, PATCH");
    }
    if admin {
        if r.method == Method::OPTIONS
            && !c.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM wp_users WHERE ID=?)",
                [id],
                |row| row.get::<_, bool>(0),
            )?
        {
            return Ok("");
        }
        if crate::network::operator(c.db, id)? || crate::accounts::imported_byline(c.db, id)? {
            return Ok("GET");
        }
        return Ok("GET, POST, PUT, PATCH, DELETE");
    }
    if r.q.text("context", "view") == "edit"
        || (r.method == Method::OPTIONS && !users::public_byline(c, id)?)
    {
        return Ok("");
    }
    Ok("GET")
}
pub(super) fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    let options = r.method == Method::OPTIONS;
    let Some(kind) = classify(parts) else {
        return if options {
            Ok(ok(json!([])))
        } else {
            Err(Fault::not_found())
        };
    };
    let method = if r.method == Method::HEAD {
        "GET"
    } else {
        r.method.as_str()
    };
    if !options && !kind.groups().iter().any(|g| g.contains(&method)) {
        return Err(Fault::not_found());
    }
    // Resolve capabilities before writes. Do not risk a second fallible read
    // after a request changed or removed an account.
    let supported = allow(c, r, kind, parts)?;
    let mut response = if options {
        ok(r.q.project(kind.describe(c, true))?)
    } else {
        users::route(c, r, parts)?
    };
    if !supported.is_empty() {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static(supported));
    }
    Ok(response)
}
