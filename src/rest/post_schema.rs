//! Discovery describes the implemented subset of WP 7.2, not a copy of all
//! upstream arguments. In particular, plugin-private fields and password values
//! never become part of response schemas.
use super::post_routes::Resource::{self, *};
use crate::{posts::FORMATS, web::Ctx};
use serde_json::{Value, json};

const ALL: &[&str] = &["view", "edit", "embed"];
const NORMAL: &[&str] = &["view", "edit"];

fn ids() -> Value {
    json!({"type":"array","items":{"type":"integer"}})
}

/// Only read filters take the structured alternate form. Keep the
/// post payload and assignable taxonomy fields as simple ID arrays.
fn term_query(args: &mut Value, base: &str, hierarchical: bool) {
    let mut properties = json!({"terms":{"type":"array","items":{"type":"integer"},"default":[]}});
    if hierarchical {
        properties["include_children"] = json!({"type":"boolean","default":false});
    }
    let mut query = json!({
        "type":["object","array"],
        "oneOf":[
            {"title":"Term ID List","type":"array","items":{"type":"integer"}},
            {"title":"Term ID Taxonomy Query","type":"object","properties":properties,"additionalProperties":false}
        ]
    });
    args[format!("{base}_exclude")] = query.clone();
    query["oneOf"][1]["properties"]["operator"] =
        json!({"type":"string","enum":["AND","OR"],"default":"OR"});
    args[base] = query;
}

fn paging(args: &mut Value) {
    args["page"] = json!({"type":"integer","default":1,"minimum":1,"maximum":1000000});
    args["per_page"] = json!({"type":"integer","default":10,"minimum":1,"maximum":100});
    args["offset"] = json!({"type":"integer","minimum":0,"maximum":100000000});
}

fn filters(kind: &str, args: &mut Value) {
    args["search"] = json!({"type":"string"});
    args["search_semantics"] = json!({"type":"string","enum":["exact"]});
    args["search_columns"] = json!({"type":"array","items":{"type":"string","enum":["post_title","post_content","post_excerpt"]}});
    args["order"] = json!({"type":"string","default":"desc","enum":["asc","desc"]});
    args["orderby"] = json!({"type":"string","default":"date","enum":["author","date","id","include","modified","parent","relevance","slug","include_slugs","title","menu_order"]});
    args["status"] = json!({"type":"array","items":{"type":"string","enum":["publish","draft","pending","private","future","trash","inherit","any"]},"default":"publish"});
    args["slug"] = json!({"type":"array","items":{"type":"string"}});
    for key in ["include", "exclude", "author", "author_exclude"] {
        args[key] = ids();
    }
    for key in ["before", "after", "modified_before", "modified_after"] {
        args[key] = json!({"type":"string","format":"date-time"});
    }
    if kind == "attachment" {
        args["media_type"] = json!({"type":"array","items":{"type":"string","enum":["image","video","audio","application","text"]}});
        args["mime_type"] = json!({"type":"array","items":{"type":"string","enum":crate::media::binary::MIME_TYPES}});
        args["status"]["default"] = json!("inherit");
        args["parent"] = ids();
        args["parent_exclude"] = ids();
    } else if kind == "post" {
        term_query(args, "categories", true);
        term_query(args, "tags", false);
        args["sticky"] = json!({"type":"boolean"});
        args["tax_relation"] = json!({"type":"string","enum":["AND","OR"]});
        args["format"] = json!({"type":"array","items":{"type":"string","enum":FORMATS}});
    } else {
        args["parent"] = ids();
        args["parent_exclude"] = ids();
        args["menu_order"] = json!({"type":"integer"});
    }
}

fn write_args(kind: &str, args: &mut Value) {
    for key in ["date", "date_gmt"] {
        args[key] = json!({"type":"string","format":"date-time"});
    }
    for key in ["slug", "password", "template"] {
        args[key] = json!({"type":"string"});
    }
    for key in ["author", "featured_media"] {
        args[key] = json!({"type":"integer"});
    }
    for key in ["comment_status", "ping_status"] {
        args[key] = json!({"type":"string","enum":["open","closed"]});
    }
    args["status"] =
        json!({"type":"string","enum":["publish","draft","pending","private","future"]});
    args["meta"] = json!({"type":"object"});
    if kind == "post" {
        args["sticky"] = json!({"type":"boolean"});
        args["categories"] = ids();
        args["tags"] = ids();
        args["format"] = json!({"type":"string","enum":FORMATS});
    } else {
        args["parent"] = json!({"type":"integer"});
        args["menu_order"] = json!({"type":"integer"});
    }
}

