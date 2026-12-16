use super::state::Library;
use crate::{auth::Role, data::positive, web::Ctx};
use serde_json::{Value, json};

pub(crate) const ROOTS: &[&str] = &["font-families", "font-collections"];
pub(crate) fn available(c: &Ctx) -> bool {
    ROOTS.iter().all(|key| !c.registry.reserved(key))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Route {
    Collections,
    Collection,
    Families,
    Family(i64),
    Faces(i64),
    Face(i64, i64),
}
use Route::*;

pub(crate) fn register(c: &Ctx, help: bool, routes: &mut Value) {
    if !available(c) {
        return;
    }
    for (path, route) in [
        ("font-collections", Collections),
        ("font-collections/(?P<slug>[a-z0-9-]+)", Collection),
        ("font-families", Families),
        (r"font-families/(?P<id>[\d]+)", Family(1)),
        (
            r"font-families/(?P<font_family_id>[\d]+)/font-faces",
            Faces(1),
        ),
        (
            r"font-families/(?P<font_family_id>[\d]+)/font-faces/(?P<id>[\d]+)",
            Face(1, 1),
        ),
    ] {
        routes[format!("/wp/v2/{path}")] = route.describe(help);
    }
}

fn id(raw: &str) -> Option<i64> {
    raw.bytes()
        .all(|v| v.is_ascii_digit())
        .then(|| positive(raw).ok())
        .flatten()
}
impl Route {
    pub fn parse(ep: &str, path: &[&str]) -> Option<Self> {
        Some(match (ep, path) {
            ("font-collections", []) => Collections,
            ("font-collections", [slug])
                if !slug.is_empty()
                    && slug
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') =>
            {
                Collection
            }
            ("font-families", []) => Families,
            ("font-families", [key]) => Family(id(key)?),
            ("font-families", [key, "font-faces"]) => Faces(id(key)?),
            ("font-families", [key, "font-faces", face]) => Face(id(key)?, id(face)?),
            _ => return None,
        })
    }
    pub fn methods(self) -> &'static [&'static str] {
        match self {
            Collections | Collection => &["GET"],
            Families | Faces(_) => &["GET", "POST"],
            Family(_) | Face(_, _) => &["GET", "DELETE"],
        }
    }
    pub fn can_read(self, c: &Ctx, store: &Library, slug: &str) -> bool {
        c.at_least(Role::Administrator)
            && match self {
                Collections | Families => true,
                Collection => slug == "bundled",
                Family(id) | Faces(id) => store.family(id).is_ok(),
                Face(id, variant) => store.family(id).and_then(|f| f.variant(variant)).is_ok(),
            }
    }
    fn schema(self) -> Value {
        let (title, props) = match self {
            Collections | Collection => (
                "font-collection",
                json!({
                    "slug":{"type":"string"},"name":{"type":"string"},"description":{"type":"string"},
                    "categories":{"type":"array","items":{"type":"object"}},"font_families":{"type":"array","items":{"type":"object"}}
                }),
            ),
            Families | Family(_) => (
                "font-family",
                json!({
                    "id":{"type":"integer"},"theme_json_version":{"type":"integer","enum":[3]},
                    "font_faces":{"type":"array","items":{"type":"integer"}},
                    "font_family_settings":{"type":"object","required":["name","slug","fontFamily"]},
                    "wpr_fonts_version":{"type":"integer"},"wpr_license":{"type":"string"}
                }),
            ),
            Faces(_) | Face(_, _) => (
                "font-face",
                json!({
                    "id":{"type":"integer"},"parent":{"type":"integer"},"theme_json_version":{"type":"integer","enum":[3]},
                    "font_face_settings":{"type":"object","required":["fontFamily","src"]},"wpr_fonts_version":{"type":"integer"}
                }),
            ),
        };
        json!({"$schema":"http://json-schema.org/draft-04/schema#","type":"object","title":title,"properties":props})
    }
    pub fn describe(self, help: bool) -> Value {
        let mut keys = json!({});
        let key = json!({"type":"integer","minimum":1,"required":true});
        if matches!(self, Collection) {
            keys["slug"] = json!({"type":"string","required":true});
        }
        if matches!(self, Faces(_) | Face(_, _)) {
            keys["font_family_id"] = key.clone();
        }
        if matches!(self, Family(_) | Face(_, _)) {
            keys["id"] = key;
        }
        let mut get = keys.clone();
        get["context"] = json!({"type":"string","enum":["view","edit","embed"],"default":"view"});
        if matches!(self, Collections | Families | Faces(_)) {
            get["page"] = json!({"type":"integer","minimum":1,"default":1});
            get["per_page"] = json!({"type":"integer","minimum":1,"maximum":100,"default":10});
        }
        let mut endpoints = vec![json!({"methods":["GET"],"args":get})];
        match self {
            Families | Faces(_) => {
                let property = if self == Families {
                    "font_family_settings"
                } else {
                    "font_face_settings"
                };
                keys[property] = json!({"type":"string","required":true,"description":"JSON-encoded local font entry from the bundled catalog."});
                if self == Families {
                    keys["wpr_install_faces"] = json!({"type":"boolean","default":false,"description":"Atomically register all bundled faces; requires wpr_fonts_version."});
                }
                keys["theme_json_version"] = json!({"type":"integer","enum":[3],"default":3});
                keys["wpr_fonts_version"] = json!({"type":"integer","minimum":0});
                endpoints.push(json!({"methods":["POST"],"args":keys}));
            }
            Family(_) | Face(_, _) => {
                keys["force"] = json!({"type":"boolean","required":true});
                keys["wpr_fonts_version"] = json!({"type":"integer","minimum":0,"required":true});
                endpoints.push(json!({"methods":["DELETE"],"args":keys}));
            }
            _ => {}
        }
        let mut route = json!({"namespace":"wp/v2","methods":self.methods(),"endpoints":endpoints});
        if help {
            route["schema"] = self.schema();
        }
        route
    }
}
