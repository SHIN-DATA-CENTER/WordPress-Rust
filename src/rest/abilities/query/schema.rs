use super::{Query, STATUSES, TYPES, Value, json};
use crate::users::collection::ROLES;

fn date() -> Value {
    let instant = json!({"type":["string","null"],"format":"date-time"});
    json!({"type":"object","properties":{"site":instant,"gmt":instant},"additionalProperties":false})
}
fn list(items: Value) -> Value {
    json!({"type":"array","uniqueItems":true,"minItems":1,"maxItems":100,"items":items})
}
fn roles() -> Value {
    json!({"type":"string","enum":ROLES.iter().map(|role|role.as_str()).collect::<Vec<_>>()})
}
fn paths(properties: &Value) -> Vec<String> {
    let mut names = vec![];
    for (name, prop) in properties.as_object().unwrap() {
        names.push(name.clone());
        if let Some(children) = prop["properties"].as_object() {
            names.extend(children.keys().map(|k| format!("{name}.{k}")));
        }
    }
    names
}

impl Query {
    pub(in crate::rest::abilities) fn properties(self) -> Value {
        let string = json!({"type":"string"});
        let mut props = json!({"id":{"type":"integer"},"link":string,"slug":string});
        match self {
            Self::Content => {
                props["type"] = json!({"type":"string","enum":TYPES});
                props["status"] = json!({"type":"string","enum":STATUSES});
                props["parent"] = json!({"type":"integer","minimum":0});
                props["author"] = json!({"type":"object","properties":{
                    "id":{"type":"integer"},"slug":{"type":["string","null"]},"name":{"type":["string","null"]}
                },"additionalProperties":false});
                for name in ["date", "modified"] {
                    props[name] = date();
                }
                for name in ["title", "content", "excerpt"] {
                    props[name] = json!({"type":"object","properties":{"raw":string,"rendered":string},"additionalProperties":false});
                    if name != "title" {
                        props[name]["properties"]["protected"] = json!({"type":"boolean"});
                    }
                }
            }
            Self::Users => {
                for name in [
                    "name",
                    "description",
                    "url",
                    "username",
                    "first_name",
                    "last_name",
                    "nickname",
                    "locale",
                ] {
                    props[name] = string.clone();
                }
                props["registered"] = date();
                props["roles"] = json!({"type":"array","items":roles()});
                props["avatar_urls"] = json!({"type":"object"});
                props["email"] = json!({"type":["string","null"],"format":"email"});
            }
        }
        props
    }
    pub(super) fn paths(self) -> Vec<String> {
        paths(&self.properties())
    }
    pub(in crate::rest::abilities) fn schemas(self) -> (Value, Value) {
        let id = json!({"type":"integer","minimum":1});
        let name = json!({"type":"string","minLength":1,"maxLength":255});
        let mut filters = json!({"type":"object","additionalProperties":false,"properties":{"ids":list(id.clone()),"slugs":list(name.clone())}});
        let mut input = json!({"type":"object","additionalProperties":false,"properties":{
            "pagination":{"type":"object","additionalProperties":false,"properties":{
                "page":{"type":"integer","minimum":1,"maximum":1000000},"per_page":{"type":"integer","minimum":1,"maximum":100}
            }},
            "fields":{"type":"array","uniqueItems":true,"items":{"type":"string","enum":self.paths()}}
        }});
        match self {
            Self::Content => {
                input["required"] = json!(["where"]);
                filters["required"] = json!(["type"]);
                filters["properties"]["type"] = json!({"type":"string","enum":TYPES});
                filters["properties"]["parent"] = json!({"type":"integer","minimum":0});
                filters["properties"]["status"] = list(json!({"type":"string","enum":STATUSES}));
                filters["properties"]["author"] = json!({"type":"object","additionalProperties":false,"minProperties":1,
                    "properties":{"id":id,"slug":name}});
            }
            Self::Users => {
                input["default"] = json!({});
                filters["properties"]["usernames"] = list(name);
                filters["properties"]["roles"] = list(roles());
                filters["properties"]["has_published_posts"] = json!({"anyOf":[
                    {"type":"boolean","enum":[true]},list(json!({"type":"string","enum":TYPES}))
                ]});
            }
        }
        input["properties"]["where"] = filters;
        let output = json!({"type":"object","required":["items","pagination"],"additionalProperties":false,"properties":{
            "items":{"type":"array","items":{"type":"object","properties":self.properties(),"required":["id"],"additionalProperties":false}},
            "pagination":{"type":"object","required":["total","total_pages"],"additionalProperties":false,"properties":{
                "total":{"type":"integer","minimum":0},"total_pages":{"type":"integer","minimum":0}
            }}
        }});
        (input, output)
    }
}
