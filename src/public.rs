mod dates;
mod feeds;
pub(crate) mod preview;
mod sitemap;
mod xml;
use crate::{
    comments,
    data::{Data, Page, esc, iso, positive},
    error::{Fault, Result},
    media,
    posts::{self, Post},
    terms, users,
    web::{Ctx, Http, content, html},
};
use axum::{http::HeaderValue, response::Response};
use rusqlite::OptionalExtension;
use std::fmt::Write as _;

/// Resolve the assigned page for an anonymous visitor, not the signed-in editor.
/// Assignments survive a draft interval, but never advertise unpublished,
/// password-protected or replaced-by-an-archive content.
pub(crate) fn privacy_link(c: &Ctx) -> Result<String> {
    let assignment = c.opt("wp_page_for_privacy_policy", "0")?;
    let Ok(id) = positive(&assignment) else {
        return Ok(String::new());
    };
    if c.opt("show_on_front", "posts")? == "page" && c.opt("page_for_posts", "0")? == assignment {
        return Ok(String::new());
    }
    let page = match posts::link_preview(c.db, id) {
        Ok(p) => p,
        Err(e) if e.0 == axum::http::StatusCode::NOT_FOUND => return Ok(String::new()),
        Err(e) => return Err(e),
    };
    if page.kind != "page"
        || page.status != "publish"
        || page.protected
        || page.title.trim().is_empty()
    {
        return Ok(String::new());
    }
    Ok(format!(
        r#"<a class="privacy-policy-link" href="{}" rel="privacy-policy">{}</a>"#,
        esc(&page.link(c)?),
        esc(&page.title)
    ))
}

