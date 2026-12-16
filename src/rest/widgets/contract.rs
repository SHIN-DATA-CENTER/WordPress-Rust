//! REST projection of the native block-only widget area. Do not register
//! over an existing or inactive native extension's custom REST endpoints.
use super::{ACTIVE, INACTIVE};
use crate::{auth::Role, web::Ctx};
use serde_json::{Value, json};
pub(crate) const ROOTS: &[&str] = &["widgets", "widget-types", "sidebars"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    WidgetList,
    Widget,
    Areas,
    Area,
    Types,
    Type,
}
use Route::*;

pub(crate) fn handles(c: &Ctx, ep: &str) -> bool {
    ROOTS.contains(&ep) && ROOTS.iter().all(|name| !c.registry.reserved(name))
}
pub(crate) fn register(c: &Ctx, help: bool, routes: &mut Value) {
    if !c.at_least(Role::Administrator) || !handles(c, "widgets") {
        return;
    }
    for (pattern, route) in [
        ("widgets", WidgetList),
        ("widgets/(?P<id>block-[1-9][0-9]*)", Widget),
        ("sidebars", Areas),
        ("sidebars/(?P<id>sidebar-1|wp_inactive_widgets)", Area),
        ("widget-types", Types),
        ("widget-types/(?P<id>block)", Type),
    ] {
        routes[format!("/wp/v2/{pattern}")] = route.describe(c, help)
    }
}
fn zone() -> Value {
    json!({"type":"string","enum":[ACTIVE,INACTIVE]})
}
fn instance() -> Value {
    json!({"type":"object","required":["raw"],"additionalProperties":false,"context":["edit"],
        "properties":{"raw":{"type":"object","required":["content"],"additionalProperties":false,
            "properties":{"content":{"type":"string","description":"Nonempty supported block markup up to 32 KiB."}}}}})
}
fn ids() -> Value {
    json!({"type":"array","items":{"type":"string"},"uniqueItems":true,"maxItems":24})
}
impl Route {
    pub(super) fn parse(ep: &str, path: &[&str]) -> Option<Self> {
        Some(match (ep, path) {
            ("widgets", []) => WidgetList,
            ("widgets", [id]) if super::number(id).is_some() => Widget,
            ("sidebars", []) => Areas,
            ("sidebars", [ACTIVE | INACTIVE]) => Area,
            ("widget-types", []) => Types,
            ("widget-types", ["block"]) => Type,
            _ => return None,
        })
    }
    pub(super) fn methods(self) -> &'static [&'static str] {
        match self {
            WidgetList => &["GET", "POST"],
            Widget => &["GET", "POST", "PUT", "PATCH", "DELETE"],
            Area => &["GET", "POST", "PUT", "PATCH"],
            _ => &["GET"],
        }
    }
    fn root(self) -> &'static str {
        match self {
            Widget | WidgetList => "widgets",
            Areas | Area => "sidebars",
            Types | Type => "widget-types",
        }
    }
    fn schema(self) -> Value {
        let (title, mut props) = match self {
            WidgetList | Widget => (
                "widget",
                json!({
                    "id":{"type":"string","readonly":true},
                    "id_base":{"type":"string","enum":["block"]},
                    "sidebar":zone(),
                    "instance":instance(),
                    "rendered":{"type":"string","readonly":true},
                    "rendered_form":{"type":["string","null"],"readonly":true,"context":["edit"]}
                }),
            ),
            Areas | Area => (
                "sidebar",
                json!({
                    "id":{"type":"string","readonly":true},
                    "name":{"type":"string","readonly":true},
                    "description":{"type":"string","readonly":true},
                    "class":{"type":"string","readonly":true},
                    "before_widget":{"type":"string","readonly":true},
                    "after_widget":{"type":"string","readonly":true},
                    "before_title":{"type":"string","readonly":true},
                    "after_title":{"type":"string","readonly":true},
                    "status":{"type":"string","enum":["active","inactive"],"readonly":true},
                    "widgets":ids()
                }),
            ),
            Types | Type => (
                "widget-type",
                json!({
                    "id":{"type":"string","readonly":true},
                    "name":{"type":"string","readonly":true},
                    "description":{"type":"string","readonly":true},
                    "is_multi":{"type":"boolean","readonly":true},
                    "classname":{"type":"string","readonly":true}
                }),
            ),
        };
        if !matches!(self, Types | Type) {
            props["wpr_version"] = json!({"type":"integer","minimum":0,"description":"Optimistic revision of both widget areas together."});
        }
        json!({"$schema":"http://json-schema.org/draft-04/schema#","type":"object","title":title,"properties":props})
    }
    pub(super) fn describe(self, c: &Ctx, help: bool) -> Value {
        let mut read = json!({"context":{"type":"string","enum":["view","embed","edit"],"default":"view"},
            "_fields":{"type":["string","array"]}});
        if self == WidgetList {
            read["sidebar"] = zone()
        }
        let mut endpoints = vec![json!({"methods":["GET"],"args":read})];
        if self.methods().contains(&"POST") {
            let mut args = json!({"wpr_version":{"type":"integer","minimum":0}});
            if self == Area {
                args["widgets"] = ids();
                args["widgets"]["required"] = json!(true);
            } else {
                args["id_base"] = json!({"type":"string","enum":["block"]});
                args["sidebar"] = zone();
                args["instance"] = instance();
                if self == WidgetList {
                    for key in ["id_base", "sidebar", "instance"] {
                        args[key]["required"] = json!(true);
                    }
                }
            }
            let group: &[&str] = if self == WidgetList {
                &["POST"]
            } else {
                &["POST", "PUT", "PATCH"]
            };
            endpoints.push(json!({"methods":group,"args":args}));
            if self == Widget {
                endpoints.push(
                    json!({"methods":["DELETE"],"args":{"force":{"type":"boolean","default":false},
                    "wpr_version":{"type":"integer","minimum":0}}}),
                );
            }
        }
        let mut item = json!({"namespace":"wp/v2","methods":self.methods(),"endpoints":endpoints});
        if matches!(self, WidgetList | Areas | Types) {
            item["_links"] =
                json!({"self":[{"href":format!("{}/wp-json/wp/v2/{}",c.base,self.root())}]});
        }
        if help {
            item["schema"] = self.schema()
        }
        item
    }
}
