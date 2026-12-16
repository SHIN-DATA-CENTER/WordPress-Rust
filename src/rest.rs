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

mod batch;
mod comment_routes;
mod post_routes;
mod post_schema;
mod search;
mod selection;
mod settings_schema;
mod theme_routes;
pub(crate) mod transport;
mod user_routes;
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
fn methods(route: &str) -> Vec<&'static str> {
    if matches!(route, "block-renderer" | "site-design-imports" | "network") {
        return vec!["GET", "POST"];
    }
    let mut result = vec!["GET"];
    if !matches!(
        route,
        "types" | "taxonomies" | "statuses" | "search" | "themes" | "block-types" | ""
    ) {
        result.extend(["POST", "PUT", "PATCH"])
    }
    if matches!(
        route,
        "posts"
            | "pages"
            | "media"
            | "blocks"
            | "navigation"
            | "users"
            | "comments"
            | "categories"
            | "tags"
            | "templates"
            | "template-parts"
    ) {
        result.push("DELETE")
    }
    result
}
fn index(c: &Ctx, namespace: bool, help: bool) -> Result<Value> {
    let mut routes = json!({});
    for ep in ENDPOINTS.iter().copied().chain(
        c.registry
            .types
            .keys()
            .chain(c.registry.taxonomies.keys())
            .map(String::as_str),
    ) {
        if ep == "settings" {
            routes["/wp/v2/settings"] = settings_schema::descriptor(c, help);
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
        if ep == "comments" {
            comment_routes::register(c, help, &mut routes);
            continue;
        }
        if matches!(ep, "posts" | "pages" | "media")
            && let Some(kind) = posts::type_name(ep)
        {
            post_routes::register(c, kind, help, &mut routes);
            continue;
        }
        let group = if c.registry.types.contains_key(ep) {
            "posts"
        } else if c.registry.taxonomies.contains_key(ep) {
            "categories"
        } else {
            ep
        };
        if ep == "site-design-imports" && !c.at_least(Role::Administrator) {
            continue;
        }
        if ep == "network" {
            if crate::network::allowed(c)? {
                for route in [
                    "/wp/v2/network/sites",
                    "/wp/v2/network/sites/(?P<slug>[a-z0-9-]+)",
                ] {
                    routes[route] = json!({"namespace":"wp/v2","methods":methods(ep)});
                }
            }
            continue;
        }
        if ep == "global-styles" {
            if c.at_least(Role::Administrator) {
                routes["/wp/v2/global-styles/themes/(?P<stylesheet>[a-z0-9-]+)"] =
                    json!({"namespace":"wp/v2","methods":["GET"]});
                routes["/wp/v2/global-styles/(?P<id>[0-9]+)"] =
                    json!({"namespace":"wp/v2","methods":methods(ep)});
            }
            continue;
        }
        if matches!(ep, "templates" | "template-parts") {
            if c.at_least(Role::Administrator) {
                routes[format!("/wp/v2/{ep}")] =
                    json!({"namespace":"wp/v2","methods":["GET","POST"]});
                routes[format!("/wp/v2/{ep}/(?P<id>[\\w/-]+)")] =
                    json!({"namespace":"wp/v2","methods":methods(ep)});
            }
            continue;
        }
        if ep == "plugins" {
            if c.at_least(Role::Administrator) {
                routes["/wp/v2/plugins"] = json!({"namespace":"wp/v2","methods":["GET"]});
                routes["/wp/v2/plugins/(?P<plugin>[a-z0-9_-]+)"] =
                    json!({"namespace":"wp/v2","methods":methods("plugins")});
            }
            continue;
        }
        let name = format!("/wp/v2/{ep}");
        routes[&name] = json!({"namespace":"wp/v2","methods":methods(group).into_iter().filter(|m|*m!="DELETE").collect::<Vec<_>>(),"_links":{"self":[{"href":format!("{}/wp-json{}",c.base,name)}]}});
        if methods(group).contains(&"DELETE") {
            routes[format!("{name}/(?P<id>[\\d]+)")] =
                json!({"namespace":"wp/v2","methods":methods(group)})
        }
    }
    for ep in ["categories", "tags"] {
        let base = format!("/wp/v2/{ep}");
        let key = format!(r"{base}/(?P<id>[\d]+)");
        routes[&base]["endpoints"] = batch::term_endpoints(false);
        routes[&key]["endpoints"] = batch::term_endpoints(true);
    }
    if namespace {
        return Ok(json!({"namespace":"wp/v2","routes":routes}));
    }
    routes["/batch/v1"] = batch::describe();
    routes[crate::oembed::PATH] = crate::oembed::describe();
    let mut info = json!({"name":c.opt("blogname","")?,"description":c.opt("blogdescription","")?,"url":c.base,"home":c.base,
        "gmt_offset":c.clock.zone.hours(),"timezone_string":c.clock.zone.name(),"namespaces":["wp/v2","oembed/1.0"],"authentication":{},"routes":routes,
        "_links":{"help":[{"href":"https://developer.wordpress.org/rest-api/"}]}});
    crate::media::branding::describe(c, &mut info, true)?;
    Ok(info)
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
    crate::media::branding::describe(c, &mut result, false)?;
    Ok(result)
}
fn change_settings(c: &Ctx, r: &Http) -> Result<Response> {
    c.require(Role::Administrator)?;
    db::atomic(c.db, || {
        let d = &r.body;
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
                "primary_navigation" => {
                    let id = d.number(key, 0)?;
                    if id != 0 && crate::blocks::navigation(c, id)?.is_none() {
                        return Err(Fault::bad(
                            "Choose a published navigation menu with supported links.",
                        ));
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
fn dictionary(c: &Ctx, ep: &str) -> Result<Value> {
    let mut dict = json!({});
    match ep {
        "statuses" => {
            for (id, label) in [
                ("publish", "Published"),
                ("draft", "Draft"),
                ("pending", "Pending Review"),
                ("private", "Private"),
                ("future", "Scheduled"),
                ("trash", "Trash"),
                ("inherit", "Inherited"),
            ] {
                if id != "publish" && !c.at_least(Role::Contributor) {
                    continue;
                }
                dict[id] = json!({"name":label,"slug":id,"public":id=="publish","private":id=="private","protected":matches!(id,"draft"|"pending"|"future"),"internal":matches!(id,"inherit"|"trash"),"queryable":id=="publish","show_in_list":id!="inherit"})
            }
        }
        "taxonomies" => {
            for (id, spec) in &c.registry.taxonomies {
                dict[id] = json!({"name":spec.label,"slug":id,"description":"","hierarchical":spec.hierarchical,"rest_base":id,"rest_namespace":"wp/v2","types":spec.types,"visibility":{"public":true,"show_ui":true}});
            }
            for (id, label) in [("category", "Categories"), ("post_tag", "Tags")] {
                dict[id] = json!({"name":label,"slug":id,"description":"","hierarchical":id=="category","rest_base":terms::route_name(id),"rest_namespace":"wp/v2","types":["post"],"visibility":{"public":true,"show_ui":true}})
            }
        }
        "types" => {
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
        _ => return Err(Fault::not_found()),
    }
    Ok(dict)
}
pub fn route(c: &Ctx, r: &Http) -> Result<Response> {
    let mut response = endpoint(c, r)?;
    transport::pagination(c, r, &mut response)?;
    Ok(response)
}
fn endpoint(c: &Ctx, r: &Http) -> Result<Response> {
    let path = r.path.trim_end_matches('/');
    if matches!(path, "/wp-json/oembed/1.0" | "/wp-json/oembed/1.0/embed") {
        return crate::oembed::route(c, r, path == "/wp-json/oembed/1.0");
    }
    if path == "/wp-json/batch/v1" {
        return batch::route(c, r);
    }
    if matches!(path, "/wp-json" | "/wp-json/wp/v2") && r.read() {
        return Ok(ok(r.q.project(index(
            c,
            path != "/wp-json",
            r.q.text("context", "view") == "help",
        )?)?));
    }
    let tail = path
        .strip_prefix("/wp-json/wp/v2/")
        .ok_or_else(Fault::not_found)?;
    let parts: Vec<_> = tail.split('/').collect();
    let ep = parts[0];
    let rest = &parts[1..];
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
    if ep == "block-patterns" {
        return crate::blocks::patterns::route(c, r, rest);
    }
    if ep == "themes" {
        return theme_routes::route(c, r, rest);
    }
    if ep == "users" {
        return user_routes::route(c, r, rest);
    }
    if ep == "comments" {
        return comment_routes::route(c, r, rest);
    }
    if matches!(ep, "posts" | "pages" | "media")
        && let Some(kind) = posts::type_name(ep)
    {
        return post_routes::route(c, r, kind, rest);
    }
    let group = if c.registry.types.contains_key(ep) {
        "posts"
    } else if c.registry.taxonomies.contains_key(ep) {
        "categories"
    } else if ENDPOINTS.contains(&ep) {
        ep
    } else {
        return Err(Fault::not_found());
    };
    if ep == "network" && r.method != axum::http::Method::OPTIONS {
        return crate::network::route(c, r, rest);
    }
    if ep == "network" && !crate::network::allowed(c)? {
        return Err(Fault::denied());
    }
    if r.method == axum::http::Method::OPTIONS {
        if matches!(ep, "categories" | "tags") {
            return batch::term_options(c, r, rest);
        }
        let m = if ep == "plugins" && rest.is_empty() {
            vec!["GET"]
        } else {
            methods(group)
        };
        let mut response = ok(json!({"namespace":"wp/v2","methods":m,"endpoints":[{"methods":m}]}));
        response.headers_mut().insert(
            "allow",
            HeaderValue::from_str(&m.join(", ")).map_err(Fault::internal)?,
        );
        return Ok(response);
    }
    if !r.read() && !methods(group).contains(&r.method.as_str()) {
        return Err(Fault::denied());
    }
    if ep == "site-design-imports" {
        return crate::design_import::route(c, r, rest);
    }
    if ep == "global-styles" {
        return crate::styles::route(c, r, rest);
    }
    if matches!(ep, "templates" | "template-parts") {
        return crate::layouts::route(c, r, ep == "template-parts", rest);
    }
    if ep == "plugins" {
        return crate::extensions::route(c, r, rest);
    }
    if c.registry.types.contains_key(ep) {
        return posts::route(c, r, ep, rest);
    }
    if c.registry.taxonomies.contains_key(ep) {
        return terms::route(c, r, ep, rest);
    }
    if let Some(kind) = posts::type_name(ep) {
        return posts::route(c, r, kind, rest);
    }
    match ep {
        "block-types" | "block-renderer" => crate::blocks::route(c, r, ep, rest),
        "categories" | "tags" => terms::route(
            c,
            r,
            if ep == "tags" { "post_tag" } else { "category" },
            rest,
        ),
        "settings" if rest.is_empty() => {
            if r.read() {
                Ok(ok(r.q.project(settings(c)?)?))
            } else {
                change_settings(c, r)
            }
        }
        "search" if rest.is_empty() => search::route(c, r),
        "types" | "statuses" | "taxonomies" if rest.len() <= 1 => {
            let dict = dictionary(c, ep)?;
            let value = if let Some(name) = rest.first() {
                dict.get(*name).cloned().ok_or_else(Fault::not_found)?
            } else {
                dict
            };
            Ok(ok(r.q.project(value)?))
        }
        _ => Err(Fault::not_found()),
    }
}
