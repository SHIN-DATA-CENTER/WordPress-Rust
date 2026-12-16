//! Privileged collections use the same route and method table for discovery,
//! OPTIONS and dispatch. A listed native manifest is not a PHP plugin installer.
use super::{Ctx, Fault, HeaderValue, Http, Response, Result, Role, Value, json, ok};
use crate::{data::positive, db, design_import, extensions, network};
use axum::http::Method;

#[derive(Clone, Copy)]
enum Resource {
    Plugins,
    Plugin,
    Designs,
    Design,
    Sites,
    Site,
}
use Resource::*;

impl Resource {
    fn pattern(self) -> &'static str {
        match self {
            Plugins => "/wp/v2/plugins",
            Plugin => "/wp/v2/plugins/(?P<plugin>[a-z0-9_-]+)",
            Designs => "/wp/v2/site-design-imports",
            Design => "/wp/v2/site-design-imports/(?P<id>[0-9]+)",
            Sites => "/wp/v2/network/sites",
            Site => "/wp/v2/network/sites/(?P<slug>[a-z0-9-]+)",
        }
    }
    fn methods(self) -> &'static [&'static str] {
        match self {
            Plugins | Designs => &["GET"],
            Plugin => &["GET", "POST", "PUT", "PATCH"],
            Sites | Site | Design => &["GET", "POST"],
        }
    }
    fn read_args(self) -> Value {
        let mut args = match self {
            Plugins | Plugin => {
                json!({"context":{"type":"string","enum":["view","edit"],"default":"view"}})
            }
            Designs | Sites => {
                json!({"page":{"type":"integer","minimum":1},"per_page":{"type":"integer","minimum":1,"maximum":100}})
            }
            Design | Site => json!({}),
        };
        if matches!(self, Sites | Plugins) {
            args["search"] = json!({"type":"string"});
        }
        if matches!(self, Plugins) {
            args["status"] = json!({"type":"array","items":{"type":"string","enum":["active","inactive","any"]}});
        }
        if matches!(self, Sites) {
            args["archived"] = json!({"type":"boolean"});
        }
        args
    }
    fn write_args(self) -> Value {
        let digest = json!({"type":"string","pattern":"^[a-f0-9]{64}$"});
        let password = json!({"type":"string","required":true,"writeOnly":true});
        match self {
            Plugins | Designs => json!({}),
            Plugin => json!({
                "status":{"type":"string","required":true,"enum":["active","inactive"]},
                "wpr_revision":digest
            }),
            Design => json!({
                "target_theme":{"type":"string","required":true},
                "target":{"type":"string","required":true},
                "source_digest":{"type":"string","pattern":"^[a-f0-9]{64}$","required":true},
                "version":{"type":"integer","required":true,"minimum":0}
            }),
            Sites => json!({
                "slug":{"type":"string","maxLength":48,"required":true},
                "title":{"type":"string","maxLength":250,"required":true},
                "user":{"type":"string","maxLength":60,"required":true},
                "email":{"type":"string","format":"email","required":true},
                "language":{"type":"string","enum":["ja","en_US"]},
                "empty":{"type":"boolean"},
                "password":password,"current_password":password
            }),
            Site => json!({
                "archived":{"type":"boolean","required":true},
                "version":{"type":"integer","required":true,"minimum":1},
                "current_password":password
            }),
        }
    }
    fn schema(self) -> Value {
        let (title, fields) = match self {
            Plugins | Plugin => (
                "plugin",
                json!({
                    "plugin":{"type":"string"},"name":{"type":"string"},
                    "status":{"type":"string","enum":["active","inactive"]},
                    "version":{"type":"string"},"wpr_revision":{"type":"string"},
                    "network_only":{"type":"boolean"},
                    "post_types":{"type":"object"},"taxonomies":{"type":"object"},
                    "fields":{"type":"object"},"shortcodes":{"type":"object"},"blocks":{"type":"object"}
                }),
            ),
            Designs | Design => (
                "site-design-import",
                json!({
                    "id":{"type":"integer"},"type":{"type":"string"},"title":{"type":"string"},
                    "slug":{"type":"string"},"source_theme":{"type":["string","null"]},
                    "target_theme":{"type":"string"},"target":{"type":"string"},
                    "version":{"type":"integer"},"has_override":{"type":"boolean"},
                    "compatible":{"type":"boolean"},"reason":{"type":"string"},
                    "preview":{"type":"string"},"source_digest":{"type":"string"},
                    "applied":{"type":"boolean"}
                }),
            ),
            Sites | Site => (
                "network-site",
                json!({
                    "slug":{"type":"string"},"primary":{"type":"boolean"},
                    "url":{"type":"string","format":"uri"},"title":{"type":"string"},
                    "theme":{"type":"string"},"archived":{"type":"boolean"},
                    "version":{"type":"integer"},"users":{"type":"integer"},
                    "published_posts":{"type":"integer"},"scheduled":{"type":"integer"}
                }),
            ),
        };
        json!({"title":title,"type":"object","properties":fields})
    }
    fn descriptor(self, c: &Ctx, help: bool) -> Value {
        let methods = self.methods();
        let mut endpoints = vec![json!({"methods":["GET"],"args":self.read_args()})];
        if methods.len() > 1 {
            endpoints.push(json!({"methods":&methods[1..],"args":self.write_args()}));
        }
        let mut descriptor = json!({"namespace":"wp/v2","methods":methods,"endpoints":endpoints});
        if help {
            descriptor["schema"] = self.schema();
        }
        if matches!(self, Plugins | Designs | Sites) {
            descriptor["_links"] =
                json!({"self":[{"href":format!("{}/wp-json{}",c.base,self.pattern())}]});
        }
        descriptor
    }
}

