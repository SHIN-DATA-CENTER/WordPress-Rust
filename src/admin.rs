use crate::{
    auth::Role,
    data::esc,
    error::{Fault, Result},
    web::{Ctx, Http, content, html, redirect},
};
use axum::response::Response;

pub(crate) mod access;
mod health;
mod locale;
mod tools;
use locale::Locale;

pub fn setup() -> Response {
    access::Screen::install("en_US").setup(false)
}
pub fn login(c: &Ctx) -> Result<Response> {
    access::Screen::site(c).login(c, None, None)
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
    ("widgets", "widgets.php", "Widgets", Role::Administrator),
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
        "health",
        "site-health.php",
        "Site Health",
        Role::Administrator,
    ),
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
    if r.path == "/wp-admin/privacy-requests.php" {
        return crate::users::privacy::requests::route(c, r);
    }
    if r.path == "/wp-admin/my-sites.php" {
        return crate::network::members::route(c, r);
    }
    if r.session_action() {
        return crate::auth::destroy_sessions(c, r);
    }
    if r.path == "/wp-admin/post-preview.php" {
        return crate::public::preview::route(c, r);
    }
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
    if r.path == "/wp-admin/private-drafts.js" {
        c.require(Role::Contributor)?;
        return Ok(content(
            "text/javascript; charset=utf-8",
            include_str!("../assets/private-drafts.js"),
        ));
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
        "/wp-admin/site-health.php" => "health",
        "/wp-admin/profile.php" => "profile",
        "/wp-admin/options-general.php" => "settings",
        "/wp-admin/themes.php" => "themes",
        "/wp-admin/widgets.php" if crate::rest::widgets::handles(c, "widgets") => "widgets",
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
        "settings"
            | "editor"
            | "profile"
            | "dashboard"
            | "users"
            | "tools"
            | "comments"
            | "themes"
            | "widgets"
            | "plugins"
    ) || section == "site_editor" && r.q.text("layout", "") == "transfer"
    {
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
    if (root.is_empty() && crate::network::members::in_network(c.db, a.id)?)
        || (!root.is_empty() && crate::network::members::managed(c.db, a.id)?)
    {
        let sites = if lang == "ja" {
            "参加サイト"
        } else {
            "My Sites"
        };
        nav.push_str(&format!(r#"<a href="/wp-admin/my-sites.php">{sites}</a>"#));
    }
    for &(id, href, label, min) in DESTINATIONS {
        if a.role < min
            || id == "network" && !operator
            || id == "widgets" && !crate::rest::widgets::handles(c, "widgets")
        {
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
    let current_user = a.id;
    let role = a.role.as_str();
    let zone = esc(&c.clock.zone.name());
    let icons = crate::media::branding::head(c)?;
    // Site Health is server-rendered: no script, upload or second request
    // is needed to inspect a restored site's status and aggregate information.
    let (script, panel) = if section == "health" {
        (String::new(), health::panel(c, r, locale)?)
    } else {
        (
            if section == "editor" {
                format!(
                    r#"<script src="{root}/wp-admin/private-drafts.js" defer></script><script src="{root}/assets/admin.js" defer></script>"#
                )
            } else {
                format!(r#"<script src="{root}/assets/admin.js" defer></script>"#)
            },
            format!(
                r#"<section id="panel" lang="{panel_lang}" aria-busy="true"><p lang="{lang}">{loading}</p></section><noscript>{noscript}</noscript>"#
            ),
        )
    };
    let mut response = html(format!(
        r##"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title} · {admin_title}</title>{icons}
<link rel="stylesheet" href="{root}/assets/style.css">{script}</head>
<body class="admin" data-page="{section}" data-root="{root}" data-role="{role}" data-timezone="{zone}" data-nonce="{nonce}" data-current-user="{current_user}"{section_catalog}>
<a class="skip" href="#workspace">{skip}</a><aside><a class="brand" href="{root}/wp-admin/"><span class="mark">W</span><strong>{title}</strong></a><nav aria-label="{admin_menu}">{nav}</nav>
<form method="post" action="{root}/wp-login.php?action=logout"><input type="hidden" name="_wpnonce" value="{nonce}"><button class="quiet">{logout}</button></form></aside>
<div class="workspace"><header><a href="{root}/">{view_site} ↗</a><span>{name}</span></header>
<main id="workspace"><div id="notice" role="status" aria-live="polite" lang="en"></div>{panel}</main></div></body></html>"##
    ));
    if section == "editor" {
        // Gutenberg positions selection controls and applies React styles at runtime.
        // Scripts remain self-hosted without eval or inline handlers.
        response.headers_mut().insert("content-security-policy",axum::http::HeaderValue::from_static("default-src 'none'; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; img-src 'self' data: blob:; media-src 'self'; font-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"));
    }
    Ok(response)
}
