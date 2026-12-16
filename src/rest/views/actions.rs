//! Labels describing existing REST operations. No PHP hooks, implicit
//! record permissions or executable scripts are exposed by this endpoint.
use super::{Entity, Lang};
use serde_json::{Value, json};

pub(super) fn list(entity: &Entity<'_>, lang: Lang) -> Vec<Value> {
    if entity.kind != "postType" {
        return vec![];
    }
    let mut actions = vec![];
    let mut add = |id: &str, label: &str, mut properties: Value| {
        properties["id"] = json!(id);
        properties["label"] = json!(label);
        properties["origin"] = json!({"registeredBy":"core"});
        actions.push(properties)
    };
    if !matches!(entity.name, "wp_block" | "wp_navigation" | "attachment") {
        add(
            "view-post",
            lang.label("View", "表示"),
            json!({"isPrimary":true}),
        );
    }
    if entity.name != "attachment" {
        add(
            "view-post-revisions",
            lang.label("View revisions", "リビジョンを表示"),
            json!({"context":"list"}),
        );
    }
    let rename = lang.label("Rename", "名前を変更");
    add(
        "rename-post",
        rename,
        json!({"modalHeader":rename,"modalFocusOnMount":"firstContentElement"}),
    );
    if entity.name == "page" {
        let order = lang.label("Order", "順序");
        add(
            "order-pages",
            order,
            json!({"modalHeader":order,"modalFocusOnMount":"firstContentElement"}),
        );
    }
    if entity.name == "wp_block" {
        add(
            "export-pattern",
            lang.label("Export as JSON", "JSON としてエクスポート"),
            json!({}),
        );
    }
    if entity.name != "attachment" {
        add(
            "restore",
            lang.label("Restore", "復元"),
            json!({"isPrimary":true,"supportsBulk":true}),
        );
        add(
            "move-to-trash",
            lang.label("Trash", "ゴミ箱へ移動"),
            json!({"isPrimary":true,"supportsBulk":true,"hideModalHeader":true,"modalFocusOnMount":"firstContentElement"}),
        );
    }
    add(
        "permanently-delete",
        lang.label("Permanently delete", "完全に削除する"),
        json!({"supportsBulk":true,"hideModalHeader":true,"modalFocusOnMount":"firstContentElement"}),
    );
    actions
}