pub(super) fn register(c: &Ctx, help: bool, routes: &mut Value) -> Result<()> {
    if c.at_least(Role::Administrator) {
        for resource in [Plugins, Plugin, Designs, Design] {
            routes[resource.pattern()] = resource.descriptor(c, help);
        }
        routes[design_import::transfer::PATH] = design_import::transfer::descriptor();
        if network::allowed(c)? {
            for resource in [Sites, Site] {
                routes[resource.pattern()] = resource.descriptor(c, help);
            }
        }
    }
    Ok(())
}

pub(super) fn route(c: &Ctx, r: &Http, ep: &str, rest: &[&str]) -> Result<Response> {
    if !matches!(ep, "plugins" | "site-design-imports" | "network") {
        return Err(Fault::not_found());
    }
    c.require(Role::Administrator)?;
    if ep == "network" && !network::allowed(c)? {
        return Err(Fault::denied());
    }
    let resource = match (ep, rest) {
        ("plugins", []) => Plugins,
        ("plugins", [id]) if extensions::id_ok(id, 64) => Plugin,
        ("site-design-imports", []) => Designs,
        ("site-design-imports", ["transfer"]) => return design_import::transfer::route(c, r),
        ("site-design-imports", [id]) if positive(id).is_ok() => Design,
        ("network", ["sites"]) => Sites,
        ("network", ["sites", slug]) if !slug.is_empty() && db::site_path(c.root, slug).is_ok() => {
            Site
        }
        _ => return Err(Fault::not_found()),
    };
    let methods = resource.methods();
    if r.method == Method::OPTIONS {
        let mut response = ok(resource.descriptor(c, true));
        response.headers_mut().insert(
            "allow",
            HeaderValue::from_str(&methods.join(", ")).map_err(Fault::internal)?,
        );
        return Ok(response);
    }
    if !r.read() && !methods.contains(&r.method.as_str()) {
        return Err(Fault::not_found());
    }
    match resource {
        Sites | Site => network::route(c, r, rest),
        Designs | Design => design_import::route(c, r, rest),
        Plugins | Plugin => extensions::route(c, r, rest),
    }
}
