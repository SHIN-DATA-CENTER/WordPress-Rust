use crate::{
    auth::Role,
    data::esc,
    error::{Fault, Result},
    web::{Ctx, Http, content, html, redirect},
};
use axum::response::Response;

mod locale;
mod tools;
use locale::Locale;

pub fn setup() -> Response {
    html(r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Set up your site</title><link rel="stylesheet" href="/assets/style.css"></head>
<body class="access"><main><span class="mark">W</span><h1>Set up your site</h1>
<form method="post" action="/wp-admin/install.php">
<label>Setup key<input type="password" name="setup_key" minlength="32" autocomplete="off" required></label>
<label>Site title<input name="title" maxlength="250" required></label><label>Administrator<input name="user" autocomplete="username" required></label>
<label>Email<input type="email" name="email" required></label><label>Password<input type="password" name="password" minlength="12" autocomplete="new-password" required></label>
<button>Create site</button></form></main></body></html>"##.to_owned())
}
pub fn login(c: &Ctx) -> Result<Response> {
    login_with_return(c, None)
}
pub(crate) fn login_with_return(c: &Ctx, id: Option<i64>) -> Result<Response> {
    if c.user.is_some() {
        return redirect(&crate::auth::account_destination(c, id, "/wp-admin/"));
    }
    let target = crate::auth::return_field(id);
    let root = &c.prefix;
    let title = esc(&c.opt("blogname", "")?);
    let signup = if c.opt("users_can_register", "0")? == "1" {
        format!("<a href=\"{root}/wp-login.php?action=register\">Create account</a> · ")
    } else {
        String::new()
    };
    Ok(html(format!(
        r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Log in · {title}</title><link rel="stylesheet" href="{root}/assets/style.css"></head>
<body class="access"><main><span class="mark">W</span><p class="eyebrow">{title}</p><h1>Welcome back</h1>
<form method="post" action="{root}/wp-login.php">{target}<label>Username or email<input name="log" autocomplete="username" required></label>
<label>Password<input name="pwd" type="password" autocomplete="current-password" required></label>
<label class="check"><input type="checkbox" name="rememberme" value="forever">Remember me</label><button>Log in</button></form>
<p>{signup}<a href="{root}/wp-login.php?action=lostpassword">Lost your password?</a></p><p><a href="{root}/">← Back to {title}</a></p></main></body></html>"##
    )))
}
const DESTINATIONS: &[(&str, &str, &str, Role)] = &[
    ("dashboard", "", "Overview", Role::Subscriber),
    ("posts", "edit.php", "Posts", Role::Contributor),
    ("pages", "edit.php?post_type=page", "Pages", Role::Editor),
    (
        "blocks",
        "edit.php?post_type=wp_block",
        "Patterns",
        Role::Editor,
    ),
    (
        "navigation",
        "edit.php?post_type=wp_navigation",
        "Navigation",
        Role::Editor,
    ),
    ("media", "upload.php", "Media", Role::Author),
    ("categories", "edit-tags.php", "Categories", Role::Editor),
    (
        "tags",
        "edit-tags.php?taxonomy=post_tag",
        "Tags",
        Role::Editor,
    ),
    ("comments", "edit-comments.php", "Comments", Role::Editor),
    ("themes", "themes.php", "Appearance", Role::Administrator),
    (
        "site_editor",
        "site-editor.php",
        "Site editor",
        Role::Administrator,
    ),
    ("plugins", "plugins.php", "Plugins", Role::Administrator),
    ("users", "users.php", "Users", Role::Administrator),
    ("tools", "tools.php", "Tools", Role::Administrator),
    (
        "settings",
        "options-general.php",
        "Settings",
        Role::Administrator,
    ),
    (
        "network",
        "network/sites.php",
        "Network sites",
        Role::Administrator,
    ),
    ("profile", "profile.php", "My profile", Role::Subscriber),
];

pub fn route(c: &Ctx, r: &Http) -> Result<Response> {
    if !r.read() {
        if matches!(
            r.path.as_str(),
            "/wp-admin/import.php" | "/wp-admin/export.php"
        ) {
            return tools::route(c, r);
        }
        return Err(Fault::not_found());
    }
    let Some(a) = c.user.as_ref() else {
        return redirect(&format!("{}/wp-login.php", c.prefix));
    };
    if r.path == "/wp-admin/admin-ajax.php" && r.q.text("action", "") == "rest-nonce" {
        return Ok(content("text/plain; charset=utf-8", a.nonce.clone()));
    }
    if r.path == "/wp-admin/editor-latex.js" {
        c.require(Role::Contributor)?;
        return Ok(content(
            "text/javascript; charset=utf-8",
            include_str!("../wp-includes/js/dist/script-modules/latex-to-mathml/index.min.js"),
        ));
    }
    if matches!(
        r.path.as_str(),
        "/wp-admin/editor.js" | "/wp-admin/editor.css"
    ) {
        c.require(Role::Contributor)?;
        return Ok(if r.path.ends_with(".js") {
            content(
                "text/javascript; charset=utf-8",
                include_str!(concat!(env!("OUT_DIR"), "/editor.js")),
            )
        } else {
            content(
                "text/css; charset=utf-8",
                include_str!(concat!(env!("OUT_DIR"), "/editor.css")),
            )
        });
    }
    let kind = r.q.text("post_type", "post");
    let tax = r.q.text("taxonomy", "category");
    let custom = c.registry.types.contains_key(kind);
    if matches!(
        r.path.as_str(),
        "/wp-admin/edit.php" | "/wp-admin/post.php" | "/wp-admin/post-new.php"
    ) && !custom
        && !matches!(kind, "post" | "page" | "wp_block" | "wp_navigation")
    {
        return Err(Fault::not_found());
    }
    if r.path == "/wp-admin/edit-tags.php"
        && !c.registry.taxonomies.contains_key(tax)
        && !matches!(tax, "category" | "post_tag")
    {
        return Err(Fault::not_found());
    }
    let section = match r.path.as_str() {
        "/wp-admin/" | "/wp-admin" | "/wp-admin/index.php" => "dashboard",
        "/wp-admin/edit.php" if r.q.text("post_type", "") == "page" => "pages",
        "/wp-admin/edit.php" if r.q.text("post_type", "") == "wp_block" => "blocks",
        "/wp-admin/edit.php" if r.q.text("post_type", "") == "wp_navigation" => "navigation",
        "/wp-admin/edit.php" if custom => "custom_posts",
        "/wp-admin/edit.php" => "posts",
        "/wp-admin/post.php" | "/wp-admin/post-new.php" => "editor",
        "/wp-admin/upload.php" => "media",
        "/wp-admin/edit-tags.php" if r.q.text("taxonomy", "") == "post_tag" => "tags",
        "/wp-admin/edit-tags.php" if c.registry.taxonomies.contains_key(tax) => "custom_terms",
        "/wp-admin/edit-tags.php" => "categories",
        "/wp-admin/network/" | "/wp-admin/network" | "/wp-admin/network/sites.php" => "network",
        "/wp-admin/plugins.php" => "plugins",
        "/wp-admin/site-editor.php" => "site_editor",
        "/wp-admin/edit-comments.php" => "comments",
        "/wp-admin/users.php" => "users",
        "/wp-admin/tools.php" | "/wp-admin/export.php" | "/wp-admin/import.php" => "tools",
        "/wp-admin/profile.php" => "profile",
        "/wp-admin/options-general.php" => "settings",
        "/wp-admin/themes.php" => "themes",
        _ => return Err(Fault::not_found()),
    };
    // Keep direct navigation and visible menu destinations on the same role policy.
    if let Some((_, _, _, min)) = DESTINATIONS.iter().find(|(id, _, _, _)| *id == section) {
        c.require(*min)?;
    }
    if section == "editor"
        && matches!(
            r.q.text("post_type", ""),
            "wp_navigation" | "wp_block" | "page"
        )
    {
        c.require(Role::Editor)?;
    } else if section == "editor" {
        c.require(Role::Contributor)?;
    }
    let operator = crate::network::allowed(c)?;
    if section == "network" && !operator {
        return Err(Fault::denied());
    }
    if matches!(section, "custom_posts" | "custom_terms") || section == "editor" && custom {
        c.require(Role::Editor)?;
    }
    let root = &c.prefix;
    let title = esc(&c.opt("blogname", "")?);
    let locale = Locale::from_site(&crate::users::locale(c.db, a.id)?);
    let lang = locale.html_lang();
    // English-only views identify their content language for assistive
    // technology even when the surrounding dashboard chrome is Japanese.
    let panel_lang = if matches!(
        section,
        "settings" | "profile" | "dashboard" | "users" | "tools"
    ) {
        lang
    } else {
        "en"
    };
    let section_catalog = if panel_lang == "ja" {
        let messages = locale
            .messages(section)
            .collect::<std::collections::BTreeMap<_, _>>();
        let json = serde_json::to_string(&messages).map_err(Fault::internal)?;
        format!(r#" data-{section}-catalog="{}""#, esc(&json))
    } else {
        String::new()
    };
    let admin_title = esc(locale.text("shell", "Administration"));
    let admin_menu = esc(locale.text("landmark", "Administration"));
    let skip = esc(locale.text("shell", "Skip to content"));
    let logout = esc(locale.text("shell", "Log out"));
    let view_site = esc(locale.text("shell", "View site"));
    let loading = esc(locale.text("shell", "Loading…"));
    let noscript = esc(locale.text(
        "shell",
        "JavaScript is required for the editor. The REST API is also available.",
    ));
    let mut nav = String::new();
    for &(id, href, label, min) in DESTINATIONS {
        if a.role < min || id == "network" && !operator {
            continue;
        }
        let current = if section == id {
            " aria-current=\"page\""
        } else {
            ""
        };
        nav.push_str(&format!(
            "<a href=\"{root}/wp-admin/{href}\"{current}>{}</a>",
            esc(locale.text("nav", label))
        ))
    }
    if a.role >= Role::Editor {
        for (key, label) in &c.registry.types {
            let current = if section == "custom_posts" && kind == key {
                " aria-current=\"page\""
            } else {
                ""
            };
            nav.push_str(&format!(
                r#"<a href="{root}/wp-admin/edit.php?post_type={key}"{current}>{}</a>"#,
                esc(label)
            ));
        }
        for (key, spec) in &c.registry.taxonomies {
            let current = if section == "custom_terms" && tax == key {
                " aria-current=\"page\""
            } else {
                ""
            };
            nav.push_str(&format!(
                r#"<a href="{root}/wp-admin/edit-tags.php?taxonomy={key}"{current}>{}</a>"#,
                esc(&spec.label)
            ));
        }
    }
    let name = esc(&a.name);
    let nonce = esc(&a.nonce);
    let role = a.role.as_str();
    let zone = esc(&c.clock.zone.name());
    let icons = crate::media::branding::head(c)?;
    let mut response = html(format!(
        r##"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title} · {admin_title}</title>{icons}
<link rel="stylesheet" href="{root}/assets/style.css"><script src="{root}/assets/admin.js" defer></script></head>
<body class="admin" data-page="{section}" data-root="{root}" data-role="{role}" data-timezone="{zone}" data-nonce="{nonce}"{section_catalog}>
<a class="skip" href="#workspace">{skip}</a><aside><a class="brand" href="{root}/wp-admin/"><span class="mark">W</span><strong>{title}</strong></a><nav aria-label="{admin_menu}">{nav}</nav>
<form method="post" action="{root}/wp-login.php?action=logout"><input type="hidden" name="_wpnonce" value="{nonce}"><button class="quiet">{logout}</button></form></aside>
<div class="workspace"><header><a href="{root}/">{view_site} ↗</a><span>{name}</span></header>
<main id="workspace"><div id="notice" role="status" aria-live="polite" lang="en"></div><section id="panel" lang="{panel_lang}" aria-busy="true"><p lang="{lang}">{loading}</p></section><noscript>{noscript}</noscript></main></div></body></html>"##
    ));
    if section == "editor" {
        // Gutenberg positions selection controls and applies React styles at runtime.
        // Scripts remain self-hosted without eval or inline handlers.
        response.headers_mut().insert("content-security-policy",axum::http::HeaderValue::from_static("default-src 'none'; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; img-src 'self' data: blob:; media-src 'self'; font-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"));
    }
    Ok(response)
}
