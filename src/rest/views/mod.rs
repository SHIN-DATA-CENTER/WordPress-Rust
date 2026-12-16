//! Local WordPress 7.2 DataViews metadata. Descriptors never run code or
//! grant permission to update a record. Each target endpoint authorizes again.
mod actions;
mod fields;
mod layout;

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
use serde_json::{Value, json};

pub(crate) const ROOTS: &[&str] = &["entity-fields", "entity-actions", "view-config"];

pub(super) fn handles(c: &Ctx, ep: &str) -> bool {
    ROOTS.contains(&ep) && ROOTS.iter().all(|name| !c.registry.reserved(name))
}
pub(super) fn register(c: &Ctx, help: bool, routes: &mut Value) {
    if handles(c, "view-config") {
        for ep in ROOTS {
            routes[format!("/wp/v2/{ep}")] = descriptor(ep, help)
        }
    }
}
fn descriptor(ep: &str, help: bool) -> Value {
    let args = json!({"kind":{"type":"string","enum":["postType","taxonomy","root"],"required":true},
        "name":{"type":"string","required":true,"description":"Entity name, e.g. page (not pages)."}});
    let mut result = json!({"namespace":"wp/v2","methods":["GET"],"endpoints":[{"methods":["GET"],"args":args}]});
    if help {
        let mut props = json!({"kind":{"type":"string","readonly":true},"name":{"type":"string","readonly":true}});
        if ep == "view-config" {
            props["version"] = json!({"type":"integer","readonly":true,"enum":[1]});
            for key in ["default_view", "default_layouts", "form"] {
                props[key] = json!({"type":"object","readonly":true});
            }
            props["view_list"] = json!({"type":"array","readonly":true,"items":{"type":"object"}});
        } else {
            let mut item = json!({"id":{"type":"string"},"label":{"type":"string"},"origin":{"type":"object",
                "properties":{"registeredBy":{"type":"string"}}}});
            if ep == "entity-fields" {
                item["type"] = json!({"type":"string"});
                item["origin"]["properties"]["updatedBy"] =
                    json!({"type":"array","items":{"type":"string"}});
            }
            let key = if ep == "entity-fields" {
                "fields"
            } else {
                "actions"
            };
            props[key] =
                json!({"type":"array","readonly":true,"items":{"type":"object","properties":item}});
            props["script_modules"] =
                json!({"type":"array","readonly":true,"items":{"type":"object"},"maxItems":0});
        }
        result["schema"] = json!({"$schema":"http://json-schema.org/draft-04/schema#","title":ep,"type":"object","properties":props});
    }
    result
}

struct Entity<'a> {
    kind: &'a str,
    name: &'a str,
    role: Role,
}
impl<'a> Entity<'a> {
    fn resolve(c: &Ctx, r: &'a Http, ep: &str) -> Result<Self> {
        let kind = r.q.required("kind", 32)?;
        let name = r.q.required("name", 64)?;
        let role = match kind {
            "postType"
                if matches!(
                    name,
                    "post" | "page" | "attachment" | "wp_block" | "wp_navigation"
                ) || c.registry.types.contains_key(name) =>
            {
                posts::editable_kind(name)
            }
            "taxonomy"
                if matches!(name, "category" | "post_tag")
                    || c.registry.taxonomies.contains_key(name) =>
            {
                Role::Editor
            }
            "root" if name == "site" => Role::Administrator,
            _ => {
                let code = match ep {
                    "entity-actions" => "rest_entity_actions_invalid_entity",
                    "entity-fields" => "rest_entity_fields_invalid_entity",
                    _ => "rest_view_config_invalid_entity",
                };
                return Err(Fault(
                    StatusCode::NOT_FOUND,
                    code,
                    "Invalid entity kind or name.".into(),
                ));
            }
        };
        Ok(Self { kind, name, role })
    }
    fn payload(&self, c: &Ctx, ep: &str) -> Result<Value> {
        if !c.at_least(self.role) {
            return Err(Fault(
                if c.user.is_some() {
                    StatusCode::FORBIDDEN
                } else {
                    StatusCode::UNAUTHORIZED
                },
                "rest_cannot_read",
                "You may not read metadata for this entity.".into(),
            ));
        }
        let lang = Lang(crate::users::locale(c.db, c.actor()?.id)? == "ja");
        let mut payload = match ep {
            "view-config" => layout::config(self, lang),
            "entity-fields" => json!({"fields":fields::list(self,lang),"script_modules":[]}),
            "entity-actions" => json!({"actions":actions::list(self,lang),"script_modules":[]}),
            _ => return Err(Fault::not_found()),
        };
        payload["kind"] = json!(self.kind);
        payload["name"] = json!(self.name);
        Ok(payload)
    }
}

#[derive(Clone, Copy)]
struct Lang(bool);
impl Lang {
    fn label(self, en: &'static str, ja: &'static str) -> &'static str {
        if self.0 { ja } else { en }
    }
}

pub(super) fn route(c: &Ctx, r: &Http, ep: &str, parts: &[&str]) -> Result<Response> {
    let options = r.method == Method::OPTIONS;
    if !parts.is_empty() || !r.read() {
        return if options {
            Ok(ok(json!([])))
        } else {
            Err(Fault::not_found())
        };
    }
    let entity = Entity::resolve(c, r, ep);
    // An OPTIONS schema is public. Only advertise a caller-specific Allow
    // if the complete entity key is supplied and that caller can read it.
    let allowed = entity.as_ref().is_ok_and(|e| c.at_least(e.role));
    let value = if options {
        descriptor(ep, true)
    } else {
        entity?.payload(c, ep)?
    };
    let mut response = ok(r.q.project(value)?);
    if allowed {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
    }
    Ok(response)
}
