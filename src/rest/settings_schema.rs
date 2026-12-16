//! Shared listing/OPTIONS schema for the native wp/v2/settings endpoint.
//! Describe field contracts without reading or disclosing setting values.
use crate::{
    auth::Role,
    posts,
    web::{Ctx, ok},
};
use axum::{http::HeaderValue, response::Response};
use serde_json::{Value, json};

pub(super) fn fields() -> Value {
    let mut p = json!({});
    for name in [
        "description",
        "title",
        "timezone",
        "email",
        "language",
        "date_format",
        "time_format",
        "theme",
        "permalink_structure",
        "category_base",
        "tag_base",
    ] {
        p[name] = json!({"type":"string"});
    }
    p["url"] = json!({"type":"string","format":"uri","readonly":true});
    p["email"]["format"] = json!("email");
    p["title"]["maxLength"] = json!(250);
    p["description"]["maxLength"] = json!(512);
    p["language"]["enum"] = json!(["en_US", "ja"]);
    for name in ["date_format", "time_format"] {
        p[name]["maxLength"] = json!(80)
    }
    for (name, choices) in [
        ("default_comment_status", ["open", "closed"]),
        ("default_ping_status", ["open", "closed"]),
        ("show_on_front", ["posts", "page"]),
        ("comment_page_mode", ["rows", "threads"]),
        ("comment_order", ["asc", "desc"]),
        ("default_comments_page", ["oldest", "newest"]),
    ] {
        p[name] = json!({"type":"string","enum":choices});
    }
    let formats = std::iter::once("0")
        .chain(posts::FORMATS.iter().copied())
        .collect::<Vec<_>>();
    p["default_post_format"] = json!({"type":"string","enum":formats});
    for (key, default) in crate::media::policy::OPTIONS {
        p[key] = json!({"type":"integer","minimum":0,"maximum":crate::media::policy::MAX,"default":default});
    }
    p["thumbnail_crop"] = json!({"type":"boolean","default":true});
    for name in [
        "use_smilies",
        "blog_public",
        "rss_use_excerpt",
        "users_can_register",
        "comment_moderation",
        "comment_registration",
        "thread_comments",
        "close_comments_for_old_posts",
        "page_comments",
    ] {
        p[name] = json!({"type":"boolean"});
    }
    for name in [
        "page_on_front",
        "page_for_posts",
        "page_for_privacy_policy",
        "primary_navigation",
        "classic_primary",
        "sidebar_pattern",
        "site_logo",
        "site_icon",
    ] {
        p[name] = json!({"type":"integer","minimum":0});
    }
    p["default_category"] = json!({"type":"integer","minimum":1});
    for (name, min, max) in [
        ("posts_per_page", 1, 100),
        ("posts_per_rss", 1, 100),
        ("comments_per_page", 1, 100),
        ("start_of_week", 0, 6),
        ("thread_comments_depth", 2, 10),
        ("close_comments_days_old", 0, crate::comments::MAX_DAYS),
    ] {
        p[name] = json!({"type":"integer","minimum":min,"maximum":max})
    }
    p
}

pub(super) fn descriptor(c: &Ctx, help: bool) -> Value {
    let mut properties = fields();
    if !crate::classic::available(c) {
        properties
            .as_object_mut()
            .unwrap()
            .remove("classic_primary");
    }
    if crate::fonts::available(c) {
        for key in ["wpr_fonts_version", "wpr_body_font", "wpr_heading_font"] {
            properties[key] = json!({"type":"integer","minimum":0});
        }
    }
    let mut args = properties.clone();
    args.as_object_mut().unwrap().remove("url");
    args["theme_revision"] = json!({"type":"string","pattern":"^[a-f0-9]{64}$"});
    args["theme_expected_active"] = json!({"type":"string","maxLength":48});
    let mut result = json!({
        "namespace":"wp/v2", "methods":["GET","POST","PUT","PATCH"],
        "_links":{"self":[{"href":format!("{}/wp-json/wp/v2/settings",c.base)}]},
        "endpoints":[{"methods":["GET"],"args":{}},{"methods":["POST","PUT","PATCH"],"args":args}]
    });
    if help {
        result["schema"] = json!({"title":"settings","type":"object","properties":properties})
    }
    result
}

pub(super) fn options(c: &Ctx) -> Response {
    let mut response = ok(descriptor(c, true));
    if c.at_least(Role::Administrator) {
        response
            .headers_mut()
            .insert("allow", HeaderValue::from_static("GET, POST, PUT, PATCH"));
    }
    response
}