pub(super) fn arguments(kind: &str, resource: Resource, method: &str) -> Value {
    if resource == MediaEdit {
        return json!({"id":{"type":"integer","required":true},"src":{"type":"string","format":"uri","required":true},
            "modifiers":{"type":"array","minItems":1,"maxItems":10,"items":{"type":"object","properties":{"type":{"type":"string","enum":["crop","flip","rotate"]},"args":{"type":"object"}}}},
            "rotation":{"type":"integer"},"flip":{"type":"object"},"x":{"type":"number"},"y":{"type":"number"},"width":{"type":"number"},"height":{"type":"number"}
        });
    }
    if resource == MediaProcess {
        return json!({"id":{"type":"integer","required":true},"action":{"type":"string","enum":["create-image-subsizes"],"required":true},"version":{"type":"integer"}});
    }
    let mut args = json!({});
    if matches!(resource, Item | Revision | Autosave | Restore) {
        args["id"] = json!({"type":"integer"});
    }
    if !matches!(resource, Collection | Item) {
        args["parent"] = json!({"type":"integer"});
    }
    if method == "GET" {
        if matches!(resource, Collection | Item) {
            args["context"] = json!({"type":"string","default":"view","enum":ALL});
        }
        if matches!(resource, Collection | Revisions | Autosaves) {
            paging(&mut args);
        }
        if resource == Collection {
            filters(kind, &mut args);
        }
    } else if method == "DELETE" {
        if matches!(resource, Item | Revision) {
            args["force"] = json!({"type":"boolean","default":false});
        }
        if resource == Item {
            args["version"] = json!({"type":"integer"});
        }
    } else {
        if kind == "attachment" && matches!(resource, Collection | Item) {
            for field in ["title", "description", "caption", "slug", "alt_text"] {
                args[field] = json!({"type":"string"});
            }
            args["comment_status"] = json!({"type":"string","enum":["open","closed"]});
            args["post"] = json!({"type":"integer","minimum":0});
            args["author"] = json!({"type":"integer","minimum":1});
            if resource == Item {
                args["id"] = json!({"type":"integer","minimum":1});
                args["status"] = json!({"type":"string","enum":["inherit"]});
                args["version"] = json!({"type":"integer"});
            }
            return args;
        }
        if matches!(resource, Collection | Item | Autosaves) {
            for key in ["title", "content", "excerpt"] {
                args[key] =
                    json!({"type":["string","object"],"properties":{"raw":{"type":"string"}}});
            }
            if resource != Collection {
                args["autosave_id"] = json!({"type":"integer"});
            }
        }
        if resource == Autosaves && matches!(kind, "post" | "page") {
            args["meta"] = json!({"type":"object","properties":{"footnotes":{"type":"string"}}});
        }
        if matches!(resource, Collection | Item) {
            write_args(kind, &mut args);
        }
        if resource != Collection {
            args["version"] = json!({"type":"integer"});
        }
    }
    if let Some(map) = args.as_object_mut() {
        for v in map.values_mut() {
            v["required"] = json!(false);
        }
    }
    args
}

fn text_object(context: &[&str], protected: bool, history: bool) -> Value {
    let mut field = json!({"type":"object","context":context,"properties":{
        "raw":{"type":"string","context":["edit"]},
        "rendered":{"type":"string","readonly":true,"context":context}
    }});
    if history {
        field["properties"]["raw"]["context"] = json!(NORMAL);
    } else if protected {
        field["properties"]["protected"] =
            json!({"type":"boolean","readonly":true,"context":context});
    }
    field
}

