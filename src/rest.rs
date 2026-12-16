use crate::{
    auth::Role,
    data::email,
    db,
    error::{Fault, Result},
    posts, terms,
    web::{Ctx, Http, ok},
};
use axum::{http::HeaderValue, response::Response};
use serde_json::{Value, json};

mod abilities;
mod batch;
mod block_routes;
mod catalog;
mod comment_routes;
mod control_routes;
mod design_routes;
mod diagnostics;
mod discovery;
mod icon_routes;
mod navigation_fallback;
mod post_routes;
mod post_schema;
mod search;
mod selection;
mod settings_schema;
mod term_routes;
mod theme_export;
mod theme_routes;
pub(crate) mod transport;
mod url_details;
mod user_routes;
pub(crate) mod views;
pub(crate) mod widgets;
pub(crate) use selection::{Selection, contextual, embedded};
pub(crate) const ENDPOINTS: &[&str] = &[
    "plugins",
    "templates",
    "template-parts",
    "global-styles",
    "site-design-imports",
    "network",
    "posts",
    "pages",
    "media",
    "blocks",
    "block-types",
    "icons",
    "icon-collections",
    "block-patterns",
    "block-renderer",
    "navigation",
    "users",
    "comments",
    "categories",
    "tags",
    "settings",
    "themes",
    "types",
    "taxonomies",
    "statuses",
    "search",
];
fn wp_routes(c: &Ctx, help: bool) -> Result<Value> {
    let mut routes = json!({});
    crate::fonts::register(c, help, &mut routes);
    views::register(c, help, &mut routes);
    widgets::register(c, help, &mut routes);
    if crate::classic::available(c) {
        for ep in crate::classic::ROUTES {
            crate::classic::register(c, ep, help, &mut routes);
        }
    }
    control_routes::register(c, help, &mut routes)?;
    for ep in ENDPOINTS.iter().copied().chain(
        c.registry
            .types
            .keys()
            .chain(c.registry.taxonomies.keys())
            .map(String::as_str),
    ) {
        if let Some(resource) = catalog::identify(ep) {
            resource.register(c, help, &mut routes);
            continue;
        }
        if ep == "settings" {
            routes["/wp/v2/settings"] = settings_schema::descriptor(c, help);
            continue;
        }
        if ep == "icons" {
            icon_routes::register(help, &mut routes);
            continue;
        }
        if ep == "icon-collections" {
            continue;
        }
        if ep == "block-types" {
            block_routes::register(help, &mut routes);
            continue;
        }
        if ep == "block-renderer" {
            continue;
        }
        if ep == "block-patterns" {
            crate::blocks::patterns::register(help, &mut routes);
            crate::pattern_files::register(c, &mut routes);
            continue;
        }
        if ep == "themes" {
            theme_routes::register(c, help, &mut routes);
            continue;
        }
        if ep == "users" {
            user_routes::register(c, help, &mut routes);
            continue;
        }
        if let Some(tax) = term_routes::taxonomy(c, ep) {
            term_routes::register(c, tax, help, &mut routes);
            continue;
        }
        if ep == "comments" {
            comment_routes::register(c, help, &mut routes);
            continue;
        }
        if let Some(kind) = post_routes::kind(c, ep) {
            post_routes::register(c, kind, help, &mut routes);
            continue;
        }
        if design_routes::handles(ep) {
            design_routes::register(c, ep, help, &mut routes);
            continue;
        }
    }
    Ok(routes)
}
pub fn settings(c: &Ctx) -> Result<Value> {
    c.require(Role::Administrator)?;
    let mut result = json!({"url":c.base,"timezone":c.opt("timezone_string","UTC")?,"language":c.opt("WPLANG","en_US")?,"theme":crate::themes::active(c.db)?.slug});
    for (name, option) in [
        ("title", "blogname"),
        ("permalink_structure", "permalink_structure"),
        ("category_base", "category_base"),
        ("tag_base", "tag_base"),
        ("description", "blogdescription"),
        ("email", "admin_email"),
        ("date_format", "date_format"),
        ("time_format", "time_format"),
        ("default_comment_status", "default_comment_status"),
        ("default_ping_status", "default_ping_status"),
        ("show_on_front", "show_on_front"),
    ] {
        result[name] = json!(c.opt(option, "")?)
    }
    if crate::classic::available(c) {
        result["classic_primary"] = json!(crate::classic::assigned(c)?);
    }
    crate::media::policy::Policy::load(c.db)?.settings(&mut result);
    result["use_smilies"] = json!(c.opt("use_smilies", "1")? == "1");
    let format = posts::formats::default(c)?;
    result["default_post_format"] = json!(if format == "standard" {
        "0"
    } else {
        format.as_str()
    });
    result["page_for_privacy_policy"] = json!(
        c.opt("wp_page_for_privacy_policy", "0")?
            .parse::<i64>()
            .unwrap_or(0)
            .max(0)
    );
    for name in [
        "posts_per_page",
        "posts_per_rss",
        "start_of_week",
        "default_category",
        "page_on_front",
        "page_for_posts",
        "primary_navigation",
        "sidebar_pattern",
    ] {
        result[name] = json!(c.opt(name, "0")?.parse::<i64>().map_err(Fault::internal)?)
    }
    for name in [
        "comment_moderation",
        "comment_registration",
        "close_comments_for_old_posts",
        "blog_public",
        "users_can_register",
        "rss_use_excerpt",
    ] {
        result[name] = json!(c.opt(name, "0")? == "1")
    }
    // Preserve existing Rust sites’ chronological row anchors. New installs
    // initialize these to root paging, newest page and ascending root order.
    for (key, default) in [
        ("comment_page_mode", "rows"),
        ("comment_order", "asc"),
        ("default_comments_page", "oldest"),
    ] {
        result[key] = json!(c.opt(key, default)?);
    }
    // WordPress 7.2 defaults, including older Rust sites with no stored selection.
    result["thread_comments"] = json!(c.opt("thread_comments", "1")? == "1");
    result["page_comments"] = json!(c.opt("page_comments", "0")? == "1");
    for (name, default) in [
        ("thread_comments_depth", "5"),
        ("comments_per_page", "50"),
        ("close_comments_days_old", "14"),
    ] {
        result[name] = json!(
            c.opt(name, default)?
                .parse::<i64>()
                .map_err(Fault::internal)?
        );
    }
    crate::fonts::settings(c, &mut result)?;
    crate::media::branding::describe(c, &mut result, false)?;
    Ok(result)
}
fn change_settings(c: &Ctx, r: &Http) -> Result<Response> {
    c.require(Role::Administrator)?;
    db::atomic(c.db, || {
        let d = &r.body;
        if d.number("classic_primary", 0)? != 0 && d.number("primary_navigation", 0)? != 0 {
            return Err(Fault::bad(
                "Select either a classic menu or a block navigation menu.",
            ));
        }
        if d.has("wpr_body_font") || d.has("wpr_heading_font") {
            crate::fonts::configure(c, d)?;
        } else if d.has("wpr_fonts_version") {
            return Err(Fault::bad("Select a font with the library version."));
        }
        if d.has("theme_expected_active") {
            let expected = d.required("theme_expected_active", 48)?;
            if !d.has("theme") || !crate::themes::valid_slug(expected) {
                return Err(Fault::bad("Provide a theme and the current stylesheet."));
            }
            if expected != crate::themes::active(c.db)?.slug {
                return Err(Fault::conflict(
                    "The active theme changed. Review it again.",
                ));
            }
        }
        let revision = if d.has("theme_revision") {
            if !d.has("theme") {
                return Err(Fault::bad("Expected a theme with this revision."));
            }
            Some(d.required("theme_revision", 64)?)
        } else {
            None
        };
        for (key, raw) in &d.0 {
            let text = raw.as_str().unwrap_or("");
            match key.as_str() {
                "title" => db::set(c.db, "blogname", d.required(key, 250)?)?,
                "description" if text.len() <= 512 => db::set(c.db, "blogdescription", text)?,
                "email" if email(text) => db::set(c.db, "admin_email", text)?,
                "default_comment_status" | "default_ping_status"
                    if matches!(text, "open" | "closed") =>
                {
                    db::set(c.db, key, text)?
                }
                "close_comments_days_old"
                    if (0..=crate::comments::MAX_DAYS).contains(&d.number(key, -1)?) =>
                {
                    db::set(c.db, key, &d.number(key, -1)?.to_string())?
                }
                "comment_page_mode" if matches!(text, "rows" | "threads") => {
                    db::set(c.db, key, text)?
                }
                "default_comments_page" if matches!(text, "oldest" | "newest") => {
                    db::set(c.db, key, text)?
                }
                "comment_order" if matches!(text, "asc" | "desc") => db::set(c.db, key, text)?,
                "thread_comments_depth" if (2..=10).contains(&d.number(key, 0)?) => {
                    db::set(c.db, key, &d.number(key, 0)?.to_string())?
                }
                "posts_per_page" | "posts_per_rss" | "comments_per_page"
                    if (1..=100).contains(&d.number(key, 0)?) =>
                {
                    db::set(c.db, key, &d.number(key, 0)?.to_string())?
                }
                "start_of_week" if (0..=6).contains(&d.number(key, -1)?) => {
                    db::set(c.db, key, &d.number(key, -1)?.to_string())?
                }
                "default_category" => {
                    let term = terms::get(c.db, "category", d.number(key, 0)?)?;
                    db::set(c.db, key, &term.id.to_string())?;
                }
                "site_logo" | "site_icon" => {
                    crate::media::branding::set(c.db, key, d.number(key, -1)?)?
                }
                "sidebar_pattern" => {
                    let id = d.number(key, -1)?;
                    if id != 0 && crate::blocks::published_reference(c, "wp_block", id)?.is_none() {
                        return Err(Fault::bad(
                            "Choose a published synced pattern, or 0 to disable the sidebar.",
                        ));
                    }
                    db::set(c.db, key, &id.to_string())?;
                }
                "classic_primary" if crate::classic::available(c) => {
                    crate::classic::select(c, d.number(key, 0)?)?
                }
                "primary_navigation" => {
                    let id = d.number(key, 0)?;
                    if id != 0 && crate::blocks::navigation(c, id)?.is_none() {
                        return Err(Fault::bad(
                            "Choose a published navigation menu with supported links.",
                        ));
                    }
                    if id > 0 {
                        crate::classic::select_blocks(c)?;
                    }
                    db::set(c.db, key, &id.to_string())?;
                }
                "show_on_front" if matches!(text, "posts" | "page") => db::set(c.db, key, text)?,
                "page_for_privacy_policy" => {
                    let id = d.number(key, -1)?;
                    if id<0||id>0&&!c.db.query_row("SELECT EXISTS(SELECT 1 FROM wp_posts WHERE ID=? AND post_type='page' AND post_status<>'trash')",[id],|r|r.get::<_,bool>(0))?{
                        return Err(Fault::bad("Choose an existing privacy policy page, or 0 to clear."));
                    }
                    db::set(c.db, "wp_page_for_privacy_policy", &id.to_string())?;
                }
                "page_on_front" | "page_for_posts" => {
                    let id = d.number(key, 0)?;
                    if id != 0 && posts::get(c.db, "page", id)?.status != "publish" {
                        return Err(Fault::bad("Choose a published page."));
                    }
                    db::set(c.db, key, &id.to_string())?
                }
                "default_post_format"
                    if raw.is_string() && (text == "0" || posts::FORMATS.contains(&text)) =>
                {
                    db::set(c.db, key, if text == "standard" { "0" } else { text })?;
                }
                key if crate::media::policy::dimension(key)
                    && (0..=i64::from(crate::media::policy::MAX)).contains(&d.number(key, -1)?) =>
                {
                    db::set(c.db, key, &d.number(key, -1)?.to_string())?;
                }
                "use_smilies"
                | "thumbnail_crop"
                | "thread_comments"
                | "page_comments"
                | "comment_moderation"
                | "blog_public"
                | "comment_registration"
                | "close_comments_for_old_posts"
                | "users_can_register"
                | "rss_use_excerpt" => {
                    db::set(c.db, key, if d.flag(key, false)? { "1" } else { "0" })?
                }
                "language" if matches!(text, "en_US" | "ja") => db::set(c.db, "WPLANG", text)?,
                "date_format" | "time_format"
                    if !text.trim().is_empty()
                        && text.len() <= 80
                        && !text.chars().any(char::is_control) =>
                {
                    db::set(c.db, key, text)?
                }
                "theme" => crate::themes::activate_checked(c.db, text, revision)?,
                "wpr_fonts_version" | "wpr_body_font" | "wpr_heading_font" => {}
                "theme_revision" | "theme_expected_active" => {}
                "category_base" | "tag_base" if raw.is_string() => {
                    db::set(c.db, key, &crate::terms::bases::normalize(key, text)?)?;
                }
                "permalink_structure" if raw.is_string() => {
                    crate::permalink::validate(text)?;
                    if c.registry
                        .reserved(text.trim_matches('/').split('/').next().unwrap_or(""))
                    {
                        return Err(Fault::conflict(
                            "Permalink prefix belongs to an installed extension.",
                        ));
                    }
                    db::set(c.db, key, text)?;
                }
                "timezone" => db::set(
                    c.db,
                    "timezone_string",
                    &crate::clock::Zone::parse(text)?.name(),
                )?,
                "_wpnonce" => {}
                _ => {
                    return Err(Fault::bad(format!(
                        "Unsupported or invalid setting: {key}."
                    )));
                }
            }
        }
        if d.has("permalink_structure") || d.has("category_base") || d.has("tag_base") {
            crate::terms::bases::validate(c.db, &c.registry, None, None, None)?;
        }
        let front = c.opt("page_on_front", "0")?;
        let blog = c.opt("page_for_posts", "0")?;
        if c.opt("show_on_front", "posts")? == "page" && (front == "0" || front == blog) {
            return Err(Fault::bad("Select a distinct published front page."));
        }
        Ok(ok(r.q.project(settings(c)?)?))
    })
}
pub fn route(c: &Ctx, r: &Http) -> Result<Response> {
    let mut response = endpoint(c, r)?;
    transport::pagination(c, r, &mut response)?;
    Ok(response)
}
fn endpoint(c: &Ctx, r: &Http) -> Result<Response> {
    let path = r.path.trim_end_matches('/');
    match path {
        "/wp-json" => return discovery::route(c, r, ""),
        "/wp-json/wp/v2" => return discovery::route(c, r, "wp/v2"),
        "/wp-json/oembed/1.0" => return discovery::route(c, r, "oembed/1.0"),
        "/wp-json/oembed/1.0/embed" => return crate::oembed::route(c, r),
        "/wp-json/wp-block-editor/v1" => return discovery::route(c, r, "wp-block-editor/v1"),
        "/wp-json/wp-block-editor/v1/export" => return theme_export::route(c, r),
        "/wp-json/wp-block-editor/v1/url-details" => return url_details::route(c, r),
        "/wp-json/wp-block-editor/v1/navigation-fallback" => {
            return navigation_fallback::route(c, r);
        }
        "/wp-json/wp-abilities/v1" => return discovery::route(c, r, abilities::NS),
        "/wp-json/wp-site-health/v1" => return discovery::route(c, r, diagnostics::NS),
        "/wp-json/batch/v1" => return batch::route(c, r),
        _ => {}
    }
    if let Some(test) = path.strip_prefix("/wp-json/wp-site-health/v1/tests/") {
        return diagnostics::route(c, r, test);
    }
    if let Some(tail) = path.strip_prefix("/wp-json/wp-abilities/v1/") {
        return abilities::route(c, r, tail);
    }
    let tail = path
        .strip_prefix("/wp-json/wp/v2/")
        .ok_or_else(Fault::not_found)?;
    let parts: Vec<_> = tail.split('/').collect();
    let ep = parts[0];
    let rest = &parts[1..];
    if crate::fonts::ROOTS.contains(&ep) && crate::fonts::available(c) {
        return crate::fonts::route(c, r, ep, rest);
    }
    if views::handles(c, ep) {
        return views::route(c, r, ep, rest);
    }
    if crate::classic::ROUTES.contains(&ep) && crate::classic::available(c) {
        return crate::classic::route(c, r, ep, rest);
    }
    if let Some(resource) = catalog::identify(ep) {
        return catalog::route(c, r, resource, rest);
    }
    if ep == "blocks" && crate::pattern_files::handles(rest) {
        return crate::pattern_files::route(c, r, rest);
    }
    if ep == "settings" {
        if !rest.is_empty() {
            return Err(Fault::not_found());
        }
        if r.method == axum::http::Method::OPTIONS {
            return Ok(settings_schema::options(c));
        }
    }
    if matches!(ep, "icons" | "icon-collections") {
        return icon_routes::route(c, r, ep, rest);
    }
    if matches!(ep, "block-types" | "block-renderer") {
        return block_routes::route(c, r, ep, rest);
    }
    if ep == "block-patterns" {
        return crate::blocks::patterns::route(c, r, rest);
    }
    if ep == "themes" {
        return theme_routes::route(c, r, rest);
    }
    if ep == "users" {
        return user_routes::route(c, r, rest);
    }
    if let Some(tax) = term_routes::taxonomy(c, ep) {
        return term_routes::route(c, r, tax, rest);
    }
    if ep == "comments" {
        return comment_routes::route(c, r, rest);
    }
    if let Some(kind) = post_routes::kind(c, ep) {
        return post_routes::route(c, r, kind, rest);
    }
    if widgets::handles(c, ep) {
        return widgets::route(c, r, ep, rest);
    }
    if design_routes::handles(ep) {
        return design_routes::route(c, r, ep, rest);
    }
    if ep != "settings" {
        return control_routes::route(c, r, ep, rest);
    }
    if !r.read() && !matches!(r.method.as_str(), "POST" | "PUT" | "PATCH") {
        return Err(Fault::denied());
    }
    if r.read() {
        Ok(ok(r.q.project(settings(c)?)?))
    } else {
        change_settings(c, r)
    }
}
