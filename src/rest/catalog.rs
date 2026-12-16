//! Read-only discovery and projection for keyed WP 7.2 dictionaries and search.
//! A capability name describes an operation, never the current user's grant.
use crate::{
    auth::Role,
    error::{Fault, Result},
    posts, terms,
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};

const ALL: &[&str] = &["view", "edit", "embed"];
const READ: &[&str] = &["view", "embed"];
const REGULAR: &[&str] = &["view", "edit"];
const EDIT: &[&str] = &["edit"];
const SEARCH_TYPES: &[&str] = &["post", "term", "post-format"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Resource {
    Types,
    Statuses,
    Taxonomies,
    Search,
}
use Resource::*;

pub(super) fn identify(ep: &str) -> Option<Resource> {
    Some(match ep {
        "types" => Types,
        "statuses" => Statuses,
        "taxonomies" => Taxonomies,
        "search" => Search,
        _ => return None,
    })
}
impl Resource {
    fn ep(self) -> &'static str {
        match self {
            Types => "types",
            Statuses => "statuses",
            Taxonomies => "taxonomies",
            Search => "search",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Types => "type",
            Statuses => "status",
            Taxonomies => "taxonomy",
            Search => "search-result",
        }
    }
    fn contexts(self) -> &'static [&'static str] {
        if self == Search { READ } else { ALL }
    }
    fn missing(self) -> Fault {
        let (code, why) = match self {
            Types => ("rest_type_invalid", "Invalid type."),
            Statuses => ("rest_status_invalid", "Invalid status."),
            Taxonomies => ("rest_taxonomy_invalid", "Invalid taxonomy."),
            Search => return Fault::not_found(),
        };
        Fault(StatusCode::NOT_FOUND, code, why.into())
    }
    fn schema(self, c: &Ctx) -> Value {
        let mut fields = json!({});
        {
            let mut add = |keys: &str, kind: Value, context: &[&str]| {
                for key in keys.split_whitespace() {
                    fields[key] = json!({"type":kind,"context":context,"readonly":true});
                }
            };
            if self != Search {
                add("name slug", json!("string"), ALL);
            }
            if matches!(self, Taxonomies | Types) {
                add("rest_base rest_namespace", json!("string"), ALL);
                add("description", json!("string"), REGULAR);
                add("hierarchical", json!("boolean"), REGULAR);
                add("visibility labels capabilities", json!("object"), EDIT);
            }
            match self {
                Types => {
                    add("viewable", json!("boolean"), EDIT);
                    add("supports", json!("object"), EDIT);
                    add("has_archive", json!(["string", "boolean"]), REGULAR);
                    add("taxonomies", json!("array"), REGULAR);
                    add("icon", json!(["string", "null"]), ALL);
                    add("template", json!("array"), ALL);
                    add("template_lock", json!(["string", "boolean"]), ALL);
                    add("archive", json!("string"), REGULAR);
                    add("meta_fields", json!("object"), REGULAR);
                    add("wpr_templates wpr_blocks", json!("array"), REGULAR);
                    add("wpr_footnotes", json!("boolean"), REGULAR);
                    add("wpr_default_post_format", json!("string"), REGULAR);
                }
                Taxonomies => {
                    add("show_cloud", json!("boolean"), EDIT);
                    add("types", json!("array"), REGULAR);
                }
                Statuses => {
                    add("private protected show_in_list", json!("boolean"), EDIT);
                    add("public queryable date_floating", json!("boolean"), REGULAR);
                }
                Search => {
                    add("id", json!(["integer", "string"]), READ);
                    add("title url type subtype", json!("string"), READ);
                }
            }
        }
        match self {
            Types => fields["taxonomies"]["items"] = json!({"type":"string"}),
            Taxonomies => fields["types"]["items"] = json!({"type":"string"}),
            Search => {
                fields["type"]["enum"] = json!(SEARCH_TYPES);
                fields["subtype"]["enum"] = json!(subtypes(c));
                fields["url"]["format"] = json!("uri");
            }
            Statuses => {}
        }
        json!({"$schema":"http://json-schema.org/schema#","type":"object","title":self.key(),"properties":fields})
    }
    fn describe(self, c: &Ctx, item: bool, help: bool) -> Value {
        let mut args = json!({"context":{"type":"string","enum":self.contexts(),"default":"view","required":false}});
        if item {
            args[self.key()] = json!({"type":"string","required":true});
        } else if self == Taxonomies {
            args["type"] = json!({"type":"string","required":false});
        } else if self == Search {
            let mut kinds = subtypes(c);
            kinds.push("any".into());
            args["type"] = json!({"type":"string","enum":SEARCH_TYPES,"default":"post"});
            args["subtype"] =
                json!({"type":"array","items":{"type":"string","enum":kinds},"default":["any"]});
            args["page"] = json!({"type":"integer","default":1,"minimum":1,"maximum":1000000});
            args["per_page"] = json!({"type":"integer","default":10,"minimum":1,"maximum":100});
            args["offset"] = json!({"type":"integer","minimum":0,"maximum":100000000});
            args["search"] = json!({"type":"string"});
            for filter in ["include", "exclude"] {
                args[filter] = json!({"type":"array","items":{"type":"integer","minimum":1}});
            }
        }
        let mut v = json!({"namespace":"wp/v2","methods":["GET"],"endpoints":[{"methods":["GET"],"args":args}]});
        if !item {
            v["_links"] =
                json!({"self":[{"href":format!("{}/wp-json/wp/v2/{}",c.base,self.ep())}]});
        }
        if help {
            v["schema"] = self.schema(c);
        }
        v
    }
    pub(super) fn register(self, c: &Ctx, help: bool, routes: &mut Value) {
        let base = format!("/wp/v2/{}", self.ep());
        routes[&base] = self.describe(c, false, help);
        if self != Search {
            routes[format!(r"{base}/(?P<{}>[\w-]+)", self.key())] = self.describe(c, true, help);
        }
    }
}
fn subtypes(c: &Ctx) -> Vec<String> {
    let mut kinds = c.registry.public_types();
    kinds.extend(["category".into(), "post_tag".into()]);
    kinds.extend(c.registry.taxonomies.keys().cloned());
    kinds.sort();
    kinds.dedup();
    kinds
}