// Native content types share the same post controller, but only declared
// public fields and assigned taxonomies belong in the discoverable shape.
// Editor-only fields remain behind the separate authorized edit context.
pub(super) fn details(c: &Ctx, kind: &str, resource: Resource, route: &mut Value) {
    if !matches!(resource, Collection | Item) {
        return;
    }
    let help = route.get("schema").is_some();
    let collection = resource == Collection;
    if collection && kind == "post" && !c.registry.taxonomies.contains_key("ignore_sticky") {
        route["endpoints"][0]["args"]["ignore_sticky"] =
            json!({"type":"boolean","default":true,"required":false});
    }
    for tax in c.registry.taxes(kind) {
        if collection {
            let filters = &mut route["endpoints"][0]["args"];
            term_query(filters, tax, c.registry.hierarchical(tax));
            filters["tax_relation"] = json!({"type":"string","enum":["AND","OR"]});
        }
        route["endpoints"][1]["args"][tax] = ids();
        if help {
            let field = &mut route["schema"]["properties"][tax];
            *field = ids();
            field["context"] = json!(NORMAL);
        }
    }
    let mut readable = json!({});
    let mut writable = json!({});
    if let Some(fields) = c.registry.schema(kind, false).as_object() {
        for (key, data) in fields {
            let scalar = &data["type"];
            readable[key] = json!({"type":scalar,"description":data["label"]});
            writable[key] = json!({"type":[scalar,"null"],"description":data["label"]});
        }
    }
    if kind == "wp_block" {
        let sync = crate::blocks::patterns::SYNC;
        writable[sync] = json!({"type":["string","null"],"enum":["partial","unsynced",null]});
        if help {
            let fields = &mut route["schema"]["properties"];
            fields[sync] = json!({"type":["string","null"],"enum":["","partial","unsynced",null],"context":NORMAL,"readonly":true});
            fields["wpr_pattern_sync_unavailable"] =
                json!({"type":"boolean","readonly":true,"context":["edit"]});
        }
    }
    if writable != json!({}) {
        route["endpoints"][1]["args"]["meta"]["properties"] = writable;
    }
    if help && readable != json!({}) {
        route["schema"]["properties"]["meta"]["properties"] = readable;
    }
}

pub(super) fn schema(kind: &str, resource: Resource) -> Value {
    let history = !matches!(
        resource,
        Collection | Item | Restore | MediaEdit | MediaProcess
    );
    let title = if history {
        format!("{kind}-revision")
    } else {
        kind.to_owned()
    };
    let contexts = if history { NORMAL } else { ALL };
    let mut p = json!({
        "id":{"type":"integer","readonly":true,"context":contexts},
        "date":{"type":"string","format":"date-time","context":contexts},
        "date_gmt":{"type":"string","format":"date-time","context":NORMAL},
        "slug":{"type":"string","context":contexts},
        "author":{"type":"integer","context":contexts},
        "title":text_object(contexts,false,history),
        "content":text_object(NORMAL,true,history),
        "excerpt":text_object(contexts,true,history),
    });
    for key in ["modified", "modified_gmt"] {
        p[key] = json!({"type":"string","format":"date-time","context":NORMAL,"readonly":true});
    }
    if history {
        if matches!(kind, "post" | "page") {
            p["meta"] = json!({"type":"object","context":["edit"],"readonly":true,"properties":{"footnotes":{"type":"string"}}});
        }
        p["parent"] = json!({"type":"integer","context":NORMAL,"readonly":true});
    } else {
        p["guid"] = text_object(NORMAL, false, false);
        p["guid"]["readonly"] = json!(true);
        p["type"] = json!({"type":"string","readonly":true,"context":ALL});
        p["link"] = json!({"type":"string","format":"uri","readonly":true,"context":ALL});
        p["featured_media"] = json!({"type":"integer","context":ALL});
        p["meta"] = json!({"type":"object","context":NORMAL});
        p["version"] = json!({"type":"integer","readonly":true,"context":["edit"]});
        for key in ["status", "comment_status", "ping_status", "template"] {
            p[key] = json!({"type":"string","context":NORMAL});
        }
        for key in ["permalink_template", "generated_slug"] {
            p[key] = json!({"type":"string","readonly":true,"context":["edit"]});
        }
        if kind == "attachment" {
            p["caption"] = text_object(ALL, false, false);
            p["description"] = text_object(NORMAL, false, false);
            p["alt_text"] = json!({"type":"string","context":ALL});
            p["mime_type"] = json!({"type":"string","context":ALL,"readonly":true});
            p["media_type"] =
                json!({"type":"string","enum":["image","file"],"context":ALL,"readonly":true});
            p["media_details"] = json!({"type":"object","context":ALL,"readonly":true});
            p["source_url"] = json!({"type":["string","null"],"context":ALL,"readonly":true});
            p["post"] = json!({"type":["integer","null"],"context":NORMAL});
            p["missing_image_sizes"] = json!({"type":"array","items":{"type":"string"},"context":["edit"],"readonly":true});
        } else if kind == "post" {
            p["sticky"] = json!({"type":"boolean","context":NORMAL});
            p["format"] = json!({"type":"string","context":NORMAL,"enum":FORMATS});
            for key in ["categories", "tags"] {
                p[key] = ids();
                p[key]["context"] = json!(NORMAL);
            }
        } else {
            for key in ["parent", "menu_order"] {
                p[key] = json!({"type":"integer","context":NORMAL});
            }
        }
    }
    json!({"$schema":"http://json-schema.org/draft-04/schema#","title":title,"type":"object","properties":p})
}
