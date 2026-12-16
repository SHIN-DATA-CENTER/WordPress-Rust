use super::{Ctx, Value, json};

pub(super) fn methods(ep: &str, item: bool) -> &'static [&'static str] {
    if ep == "menu-locations" {
        &["GET"]
    } else if item {
        &["GET", "POST", "PUT", "PATCH", "DELETE"]
    } else {
        &["GET", "POST"]
    }
}
fn properties(ep: &str) -> Value {
    let mut fields = match ep {
        "menu-locations" => {
            return json!({"name":{"type":"string","readonly":true},"description":{"type":"string","readonly":true},"menu":{"type":"integer","readonly":true}});
        }
        "menus" => json!({
            "name":{"type":"string"},"slug":{"type":"string"},"description":{"type":"string"},
            "locations":{"type":"array","items":{"type":"string","enum":["primary"]}},
            "auto_add":{"type":"boolean","enum":[false]}
        }),
        _ => json!({
            "title":{"type":["object","string"],"properties":{"raw":{"type":"string"},"rendered":{"type":"string","readonly":true}}},
            "menus":{"type":"integer","minimum":1},"parent":{"type":"integer","minimum":0},
            "status":{"type":"string","enum":["publish","draft"]},
            "menu_order":{"type":"integer","minimum":0},"target":{"type":"string","enum":["","_blank"]},
            "type":{"type":"string","enum":["custom","post_type","post_type_archive","taxonomy"]},
            "object":{"type":"string"},"object_id":{"type":"integer","minimum":0},
            "type_label":{"type":"string","readonly":true},"url":{"type":"string"},
            "attr_title":{"type":"string","readonly":true},"description":{"type":"string","readonly":true},
            "classes":{"type":"array","readonly":true},"xfn":{"type":"array","readonly":true},"invalid":{"type":"boolean","readonly":true}
        }),
    };
    fields["id"] = json!({"type":"integer","readonly":true});
    fields["meta"] = json!({"type":"object","readonly":true});
    fields["wpr_version"] = json!({"type":"integer","context":["edit"]});
    fields
}
pub(super) fn descriptor(c: &Ctx, ep: &str, item: bool, help: bool) -> Value {
    let location = ep == "menu-locations";
    let mut read =
        json!({"context":{"type":"string","enum":["view","edit","embed"],"default":"view"}});
    if !item && !location {
        read["page"] = json!({"type":"integer","minimum":1});
        read["per_page"] = json!({"type":"integer","minimum":1,"maximum":100});
        read["include"] = json!({"type":"array","items":{"type":"integer"}});
        read["exclude"] = read["include"].clone();
        read["search"] = json!({"type":"string"});
        read["order"] = json!({"type":"string","enum":["asc","desc"]});
        if ep == "menus" {
            read["slug"] = json!({"type":"array","items":{"type":"string"}});
            read["hide_empty"] = json!({"type":"boolean"});
            read["orderby"] = json!({"enum":["name","slug","id","include"]});
        } else {
            read["menus"] = read["include"].clone();
            read["parent"] = read["include"].clone();
            read["status"] =
                json!({"type":"array","items":{"type":"string","enum":["draft","publish","any"]}});
            read["orderby"] = json!({"enum":["menu_order","title","id","include"]});
        }
    }
    let mut endpoints = vec![json!({"methods":["GET"],"args":read})];
    let fields = properties(ep);
    if !location {
        let mut args = fields.clone();
        let wanted = if ep == "menus" { "name" } else { "menus" };
        args.as_object_mut()
            .unwrap()
            .retain(|key, v| v["readonly"] != true && (item || key != "wpr_version"));
        if !item {
            args[wanted]["required"] = json!(true);
        }
        let write = if item {
            vec!["POST", "PUT", "PATCH"]
        } else {
            vec!["POST"]
        };
        endpoints.push(json!({"methods":write,"args":args}));
        if item {
            endpoints.push(json!({"methods":["DELETE"],"args":{"force":{"type":"boolean","required":true},"wpr_version":{"type":"integer"}}}));
        }
    }
    let mut route = json!({"namespace":"wp/v2","methods":methods(ep,item),"endpoints":endpoints});
    if !item {
        route["_links"] = json!({"self":[{"href":format!("{}/wp-json/wp/v2/{ep}",c.base)}]});
    }
    if help {
        let title = match ep {
            "menus" => "nav_menu",
            "menu-items" => "nav_menu_item",
            _ => "menu-location",
        };
        route["schema"] = json!({"$schema":"http://json-schema.org/draft-04/schema#","title":title,"type":"object","properties":fields});
    }
    route
}