fn records(c: &Ctx, resource: Resource) -> Result<Value> {
    let mut dict = json!({});
    match resource {
        Statuses => {
            for (id, label) in [
                ("publish", "Published"),
                ("draft", "Draft"),
                ("pending", "Pending Review"),
                ("private", "Private"),
                ("future", "Scheduled"),
                ("trash", "Trash"),
            ] {
                if id != "publish" && !c.at_least(Role::Contributor) {
                    continue;
                }
                dict[id] = json!({"name":label,"slug":id,"public":id=="publish","private":id=="private","protected":matches!(id,"draft"|"pending"|"future"),"date_floating":matches!(id,"draft"|"pending"),"queryable":id=="publish","show_in_list":id!="trash"})
            }
        }
        Taxonomies => {
            for (id, spec) in &c.registry.taxonomies {
                dict[id] = json!({"name":spec.label,"slug":id,"description":"","hierarchical":spec.hierarchical,"rest_base":id,"rest_namespace":"wp/v2","types":spec.types});
            }
            for (id, label) in [("category", "Categories"), ("post_tag", "Tags")] {
                dict[id] = json!({"name":label,"slug":id,"description":"","hierarchical":id=="category","rest_base":terms::route_name(id),"rest_namespace":"wp/v2","types":["post"]})
            }
        }
        Types => {
            for (id, label) in &c.registry.types {
                dict[id] = json!({"name":label,"slug":id,"description":"","hierarchical":false,"rest_base":id,"rest_namespace":"wp/v2","taxonomies":[],"has_archive":true,"archive":format!("{}/{id}/",c.base)});
            }
            for (id, label) in [
                ("post", "Posts"),
                ("page", "Pages"),
                ("attachment", "Media"),
                ("wp_block", "Patterns"),
                ("wp_navigation", "Navigation"),
            ] {
                if id.starts_with("wp_") && !c.at_least(Role::Editor) {
                    continue;
                }
                dict[id] = json!({"name":label,"slug":id,"description":"","hierarchical":id=="page","rest_base":posts::endpoint(id),"rest_namespace":"wp/v2","taxonomies":if id=="post"{vec!["category","post_tag"]}else{vec![]},"has_archive":false})
            }
            let active = if c.at_least(Role::Contributor) {
                Some(crate::themes::active(c.db)?)
            } else {
                None
            };
            if let Some(types) = dict.as_object_mut() {
                for (id, info) in types {
                    let edit = if id == "post" {
                        c.at_least(Role::Contributor)
                    } else {
                        c.at_least(Role::Editor)
                    };
                    info["meta_fields"] = c.registry.schema(id, edit);
                    if edit && let Some(theme) = &active {
                        if id == "post" {
                            info["wpr_default_post_format"] = json!(posts::formats::default(c)?);
                        }
                        let blocks = c.registry.choices(id);
                        if !blocks.is_empty() {
                            info["wpr_blocks"] = json!(blocks);
                        }
                        info["wpr_templates"] = theme.choices(id);
                        info["wpr_footnotes"] = json!(c.registry.core_notes(id));
                    }
                    if let Some(taxes) = info["taxonomies"].as_array_mut() {
                        taxes.extend(c.registry.taxes(id).map(|tax| json!(tax)));
                    }
                }
            }
        }
        Search => return Err(Fault::not_found()),
    }
    Ok(dict)
}

