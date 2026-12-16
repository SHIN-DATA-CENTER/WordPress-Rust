//! Curated, serializable field definitions, not JS renderers or record values.
use super::{Entity, Lang};
use serde_json::{Value, json};

type Field = (&'static str, &'static str, &'static str, &'static str);
const SITE: &[Field] = &[
    ("description", "text", "Site Tagline", "キャッチフレーズ"),
    ("site_icon", "media", "Site Icon", "サイトアイコン"),
    ("site_logo", "media", "Site Logo", "サイトロゴ"),
    ("title", "text", "Site Title", "サイトのタイトル"),
];
const MEDIA: &[Field] = &[
    ("alt_text", "text", "Alt text", "代替テキスト"),
    ("attached_to", "text", "Attached to", "添付先"),
    ("author", "integer", "Author", "投稿者"),
    ("caption", "text", "Caption", "キャプション"),
    ("date", "datetime", "Date added", "追加日"),
    ("description", "text", "Description", "説明"),
    ("filename", "text", "File name", "ファイル名"),
    ("filesize", "text", "File size", "ファイルサイズ"),
    ("media_dimensions", "text", "Dimensions", "画像のサイズ"),
    ("media_thumbnail", "media", "Thumbnail", "サムネイル"),
    ("mime_type", "text", "File type", "ファイル形式"),
    ("modified", "datetime", "Date modified", "更新日"),
    ("title", "text", "Title", "タイトル"),
];
const CONTENT: &[Field] = &[
    ("author", "integer", "Author", "投稿者"),
    ("comment_status", "text", "Comments", "コメント"),
    ("date", "datetime", "Date", "日付"),
    ("discussion", "text", "Discussion", "ディスカッション"),
    ("excerpt", "text", "Excerpt", "抜粋"),
    (
        "featured_media",
        "media",
        "Featured Image",
        "アイキャッチ画像",
    ),
    ("format", "text", "Format", "投稿フォーマット"),
    ("last_edited_date", "datetime", "Last edited", "最終更新日"),
    ("parent", "text", "Parent", "親ページ"),
    ("password", "text", "Password", "パスワード"),
    (
        "post-content-info",
        "text",
        "Post content information",
        "コンテンツ情報",
    ),
    ("publish_date", "datetime", "Publish date", "公開日"),
    ("scheduled_date", "datetime", "Scheduled Date", "公開予定日"),
    ("slug", "text", "Slug", "スラッグ"),
    ("status", "text", "Status", "ステータス"),
    ("sticky", "boolean", "Sticky", "先頭に固定"),
    ("template", "text", "Template", "テンプレート"),
    ("title", "text", "Title", "タイトル"),
];
const PATTERN: &[Field] = &[
    ("last_edited_date", "datetime", "Last edited", "最終更新日"),
    (
        "post-content-info",
        "text",
        "Post content information",
        "コンテンツ情報",
    ),
    ("excerpt", "text", "Description", "説明"),
    ("sync-status", "text", "Sync status", "同期状態"),
    ("title", "text", "Title", "タイトル"),
];
const NAVIGATION: &[Field] = &[
    ("last_edited_date", "datetime", "Last edited", "最終更新日"),
    ("title", "text", "Title", "タイトル"),
];

fn applies(name: &str, id: &str) -> bool {
    match id {
        "parent" => name == "page",
        "excerpt" => name != "page",
        "discussion" | "comment_status" => matches!(name, "post" | "page"),
        "format" | "sticky" => name == "post",
        _ => true,
    }
}
fn choices(lang: Lang, items: &[(&str, &'static str, &'static str)]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|(value, en, ja)| json!({"value":value,"label":lang.label(en,ja)}))
            .collect(),
    )
}
fn decorate(field: &mut Value, id: &str, name: &str, lang: Lang) {
    match id {
        "title" if name != "site" => {
            field["placeholder"] = json!(lang.label("No title", "タイトルなし"));
            field["enableHiding"] = json!(!matches!(name, "page" | "wp_block"));
            field["enableGlobalSearch"] = json!(true);
        }
        "author" => {
            field["filterBy"] = json!({"operators":["isAny","isNone"]});
            field["placeholder"] = json!(lang.label("(no author)", "（投稿者なし）"));
        }
        "date" | "modified" => field["filterBy"] = json!({"operators":["before","after"]}),
        "last_edited_date" | "publish_date" | "post-content-info" | "filename" | "filesize"
        | "media_dimensions" | "mime_type" => {
            field["readOnly"] = json!(true);
            field["enableSorting"] = json!(false);
        }
        "parent" => field["enableSorting"] = json!(true),
        "status" => {
            field["Edit"] = json!("radio");
            field["enableSorting"] = json!(false);
            field["filterBy"] = json!({"operators":["isAny"]});
            field["elements"] = choices(
                lang,
                &[
                    ("draft", "Draft", "下書き"),
                    ("future", "Scheduled", "予約済み"),
                    ("pending", "Pending Review", "レビュー待ち"),
                    ("private", "Private", "非公開"),
                    ("publish", "Published", "公開済み"),
                    ("trash", "Trash", "ゴミ箱"),
                ],
            );
        }
        "comment_status" => {
            field["Edit"] = json!("radio");
            field["enableSorting"] = json!(false);
            field["elements"] = choices(
                lang,
                &[("open", "Open", "許可"), ("closed", "Closed", "許可しない")],
            );
        }
        "format" => {
            field["Edit"] = json!("radio");
            field["elements"] = choices(
                lang,
                &[
                    ("standard", "Standard", "標準"),
                    ("aside", "Aside", "アサイド"),
                    ("gallery", "Gallery", "ギャラリー"),
                    ("link", "Link", "リンク"),
                    ("image", "Image", "画像"),
                    ("quote", "Quote", "引用"),
                    ("status", "Status", "ステータス"),
                    ("video", "Video", "動画"),
                    ("audio", "Audio", "音声"),
                    ("chat", "Chat", "チャット"),
                ],
            );
        }
        "sync-status" => {
            field["readOnly"] = json!(true);
            field["filterBy"] = json!({"operators":["is"],"isPrimary":true});
            field["elements"] = choices(
                lang,
                &[
                    ("fully", "Synced", "同期済み"),
                    ("unsynced", "Not synced", "未同期"),
                ],
            );
        }
        "caption" | "alt_text" | "description" if name == "attachment" => {
            field["Edit"] = json!({"control":"textarea","rows":if id=="description"{5}else{2}});
        }
        _ => {}
    }
}
pub(super) fn list(entity: &Entity<'_>, lang: Lang) -> Vec<Value> {
    let definitions = match (entity.kind, entity.name) {
        ("taxonomy", _) => return vec![],
        ("root", "site") => SITE,
        ("postType", "attachment") => MEDIA,
        ("postType", "wp_block") => PATTERN,
        ("postType", "wp_navigation") => NAVIGATION,
        _ => CONTENT,
    };
    definitions
        .iter()
        .filter(|(id, ..)| applies(entity.name, id))
        .map(|(id, typ, en, ja)| {
            let mut field = json!({"id":id,"type":typ,"label":lang.label(en,ja),"filterBy":false,
            "origin":{"registeredBy":"core","updatedBy":[]}});
            decorate(&mut field, id, entity.name, lang);
            field
        })
        .collect()
}