fn public_page(c: &Ctx, view: &str, title: &str, main: &str) -> Result<Response> {
    resource_page(c, view, title, main, None, false, None)
}
fn resource_page(
    c: &Ctx,
    view: &str,
    title: &str,
    main: &str,
    article: Option<&Post>,
    preview: bool,
    heading: Option<&crate::themes::archive::Heading>,
) -> Result<Response> {
    let resource = article.filter(|p| p.status == "publish");
    let embed_head = crate::oembed::discovery(c, resource.filter(|_| !preview))?;
    let alternate = resource.map(|p| {
        format!(
            "{}/wp-json/wp/v2/{}/{}",
            c.base,
            posts::endpoint(&p.kind),
            p.id
        )
    });
    let alternate_head = alternate
        .as_ref()
        .map(|url| {
            format!(
                r#"<link rel="alternate" type="application/json" href="{}">"#,
                esc(url)
            )
        })
        .unwrap_or_default();
    let comments_feed = if let Some(post) = resource.filter(|p| !p.protected)
        && comments::is_open(c, post)?
    {
        format!(
            r#"<link rel="alternate" type="application/rss+xml" title="Comments" href="{}">"#,
            esc(&feeds::replies_link(&post.link(c)?))
        )
    } else {
        String::new()
    };
    let site = esc(&c.opt("blogname", "WordPress")?);
    let desc = esc(&c.opt("blogdescription", "")?);
    let theme = crate::themes::active(c.db)?;
    let lang = if c.opt("WPLANG", "en_US")? == "ja" {
        "ja"
    } else {
        "en"
    };
    let root = &c.prefix;
    let menu = c.opt("primary_navigation", "0")?.parse().unwrap_or(0);
    let mut nav = crate::blocks::navigation(c, menu)?.unwrap_or_default();
    if nav.is_empty() {
        let mut q = Data::default();
        q.set("orderby", "menu_order");
        q.set("order", "asc");
        q.set("per_page", 8);
        q.set("parent", 0);
        for p in posts::listing_preview(c, "page", &q)?.1 {
            write!(
                nav,
                "<a href=\"{}\">{}</a>",
                esc(&p.link(c)?),
                esc(&p.title)
            )
            .unwrap();
        }
    }
    let title = if title.is_empty() {
        site.clone()
    } else {
        format!("{} · {site}", esc(title))
    };
    let robots = if preview || c.opt("blog_public", "1")? == "0" {
        "<meta name=robots content=\"noindex,nofollow\">"
    } else {
        ""
    };
    let site_link = format!(r#"<a class="wordmark" href="{root}/">{site}</a>"#);
    let logo_image = crate::media::branding::logo(c, None, false)?;
    let site_logo = crate::media::branding::link(c, &logo_image);
    let icons = crate::media::branding::head(c)?;
    let identity = if site_logo.is_empty() {
        site_link.clone()
    } else {
        format!(r#"<div class="site-identity">{site_logo}{site_link}</div>"#)
    };
    let header = format!(
        r#"<header class="mast">{identity}<nav aria-label="Pages">{nav}<a href="{root}/feed/">RSS ↗</a></nav></header>"#
    );
    let search_form = crate::blocks::controls::search(c, lang, &serde_json::Value::Null);
    let account_link = crate::blocks::controls::account(c, lang, None);
    let policy = privacy_link(c)?;
    let footer = format!(
        r#"<footer class="foot"><div><strong>{site}</strong><p>{desc}</p><a href="{root}/wp-admin/">Site admin</a> {policy}</div>
{search_form}</footer>"#
    );
    let page_layout = theme.render_query(
        c,
        view,
        crate::themes::Fragments {
            article,
            preview,
            header: &header,
            content: main,
            footer: &footer,
            navigation: &nav,
            search_form: &search_form,
            account_link: &account_link,
            policy_link: &policy,
            site_link: &site_link,
            site_logo: &site_logo,
            site_logo_image: &logo_image,
            site_title: &site,
            description: &desc,
            title: &title,
        },
        heading,
    )?;
    let style_link = crate::styles::link(c, &theme.slug)?;
    let playlist = if page_layout
        .layout
        .contains("wp-block-playlist wpr-playlist")
    {
        format!(r#"<script type="module" src="{root}/assets/public-playlist.js"></script>"#)
    } else {
        String::new()
    };
    let tabs = if page_layout.layout.contains("wp-block-tabs wpr-tabs") {
        format!(r#"<script type="module" src="{root}/assets/public-tabs.js"></script>"#)
    } else {
        String::new()
    };
    let page = format!(
        r##"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title><meta name="description" content="{desc}">{robots}{icons}
<link href="{root}/assets/style.css" rel="stylesheet"><link rel="alternate" type="application/rss+xml" href="{root}/feed/"><link rel="alternate" type="application/atom+xml" href="{root}/feed/atom/">{comments_feed}<link rel="https://api.w.org/" href="{root}/wp-json/">{alternate_head}{embed_head}{}{style_link}{tabs}{playlist}
</head><body class="site {}"{}><a class="skip" href="#content">Skip to content</a>
{}
</body></html>"##,
        page_layout.head, theme.slug, page_layout.body_attributes, page_layout.layout
    );
    let mut resp = html(page);
    if let Ok(value) = HeaderValue::from_str(&format!(
        "<{}/wp-json/>; rel=\"https://api.w.org/\"",
        c.base
    )) {
        resp.headers_mut().insert("link", value);
    }
    if let Some(url) = alternate {
        let header = format!(r#"<{url}>; rel="alternate"; type="application/json""#);
        resp.headers_mut().append(
            "link",
            HeaderValue::from_str(&header).map_err(Fault::internal)?,
        );
    }
    Ok(resp)
}
fn tags(c: &Ctx, p: &Post) -> Result<String> {
    let mut out = String::new();
    for tax in ["category", "post_tag"]
        .into_iter()
        .chain(c.registry.taxes(&p.kind))
    {
        for id in terms::relationships(c.db, p.id, tax)? {
            let term = terms::get(c.db, tax, id)?;
            write!(
                out,
                "<a class=\"term\" href=\"{}{}\">{}{}</a>",
                c.prefix,
                esc(&term.archive_path(c)),
                if tax == "post_tag" { "#" } else { "" },
                esc(&term.name)
            )
            .unwrap();
        }
    }
    Ok(out)
}
fn byline(c: &Ctx, p: &Post) -> Result<String> {
    let author = users::get(c.db, p.author)?;
    Ok(format!(
        "<p class=\"byline\"><time datetime=\"{}Z\">{}</time><span>•</span><a href=\"{}/author/{}/\">{}</a></p>",
        iso(&p.date),
        esc(&c.clock.date(&p.date)?),
        c.prefix,
        esc(&author.slug),
        esc(&author.name)
    ))
}
fn single(c: &Ctx, p: Post, r: &Http) -> Result<Response> {
    singular_page(c, p, r, None)
}
fn singular_page(c: &Ctx, p: Post, r: &Http, number: Option<usize>) -> Result<Response> {
    if !p.visible(c) || !c.registry.public(&p.kind) || p.status == "trash" {
        return Err(Fault::not_found());
    }
    let static_reading =
        p.kind == "page" && p.status == "publish" && c.opt("show_on_front", "posts")? == "page";
    let view = if static_reading && c.opt("page_on_front", "0")? == p.id.to_string() {
        "front-static"
    } else if p.kind == "page" {
        "page"
    } else {
        "single"
    };
    if !p.unlocked(c) {
        return public_page(c, view, &p.title, &crate::post_access::form(c, &p, false));
    }
    // A designated posts page is an index, not the body of a page. Use the
    // same visibility gate for pretty, pagename and page_id requests.
    if static_reading && view != "front-static" && c.opt("page_for_posts", "0")? == p.id.to_string()
    {
        let mut q = Data::default();
        q.set("per_page", c.opt("posts_per_page", "10")?);
        let n = if let Some(n) = number {
            n as i64
        } else {
            r.q.number("paged", 1)?
        };
        q.set("page", n);
        let path = if number.is_some() { "/" } else { &r.path };
        return archive(c, &q, &p.title, "post", path, "home", None);
    }
    render_singular(c, &p, view, &r.q, number, false)
}
fn render_singular(
    c: &Ctx,
    p: &Post,
    view: &str,
    query: &Data,
    number: Option<usize>,
    preview: bool,
) -> Result<Response> {
    let title = esc(&p.title);
    let banner = if preview {
        if c.clock.japanese {
            r#"<p class="badge">未保存のプレビュー</p>"#
        } else {
            r#"<p class="badge">Unsaved preview</p>"#
        }
    } else if p.status != "publish" {
        "<p class=\"badge\">Private preview</p>"
    } else {
        ""
    };
    let byline = if p.kind != "page" {
        byline(c, p)?
    } else {
        String::new()
    };
    let discussion = if p.status == "publish" && !preview {
        comments::discussion(c, p, query)?
    } else {
        comments::Discussion::default()
    };
    let mut slots = crate::blocks::conversation::Slots::default();
    let article = posts::sections::public_body(c, p, query, number, &mut slots)?;
    let (article, replies) = slots.place(c, p, article, discussion)?;
    let extra = c.registry.display(c.db, p)?;
    let markup = format!(
        r#"<article class="single">{banner}<div class="tags">{}</div><h1>{title}</h1>{byline}{}<div class="prose">{}</div>{extra}{replies}</article>"#,
        tags(c, p)?,
        media::featured(c, p.featured)?,
        article
    );
    resource_page(c, view, &p.title, &markup, Some(p), preview, None)
}
fn taxonomy_view(tax: &str) -> &'static str {
    match tax {
        "category" => "category",
        "post_tag" => "tag",
        _ => "taxonomy",
    }
}
fn archive(
    c: &Ctx,
    q: &Data,
    label: &str,
    kind: &str,
    path: &str,
    view: &str,
    term: Option<&terms::Term>,
) -> Result<Response> {
    let page = Page::new(q)?;
    let (total, mut list) = posts::listing(c, kind, q)?;
    if page.n > 1 && page.n > page.pages(total) {
        return Err(Fault::not_found());
    }
    if matches!(view, "home" | "front") {
        list.sort_by_key(|p| !p.sticky)
    }
    let heading = crate::themes::archive::Heading::new(c, q, label, view, term, total);
    let mut markup = String::from("<div class=\"stories\">");
    if list.is_empty() {
        markup.push_str("<p>Nothing to display yet.</p>")
    }
    let japanese = c.opt("WPLANG", "en_US")? == "ja";
    for p in list {
        let href = esc(&p.link(c)?);
        if !p.unlocked(c) {
            write!(markup,r#"<article class="story"><div><h2><a href="{href}">Protected: {}</a></h2><p>This content is password protected.</p></div></article>"#,esc(&p.title)).unwrap();
            continue;
        }
        let (anchor, label) = posts::sections::archive_link(&p, japanese);
        write!(markup,r#"<article class="story">{}<div><div class="tags">{}</div><h2><a href="{href}">{}</a></h2>{}<div class="summary">{}</div><a class="more" href="{href}{anchor}">{label} <span aria-hidden="true">↗</span></a></div></article>"#,media::featured(c,p.featured)?,tags(c,&p)?,esc(&p.title),byline(c,&p)?,crate::smilies::display(c,p.summary())?).unwrap();
    }
    markup.push_str("</div><nav class=\"pagination\" aria-label=\"Pagination\">");
    for (n, text) in [(page.n - 1, "← Newer"), (page.n + 1, "Older →")] {
        if n > 0 && n <= page.pages(total) {
            let mut params = url::form_urlencoded::Serializer::new(String::new());
            params.append_pair("paged", &n.to_string());
            if path == "/"
                && let Some(source) = q.0.get("post_type").and_then(|v| v.as_str())
            {
                params.append_pair("post_type", source);
            }
            if q.has("format") {
                params.append_pair("post_format", q.text("format", ""));
            }
            if path == "/" {
                match view {
                    "date" => {
                        params.append_pair("m", q.text("wpr_archive_date", ""));
                        if let Some(week) = q.text("wpr_archive_week", "").get(4..) {
                            params.append_pair("w", week.strip_prefix('0').unwrap_or(week));
                        }
                    }
                    "home" => {
                        params.append_pair("page_id", &c.opt("page_for_posts", "0")?);
                    }
                    "author" => {
                        params.append_pair("author", &q.number("author", 0)?.to_string());
                    }
                    "taxonomy" if q.has("format") => {
                        params.append_pair("post_format", q.text("format", ""));
                    }
                    _ => {}
                }
            }
            if q.has("search") {
                params.append_pair("s", q.text("search", ""));
            }
            write!(
                markup,
                "<a href=\"{}{}?{}\">{text}</a>",
                c.prefix,
                esc(path),
                esc(&params.finish())
            )
            .unwrap();
        }
    }
    markup.push_str("</nav>");
    resource_page(c, view, label, &markup, None, false, Some(&heading))
}
pub(crate) fn missing(c: &Ctx) -> Result<(&'static str, String)> {
    let (title, heading, detail, home) = if c.opt("WPLANG", "en_US")? == "ja" {
        (
            "ページが見つかりません",
            "ページが見つかりません",
            "お探しのページは見つかりませんでした。",
            "ホームに戻る",
        )
    } else {
        (
            "Not found",
            "Page not found",
            "We couldn’t find that page.",
            "Return home",
        )
    };
    Ok((
        title,
        format!(
            r#"<article class="single"><h1>{heading}</h1><p>{detail}</p><a href="{}/">{home}</a></article>"#,
            c.prefix
        ),
    ))
}
pub fn route(c: &Ctx, r: &Http) -> Result<Response> {
    match page_route(c, r) {
        Err(Fault(axum::http::StatusCode::NOT_FOUND, _, _)) => {
            let (title, markup) = missing(c)?;
            let mut response = public_page(c, "notFound", title, &markup)?;
            *response.status_mut() = axum::http::StatusCode::NOT_FOUND;
            Ok(response)
        }
        other => other,
    }
}
/// Plain archive aliases and script-free taxonomy selectors. Only built-in
/// or explicitly registered taxonomy slugs can select a result set.
fn selected_term(c: &Ctx, input: &Data) -> Result<Option<terms::Term>> {
    let selectors = ["cat", "category_name", "tag", "term"];
    let mut selected = selectors.iter().copied().filter(|k| input.has(k));
    let key = selected.next();
    if selected.next().is_some() || input.has("taxonomy") != (key == Some("term")) {
        return Err(Fault::not_found());
    }
    let Some(key) = key else { return Ok(None) };
    if key == "cat" {
        return Ok(Some(terms::get(
            c.db,
            "category",
            positive(input.text(key, ""))?,
        )?));
    }
    let tax = match key {
        "category_name" => "category",
        "tag" => "post_tag",
        _ => input.text("taxonomy", ""),
    };
    if !matches!(tax, "category" | "post_tag") && !c.registry.taxonomies.contains_key(tax) {
        return Err(Fault::not_found());
    }
    terms::by_archive_slug(c, tax, input.text(key, ""))?
        .map(Some)
        .ok_or_else(Fault::not_found)
}

fn page_route(c: &Ctx, r: &Http) -> Result<Response> {
    let mut q = Data::default();
    q.set("per_page", c.opt("posts_per_page", "10")?);
    q.set("page", r.q.number("paged", 1)?);
    let path = r.path.trim_matches('/');
    if path == "wp-sitemap.xml"
        || path == "sitemap.xml"
        || path.starts_with("wp-sitemap-") && path.ends_with(".xml")
        || path.is_empty() && r.q.has("sitemap")
    {
        return sitemap::route(c, r, path);
    }
    if let Some((root, key)) = feeds::detect(path, &r.q) {
        return feeds::route(c, r, root, key);
    }
    if path.is_empty() {
        if let Some(label) = dates::from_query(c, &r.q, &mut q)? {
            return archive(c, &q, &label, "post", "/", "date", None);
        }
        if r.q.has("post_format") {
            let format = r.q.text("post_format", "");
            if !posts::FORMATS.contains(&format) {
                return Err(Fault::not_found());
            }
            q.set("format", format);
            return archive(c, &q, format, "post", "/", "taxonomy", None);
        }
        if r.q.has("post_type") {
            let kind = r.q.text("post_type", "");
            if !c.registry.public(kind) {
                return Err(Fault::not_found());
            }
            if !r.q.has("p") && !r.q.has("page_id") {
                if r.q.has("s") {
                    q.set("search", r.q.text("s", ""));
                }
                q.set("post_type", kind);
                let title = c.registry.types.get(kind).map_or(kind, String::as_str);
                return archive(
                    c,
                    &q,
                    title,
                    kind,
                    "/",
                    if q.has("search") { "search" } else { "archive" },
                    None,
                );
            }
        }
        if r.q.has("s") {
            let s = r.q.text("s", "");
            q.set("search", s);
            return archive(c, &q, &format!("Search: {s}"), "any", "/", "search", None);
        }
        if r.q.has("pagename") {
            let page = posts::page_by_path(c.db, r.q.text("pagename", ""))?
                .ok_or_else(Fault::not_found)?;
            return single(c, page, r);
        }
        if r.q.has("name") {
            return single(c, posts::by_slug(c.db, r.q.text("name", ""))?, r);
        }
        if r.q.has("author") {
            let id = positive(r.q.text("author", ""))?;
            let a = users::get(c.db, id)?;
            q.set("author", id);
            let (count, _) = posts::listing(c, "post", &q)?;
            if count == 0 {
                return Err(Fault::not_found());
            }
            return archive(c, &q, &a.name, "post", "/", "author", None);
        }
        if let Some(term) = selected_term(c, &r.q)? {
            let kind = term.archive_filter(c, &mut q);
            return archive(
                c,
                &q,
                &term.name,
                kind,
                &term.archive_path(c),
                taxonomy_view(&term.tax),
                Some(&term),
            );
        }
        if r.q.has("p") || r.q.has("page_id") {
            return single(
                c,
                posts::by_id(c.db, r.q.number("p", r.q.number("page_id", 0)?)?)?,
                r,
            );
        }
        if r.q.has("attachment_id") {
            let id = r.q.number("attachment_id", 0)?;
            let p = posts::get(c.db, "attachment", id)?;
            if p.status != "inherit" {
                return Err(Fault::not_found());
            }
            return public_page(
                c,
                "attachment",
                &p.title,
                &format!(
                    "<article class=\"single\"><h1>{}</h1>{}{}</article>",
                    esc(&p.title),
                    media::display(c, &p)?,
                    crate::smilies::display(c, posts::render(&p.excerpt))?
                ),
            );
        }
        if c.opt("show_on_front", "posts")? == "page"
            && let Ok(id) = positive(&c.opt("page_on_front", "0")?)
            && let Ok(p) = posts::get(c.db, "page", id)
            && p.status == "publish"
        {
            return single(c, p, r);
        }
        return archive(c, &q, "Latest stories", "post", "/", "front", None);
    }
    if let Some((term, page)) = terms::archive_at(c, path)? {
        if let Some(n) = page {
            q.set("page", n);
        }
        let kind = term.archive_filter(c, &mut q);
        return archive(
            c,
            &q,
            &term.name,
            kind,
            &term.archive_path(c),
            taxonomy_view(&term.tax),
            Some(&term),
        );
    }
    let parts: Vec<_> = path.split('/').collect();
    match parts.as_slice() {
        ["robots.txt"] => Ok(content(
            "text/plain; charset=utf-8",
            if c.opt("blog_public", "1")? == "0" {
                "User-agent: *\nDisallow: /\n".to_owned()
            } else {
                format!(
                    "User-agent: *\nDisallow: {}/wp-admin/\nSitemap: {}/wp-sitemap.xml\n",
                    c.prefix, c.base
                )
            },
        )),
        ["page", number] => {
            let selected = positive(number)?;
            if c.opt("show_on_front", "posts")? == "page"
                && let Ok(id) = positive(&c.opt("page_on_front", "0")?)
                && let Ok(home) = posts::get(c.db, "page", id)
                && home.status == "publish"
            {
                return singular_page(
                    c,
                    home,
                    r,
                    Some(usize::try_from(selected).map_err(|_| Fault::not_found())?),
                );
            }
            q.set("page", selected);
            archive(c, &q, "Latest stories", "post", "/", "front", None)
        }
        [kind] if c.registry.types.contains_key(*kind) => archive(
            c,
            &q,
            &c.registry.types[*kind],
            kind,
            &r.path,
            "archive",
            None,
        ),
        ["author", slug] => {
            let (id, name): (i64, String) =
                c.db.query_row(
                    "SELECT ID,display_name FROM wp_users u WHERE user_nicename=?",
                    [slug],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .ok_or_else(Fault::not_found)?;
            q.set("author", id);
            if posts::listing(c, "any", &q)?.0 == 0 {
                return Err(Fault::not_found());
            }
            archive(c, &q, &name, "any", &r.path, "author", None)
        }
        _ => {
            let Some((p, redirect)) = crate::permalink::resolve(c, path)? else {
                if let Some((post, number)) = posts::sections::suffix(c, path)? {
                    return singular_page(c, post, r, Some(number));
                }
                if let Some(url) = crate::legacy_links::resolve(c, path)? {
                    return moved(&url);
                }
                return date_archive(c, &mut q, &parts, &r.path);
            };
            if redirect {
                return moved(&p.link(c)?);
            }
            single(c, p, r)
        }
    }
}
fn moved(url: &str) -> Result<Response> {
    let mut resp = crate::web::redirect(url)?;
    *resp.status_mut() = axum::http::StatusCode::MOVED_PERMANENTLY;
    Ok(resp)
}
fn date_archive(c: &Ctx, q: &mut Data, parts: &[&str], path: &str) -> Result<Response> {
    dates::range(c, q, parts)?;
    archive(c, q, &parts.join("/"), "post", path, "date", None)
}