fn type_details(key: &str, value: &mut Value) {
    let (singular, icon) = match key {
        "post" => ("Post", Some("dashicons-admin-post")),
        "page" => ("Page", Some("dashicons-admin-page")),
        "attachment" => ("Media", Some("dashicons-admin-media")),
        "wp_block" => ("Pattern", None),
        "wp_navigation" => ("Navigation", None),
        _ => (value["name"].as_str().unwrap_or(key), None),
    };
    value["labels"] = json!({"name":value["name"],"singular_name":singular});
    value["icon"] = json!(icon);
    value["template"] = json!([]);
    value["template_lock"] = json!(false);
    let internal = matches!(key, "wp_block" | "wp_navigation");
    value["viewable"] = json!(!internal);
    value["visibility"] = json!({"show_ui":true,"show_in_nav_menus":!internal&&key!="attachment"});
    // Supported native editor features, not every feature in the PHP registry.
    let common = match key {
        "post" => "title editor author thumbnail excerpt comments revisions post-formats",
        "page" => "title editor author thumbnail comments revisions page-attributes",
        "attachment" => "title author",
        "wp_block" | "wp_navigation" => "title editor revisions",
        _ => "title editor author excerpt thumbnail revisions",
    };
    let mut supports = json!({});
    for feature in common.split_whitespace() {
        supports[feature] = json!(true);
    }
    if value["meta_fields"]
        .as_object()
        .is_some_and(|m| !m.is_empty())
    {
        supports["custom-fields"] = json!(true);
    }
    value["supports"] = supports;
    let noun = match key {
        "page" => "pages",
        "wp_block" => "blocks",
        _ => "posts",
    };
    value["capabilities"] = match key {
        "wp_navigation" => {
            json!({"edit_posts":"edit_theme_options","create_posts":"edit_theme_options","publish_posts":"edit_theme_options"})
        }
        "attachment" => json!({"edit_posts":"edit_posts","create_posts":"upload_files"}),
        _ => {
            json!({"edit_posts":format!("edit_{noun}"),"create_posts":format!("edit_{noun}"),"publish_posts":format!("publish_{noun}"),"delete_posts":format!("delete_{noun}")})
        }
    };
}
fn taxonomy_details(key: &str, value: &mut Value) {
    let singular = match key {
        "category" => "Category",
        "post_tag" => "Tag",
        _ => value["name"].as_str().unwrap_or(key),
    };
    value["labels"] = json!({"name":value["name"],"singular_name":singular});
    value["visibility"] = json!({"public":true,"publicly_queryable":true,"show_ui":true,
        "show_admin_column":matches!(key,"category"|"post_tag"),"show_in_nav_menus":true,"show_in_quick_edit":false});
    value["capabilities"] = json!({"assign_terms":"edit_posts","manage_terms":"manage_categories","edit_terms":"manage_categories","delete_terms":"manage_categories"});
    value["show_cloud"] = json!(true);
}
fn decorate(c: &Ctx, resource: Resource, key: &str, value: &mut Value) {
    let api = format!("{}/wp-json/wp/v2", c.base);
    match resource {
        Types => type_details(key, value),
        Taxonomies => taxonomy_details(key, value),
        Statuses => {
            let href = if key == "publish" {
                format!("{api}/posts")
            } else {
                format!("{api}/posts?status={key}")
            };
            value["_links"] = json!({"archives":[{"href":href}]});
            return;
        }
        Search => return,
    }
    let base = value["rest_base"].as_str().unwrap_or(key);
    value["_links"] = json!({"collection":[{"href":format!("{api}/{}",resource.ep())}],
        "wp:items":[{"href":format!("{api}/{base}")}],
        "curies":[{"name":"wp","href":"https://api.w.org/{rel}","templated":true}]});
}
fn can_edit(c: &Ctx, r: Resource, id: &str) -> bool {
    match r {
        Types => c.at_least(posts::editable_kind(id)),
        Taxonomies => c.registry.taxonomies.get(id).map_or_else(
            || c.at_least(Role::Contributor),
            |spec| {
                spec.types
                    .iter()
                    .any(|kind| c.at_least(posts::editable_kind(kind)))
            },
        ),
        Statuses => c.at_least(Role::Contributor),
        Search => false,
    }
}
fn denied(c: &Ctx, code: &'static str) -> Fault {
    Fault(
        if c.user.is_some() {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::UNAUTHORIZED
        },
        code,
        "You cannot read this resource in the requested context.".into(),
    )
}
const RESERVED: &[&str] = &["inherit", "auto-draft"];
fn dictionary(c: &Ctx, r: &Http, res: Resource, key: Option<&str>) -> Result<Value> {
    let context = r.q.only("context", res.contexts(), "view")?;
    if context == "edit" && key.is_none() && !c.at_least(Role::Contributor) {
        return Err(denied(c, "rest_cannot_view"));
    }
    if res == Statuses
        && let Some(name) = key
    {
        if RESERVED.contains(&name)
            || matches!(name, "future" | "draft" | "pending" | "private" | "trash")
                && !c.at_least(Role::Contributor)
        {
            return Err(denied(c, "rest_cannot_read_status"));
        }
        if context == "edit" && !c.at_least(Role::Contributor) {
            return Err(denied(c, "rest_forbidden_context"));
        }
    }
    let mut all = records(c, res)?;
    let schema = res.schema(c);
    let fields = &schema["properties"];
    if let Some(name) = key {
        if all.get(name).is_none() {
            return Err(res.missing());
        }
        if context == "edit" && !can_edit(c, res, name) {
            return Err(denied(c, "rest_forbidden_context"));
        }
    }
    let filter = if res == Taxonomies && key.is_none() {
        r.q.text("type", "")
    } else {
        ""
    };
    let items = all.as_object_mut().ok_or_else(Fault::not_found)?;
    items.retain(|name, value| {
        key.is_none_or(|k| name == k)
            && (context != "edit" || can_edit(c, res, name))
            && (filter.is_empty()
                || value["types"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v == filter)))
    });
    for (name, value) in items.iter_mut() {
        decorate(c, res, name, value);
        if let Some(obj) = value.as_object_mut() {
            obj.retain(|k, _| {
                k == "_links"
                    || fields[k]["context"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v == context.as_str()))
            });
        }
    }
    if let Some(name) = key {
        return items.remove(name).ok_or_else(|| res.missing());
    }
    Ok(all)
}

pub(super) fn route(c: &Ctx, r: &Http, res: Resource, parts: &[&str]) -> Result<Response> {
    let options = r.method == Method::OPTIONS;
    let key = match parts {
        [] => None,
        [id] if res != Search
            && !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) =>
        {
            Some(*id)
        }
        _ if options => return Ok(ok(json!([]))),
        _ => return Err(Fault::not_found()),
    };
    let mut permit = true;
    let mut response = if options {
        permit = if res == Search {
            res.contexts().contains(&r.q.text("context", "view"))
        } else {
            match dictionary(c, r, res, key) {
                Ok(_) => true,
                Err(e) if e.0.is_client_error() => false,
                Err(e) => return Err(e),
            }
        };
        ok(r.q.project(res.describe(c, key.is_some(), true))?)
    } else if !r.read() {
        return Err(Fault::not_found());
    } else if res == Search {
        super::search::route(c, r)?
    } else {
        ok(r.q.project(dictionary(c, r, res, key)?)?)
    };
    if permit {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
    }
    Ok(response)
}
