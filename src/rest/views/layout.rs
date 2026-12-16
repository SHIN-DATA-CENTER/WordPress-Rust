//! A view is descriptive. It does not select, publish or modify records.
use super::{Entity, Lang};
use serde_json::{Value, json};

fn form(name: &str, lang: Lang) -> Value {
    let regular = |id: &str| json!({"id":id,"layout":{"type":"regular","labelPosition":"none"}});
    let excerpt = json!({"id":"excerpt","layout":{"type":"panel","labelPosition":"top","showPlaceholderIfEmpty":true}});
    let author = json!({"id":"author","layout":{"type":"panel","showPlaceholderIfEmpty":true}});
    let fields = match name {
        "attachment" => {
            let mut fields: Vec<_> = ["title", "alt_text", "caption", "description"]
                .into_iter()
                .map(|id| json!({"id":id,"layout":{"type":"regular","labelPosition":"top"}}))
                .collect();
            fields.extend([
                json!("date"),
                author,
                json!("filename"),
                json!("mime_type"),
                json!("filesize"),
                json!("media_dimensions"),
                json!("attached_to"),
            ]);
            fields
        }
        "wp_block" => vec![
            excerpt,
            regular("post-content-info"),
            json!("sync-status"),
            json!("revisions"),
        ],
        "wp_navigation" => vec![
            json!("title"),
            json!("last_edited_date"),
            json!("revisions"),
        ],
        _ => {
            let mut fields = vec![regular("featured_media"), regular("post-content-info")];
            if name != "page" {
                fields.push(excerpt);
            }
            let mut status = vec![
                regular("status"),
                json!("scheduled_date"),
                json!("password"),
            ];
            if name == "post" {
                status.push(json!("sticky"));
            }
            fields.extend([
                json!({"id":"status","label":lang.label("Status","ステータス"),"layout":{"type":"panel","summary":"status"},"children":status}),
                json!({"id":"date","layout":{"type":"panel","summary":"publish_date"}}),
                json!("slug"),author,json!("template")
            ]);
            if matches!(name, "post" | "page") {
                fields.push(json!({"id":"discussion","label":lang.label("Discussion","ディスカッション"),"layout":{"type":"panel","summary":"discussion"},"children":[regular("comment_status")]}));
            }
            if name == "page" {
                fields.push(json!("parent"));
            }
            if name == "post" {
                fields.push(json!("format"));
            }
            fields.push(json!("revisions"));
            fields
        }
    };
    json!({"layout":{"type":"panel"},"fields":fields})
}

pub(super) fn config(entity: &Entity<'_>, lang: Lang) -> Value {
    let mut view = json!({"type":"table","filters":[],"sort":{"field":"title","direction":"asc"},"perPage":20,"fields":["author","status"],"titleField":"title"});
    let mut layouts = json!({"table":{},"grid":{},"list":{}});
    let title = match (entity.kind, entity.name) {
        ("postType", "post") => lang.label("All Posts", "投稿一覧"),
        ("postType", "page") => lang.label("All Pages", "固定ページ一覧"),
        ("postType", "attachment") => lang.label("All Media", "すべてのメディア"),
        ("postType", "wp_block") => lang.label("All patterns", "すべてのパターン"),
        _ => lang.label("All items", "すべての項目"),
    };
    let mut views = vec![json!({"slug":"all","title":title})];
    let form = match entity.kind {
        "root" => {
            json!({"layout":{"type":"regular","labelPosition":"top"},"fields":["title","description","site_logo","site_icon"]})
        }
        "taxonomy" => json!({}),
        _ => form(entity.name, lang),
    };
    match (entity.kind, entity.name) {
        ("postType", "page") => {
            view["type"] = json!("list");
            view["showLevels"] = json!(true);
            view["mediaField"] = json!("featured_media");
            layouts["table"] = json!({"layout":{"styles":{"author":{"align":"start"}}}});
            for (slug, status, en, ja) in [
                ("published", "publish", "Published", "公開済み"),
                ("future", "future", "Scheduled", "予約済み"),
                ("drafts", "draft", "Drafts", "下書き"),
                ("pending", "pending", "Pending", "保留中"),
                ("private", "private", "Private", "非公開"),
                ("trash", "trash", "Trash", "ゴミ箱"),
            ] {
                views.push(json!({"slug":slug,"title":lang.label(en,ja),
                    "view":{"filters":[{"field":"status","operator":"isAny","value":status,"isLocked":true}]}}));
            }
        }
        ("postType", "wp_block") => {
            let layout = json!({"badgeFields":["sync-status"]});
            layouts = json!({"table":{"layout":{"styles":{"author":{"width":"1%","align":"start"}}}},"grid":{"layout":layout}});
            view = json!({"type":"grid","perPage":20,"titleField":"title","mediaField":"preview","fields":["sync-status"],"filters":[],"layout":layout});
            views[0]["slug"] = json!("all-patterns");
        }
        ("postType", "attachment") => view["fields"] = json!(["author", "date"]),
        ("postType", "wp_navigation") => view["fields"] = json!(["last_edited_date"]),
        _ => {}
    }
    json!({"version":1,"default_view":view,"default_layouts":layouts,"view_list":views,"form":form})
}
