//! Explicit discovery for the active site's editable templates, parts and
//! global styles. These are private administrator capabilities. The wider
//! WordPress filesystem/theme catalog is deliberately not implied.
use crate::{
    auth::Role,
    error::{Fault, Result},
    layouts, styles, themes,
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resource {
    Collection,
    Lookup,
    Item,
    Preview,
    Versions,
    Version,
    Restore,
    Copies,
    Copy,
    ThemeStyles,
    Styles,
    StyleVersions,
    StyleVersion,
    StyleRestore,
}
use Resource::*;

const TEMPLATES: &[(&str, Resource)] = &[
    ("", Collection),
    ("/lookup", Lookup),
    ("/:layout", Item),
    ("/:parent/preview", Preview),
    ("/:parent/revisions", Versions),
    ("/:parent/revisions/:id", Version),
    ("/:parent/revisions/:id/restore", Restore),
    ("/:parent/autosaves", Copies),
    ("/:parent/autosaves/:id", Copy),
];
const STYLES: &[(&str, Resource)] = &[
    ("/themes/(?P<stylesheet>[a-z0-9-]+)", ThemeStyles),
    ("/:id", Styles),
    ("/:parent/revisions", StyleVersions),
    ("/:parent/revisions/:id", StyleVersion),
    ("/:parent/revisions/:id/restore", StyleRestore),
];
pub(super) fn handles(ep: &str) -> bool {
    matches!(ep, "templates" | "template-parts" | "global-styles")
}
impl Resource {
    fn methods(self) -> &'static [&'static [&'static str]] {
        match self {
            Collection | Copies => &[&["GET"], &["POST"]],
            Item => &[&["GET"], &["POST", "PUT", "PATCH"], &["DELETE"]],
            Preview | Restore | StyleRestore => &[&["POST"]],
            Version | Copy => &[&["GET"], &["DELETE"]],
            Styles => &[&["GET"], &["POST", "PUT", "PATCH"]],
            Lookup | Versions | ThemeStyles | StyleVersions | StyleVersion => &[&["GET"]],
        }
    }
    fn listing(self) -> impl Iterator<Item = &'static str> {
        self.methods().iter().flat_map(|v| v.iter().copied())
    }
    fn args(self, ep: &str, method: &str) -> Value {
        let mut args = json!({});
        if method == "DELETE" {
            args["force"] = json!({"type":"boolean","required":true,"enum":[true]});
            if self == Item {
                args["version"] = json!({"type":"integer","minimum":0});
            }
            return args;
        }
        if method == "GET" {
            args["_fields"] = json!({"type":["string","array"]});
            if matches!(self, Collection | Versions | StyleVersions | Copies) {
                args["page"] = json!({"type":"integer","minimum":1,"default":1});
                args["per_page"] = json!({"type":"integer","minimum":1,"maximum":100,"default":10});
                args["offset"] = json!({"type":"integer","minimum":0});
            }
            if matches!(self, Collection | Lookup) {
                args["slug"] = json!({"type":"string","required":self==Lookup});
            }
            if self == Collection {
                args["source"] = json!({"type":"string","enum":["theme","custom"]});
                if ep == "template-parts" {
                    args["area"] = json!({"type":"string","enum":["header","footer"]});
                }
            }
            return args;
        }
        if self != Preview {
            args["version"] = json!({"type":"integer","minimum":0,"required":self==Copies});
        }
        if matches!(self, Collection | Item | Preview | Copies) {
            args["content"] = json!({"type":["string","object"],"required":true,"description":"Slot layout or supported block source, optionally as content.raw, up to 64 KiB."});
        }
        if matches!(self, Collection | Item) {
            args["slug"] = json!({"type":"string","required":self==Collection});
            args["status"] = json!({"type":"string","enum":["publish"]});
        }
        if matches!(self, Collection | Item | Copies) {
            args["autosave_id"] = json!({"type":"integer","minimum":0,"description":"Last observed private working copy ID, or zero if none."});
            args["wpr_theme_revision"] = json!({"type":"string"});
        }
        if self == Copies {
            args["wpr_rebase"] = json!({"type":"boolean","default":false});
        }
        if self == Styles {
            args["styles"] = json!({"type":"object"});
            args["settings"] = json!({"type":"object"});
            args["reset"] = json!({"type":"boolean","default":false});
        }
        args
    }
    fn schema(self, ep: &str) -> Value {
        let part = ep == "template-parts";
        let mut title = if part {
            "wp_template_part"
        } else {
            "wp_template"
        };
        let mut props = json!({
            "id":{"type":"string","readonly":true},
            "theme":{"type":"string","readonly":true},
            "slug":{"type":"string"},"type":{"type":"string","readonly":true},
            "status":{"type":"string"},"author":{"type":"integer","readonly":true},
            "modified":{"type":["string","null"],"readonly":true},
            "version":{"type":"integer","readonly":true},
            "wpr_theme_revision":{"type":"string","readonly":true},
            "content":{"type":"object","properties":{"raw":{"type":"string"}}}
        });
        match self {
            Preview => {
                title = "wpr_template_preview";
                props = json!({"rendered":{"type":"string","readonly":true},"saved":{"type":"boolean","readonly":true}});
            }
            Copies | Copy => {
                title = if part {
                    "wp_template_part-autosave"
                } else {
                    "wp_template-autosave"
                };
                props["id"] = json!({"type":"integer","readonly":true});
                props["parent"] = json!({"type":"string","readonly":true});
                props["date"] = json!({"type":"string","readonly":true});
                props["wpr_stale"] = json!({"type":"boolean","readonly":true});
            }
            Versions | Version => {
                title = if part {
                    "wp_template_part-revision"
                } else {
                    "wp_template-revision"
                };
                props = json!({
                    "id":{"type":"integer","readonly":true},"parent":{"type":"string","readonly":true},
                    "author":{"type":"integer","readonly":true},"date":{"type":"string","readonly":true},
                    "source":{"type":"string","readonly":true},
                    "content":{"type":"object","readonly":true,"properties":{"raw":{"type":["string","null"]}}}
                });
            }
            Styles | ThemeStyles | StyleRestore | StyleVersions | StyleVersion => {
                title = "wp_global_styles";
                props = json!({
                    "id":{"type":"integer","readonly":true},"theme":{"type":"string","readonly":true},
                    "source":{"type":"string","readonly":true},"version":{"type":"integer","readonly":true},
                    "modified":{"type":["string","null"],"readonly":true},
                    "styles":{"type":"object"},"settings":{"type":"object"}
                });
                if matches!(self, StyleVersions | StyleVersion) {
                    title = "wp_global_styles-revision";
                    for key in ["author", "parent"] {
                        props[key] = json!({"type":"integer","readonly":true});
                    }
                }
            }
            _ => {
                props["content"]["properties"]["rendered"] =
                    json!({"type":"string","readonly":true});
                props["title"] = json!({"type":"object","readonly":true});
                for key in ["source", "origin", "description"] {
                    props[key] = json!({"type":"string","readonly":true});
                }
                for key in ["has_theme_file", "is_custom"] {
                    props[key] = json!({"type":"boolean","readonly":true});
                }
                if part {
                    props["area"] = json!({"type":"string","readonly":true});
                }
            }
        }
        json!({"$schema":"http://json-schema.org/draft-04/schema#","title":title,"type":"object","properties":props})
    }
    fn descriptor(self, c: &Ctx, ep: &str, help: bool) -> Value {
        let mut route = json!({"namespace":"wp/v2",
            "methods":self.listing().collect::<Vec<_>>(),
            "endpoints":self.methods().iter().map(|group|json!({"methods":group,"args":self.args(ep,group[0])})).collect::<Vec<_>>()
        });
        if self == Collection {
            route["_links"] = json!({"self":[{"href":format!("{}/wp-json/wp/v2/{ep}",c.base)}]});
        }
        if help {
            route["schema"] = self.schema(ep)
        }
        route
    }
}
pub(super) fn register(c: &Ctx, ep: &str, help: bool, routes: &mut Value) {
    if !c.at_least(Role::Administrator) {
        return;
    }
    let styles = ep == "global-styles";
    let parent = if styles {
        "(?P<parent>[0-9]+)"
    } else {
        "(?P<parent>(?:[a-z0-9-]+//?)?[a-z0-9-]+)"
    };
    for &(pattern, resource) in if styles { STYLES } else { TEMPLATES } {
        let path = pattern
            .replace(":layout", "(?P<id>(?:[a-z0-9-]+//?)?[a-z0-9-]+)")
            .replace(":parent", parent)
            .replace(":id", "(?P<id>[0-9]+)");
        routes[format!("/wp/v2/{ep}{path}")] = resource.descriptor(c, ep, help);
    }
}
fn resolve(c: &Ctx, ep: &str, parts: &[&str]) -> Result<Option<Resource>> {
    let digit = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    if ep == "global-styles" {
        return Ok(match parts {
            ["themes", slug] if themes::valid_slug(slug) => Some(ThemeStyles),
            [id] if digit(id) => Some(Styles),
            [parent, "revisions"] if digit(parent) => Some(StyleVersions),
            [parent, "revisions", id] if digit(parent) && digit(id) => Some(StyleVersion),
            [parent, "revisions", id, "restore"] if digit(parent) && digit(id) => {
                Some(StyleRestore)
            }
            _ => None,
        });
    }
    if parts.is_empty() {
        return Ok(Some(Collection));
    }
    if parts == ["lookup"] {
        return Ok(Some(Lookup));
    }
    let theme = themes::active(c.db)?;
    let Some((_, tail)) = layouts::address(&theme.slug, ep == "template-parts", parts) else {
        return Ok(None);
    };
    Ok(match tail {
        [] => Some(Item),
        ["preview"] => Some(Preview),
        ["revisions"] => Some(Versions),
        ["revisions", id] if digit(id) => Some(Version),
        ["revisions", id, "restore"] if digit(id) => Some(Restore),
        ["autosaves"] => Some(Copies),
        ["autosaves", id] if digit(id) => Some(Copy),
        _ => None,
    })
}
pub(super) fn route(c: &Ctx, r: &Http, ep: &str, parts: &[&str]) -> Result<Response> {
    c.require(Role::Administrator)?;
    let Some(resource) = resolve(c, ep, parts)? else {
        return if r.method == Method::OPTIONS {
            Ok(ok(json!([])))
        } else {
            Err(Fault::not_found())
        };
    };
    let mut response = if r.method == Method::OPTIONS {
        ok(r.q.project(resource.descriptor(c, ep, true))?)
    } else {
        let method = if r.method == Method::HEAD {
            "GET"
        } else {
            r.method.as_str()
        };
        if !resource.listing().any(|m| m == method) {
            return Err(Fault::not_found());
        }
        if ep == "global-styles" {
            styles::route(c, r, parts)?
        } else {
            layouts::route(c, r, ep == "template-parts", parts)?
        }
    };
    response.headers_mut().insert(
        header::ALLOW,
        HeaderValue::from_str(&resource.listing().collect::<Vec<_>>().join(", "))
            .map_err(Fault::internal)?,
    );
    Ok(response)
}
