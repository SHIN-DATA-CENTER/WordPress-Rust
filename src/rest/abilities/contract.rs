//! One source of truth for the index, namespace and concrete OPTIONS.
use super::{Fault, NS, Result, Value, json};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Endpoint {
    Categories,
    Category,
    Abilities,
    Ability,
    Run,
}

const ALL: &[Endpoint] = &[
    Endpoint::Categories,
    Endpoint::Category,
    Endpoint::Abilities,
    Endpoint::Ability,
    Endpoint::Run,
];

pub(in crate::rest) fn register(routes: &mut Value, help: bool) {
    for &ep in ALL {
        let suffix = match ep {
            Endpoint::Categories => "categories",
            Endpoint::Category => "categories/(?P<slug>[a-z0-9]+(?:-[a-z0-9]+)*)",
            Endpoint::Abilities => "abilities",
            Endpoint::Ability => "abilities/(?P<name>[a-zA-Z0-9-]+/[a-zA-Z0-9-]+)",
            Endpoint::Run => "abilities/(?P<name>[a-zA-Z0-9-]+/[a-zA-Z0-9-]+)/run",
        };
        routes[format!("/{NS}/{suffix}")] = ep.descriptor(help);
    }
}
impl Endpoint {
    pub(super) fn parse(tail: &str) -> Result<(Self, &str)> {
        if tail == "abilities" {
            return Ok((Self::Abilities, ""));
        }
        if tail == "categories" {
            return Ok((Self::Categories, ""));
        }
        if let Some(slug) = tail.strip_prefix("categories/") {
            if slug.split('-').all(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
            }) {
                return Ok((Self::Category, slug));
            }
            return Err(Fault::not_found());
        }
        let path = tail
            .strip_prefix("abilities/")
            .ok_or_else(Fault::not_found)?;
        let (ep, name) = path
            .strip_suffix("/run")
            .map_or((Self::Ability, path), |n| (Self::Run, n));
        let (ns, slug) = name.split_once('/').ok_or_else(Fault::not_found)?;
        if ![ns, slug]
            .iter()
            .all(|s| !s.is_empty() && s.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'-'))
        {
            return Err(Fault::not_found());
        }
        Ok((ep, name))
    }

    fn schema(self) -> Value {
        let mut p = json!({});
        let title = match self {
            Self::Categories | Self::Category => {
                p["slug"] = json!({"type":"string"});
                "ability-category"
            }
            Self::Abilities | Self::Ability => {
                p["name"] = json!({"type":"string"});
                p["category"] = json!({"type":"string"});
                p["required_capabilities"] = json!({"type":"array","items":{"type":"string"}});
                p["input_schema"] = json!({"type":"object"});
                p["output_schema"] = json!({"type":"object"});
                "ability"
            }
            Self::Run => "ability-execution",
        };
        if self != Self::Run {
            p["label"] = json!({"type":"string"});
            p["description"] = json!({"type":"string"});
            p["meta"] = json!({"type":"object"});
            for (key, field) in p.as_object_mut().unwrap() {
                field["readonly"] = json!(true);
                field["context"] = if matches!(key.as_str(), "name" | "category" | "slug" | "label")
                {
                    json!(["view", "edit", "embed"])
                } else {
                    json!(["view", "edit"])
                };
            }
        }
        json!({"$schema":"http://json-schema.org/draft-04/schema#","title":title,"type":"object","properties":p})
    }
    pub(super) fn descriptor(self, help: bool) -> Value {
        let mut args = if self == Self::Run {
            json!({"input":{"type":"object","required":false,"description":"See the named ability's input_schema."}})
        } else {
            json!({"context":{"type":"string","default":"view","enum":["view","edit","embed"]}})
        };
        match self {
            Self::Categories | Self::Abilities => {
                args["page"] = json!({"type":"integer","default":1,"minimum":1});
                args["per_page"] = json!({"type":"integer","default":50,"minimum":1,"maximum":100});
                if self == Self::Abilities {
                    args["category"] = json!({"type":"string"});
                    args["namespace"] = json!({"type":"string"});
                    args["has_required_capabilities"] = json!({"type":"boolean","default":false});
                    args["meta"] = json!({"type":"object","properties":{
                        "public":{"type":"boolean"},"show_in_rest":{"type":"boolean"},"annotations":{
                            "type":"object","properties":{"readonly":{"type":"boolean"},"destructive":{"type":"boolean"},"idempotent":{"type":"boolean"}},"additionalProperties":false
                        }
                    },"additionalProperties":false});
                }
            }
            Self::Category => args["slug"] = json!({"type":"string","required":true}),
            Self::Ability | Self::Run => args["name"] = json!({"type":"string","required":true}),
        }
        let mut data =
            json!({"namespace":NS,"methods":["GET"],"endpoints":[{"methods":["GET"],"args":args}]});
        if help {
            data["schema"] = self.schema();
        }
        data
    }
}
