use crate::{
    comments,
    data::{Data, Page, esc, iso, positive, rfc2822},
    error::{Fault, Result},
    media,
    posts::{self, Post},
    terms, users,
    web::{Ctx, Http, content, html},
};
use axum::{http::HeaderValue, response::Response};
use rusqlite::OptionalExtension;
use std::fmt::Write as _;

fn public_page(c: &Ctx, view: &str, title: &str, main: &str) -> Result<Response> {
    resource_page(c, view, title, main, None)
}
fn resource_page(
    c: &Ctx,
    view: &str,
    title: &str,
    main: &str,
    resource: Option<&Post>,
) -> Result<Response> {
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
        for p in posts::listing(c, "page", &q)?.1 {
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
    let robots = if c.opt("blog_public", "1")? == "0" {
        "<meta name=robots content=\"noindex,nofollow\">"
    } else {
        ""
    };
    let site_link = format!(r#"<a class="wordmark" href="{root}/">{site}</a>"#);
    let header = format!(
        r#"<header class="mast">{site_link}<nav aria-label="Pages">{nav}<a href="{root}/feed/">RSS ↗</a></nav></header>"#
    );
    let footer = format!(
        r#"<footer class="foot"><div><strong>{site}</strong><p>{desc}</p><a href="{root}/wp-admin/">Site admin</a></div>
<form method="get" action="{root}/" role="search"><label>Search<input name="s" type="search" placeholder="Find a story" required></label><button>Go</button></form></footer>"#
    );
    let page_layout = theme.render(
        c,
        view,
        crate::themes::Fragments {
            header: &header,
            content: main,
            footer: &footer,
            navigation: &nav,
            site_link: &site_link,
            site_title: &site,
            description: &desc,
            title: &title,
        },
    )?;
    let style_link = crate::styles::link(c, &theme.slug)?;
    let page = format!(
        r##"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title><meta name="description" content="{desc}">{robots}
<link href="{root}/assets/style.css" rel="stylesheet"><link rel="alternate" type="application/rss+xml" href="{root}/feed/"><link rel="https://api.w.org/" href="{root}/wp-json/">{alternate_head}{}{style_link}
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
                "<a class=\"term\" href=\"{}/{}/{}/\">{}{}</a>",
                c.prefix,
                terms::path_name(tax),
                esc(&term.slug),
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
fn single(c: &Ctx, p: Post) -> Result<Response> {
    if !p.visible(c) || !c.registry.public(&p.kind) || p.status == "trash" {
        return Err(Fault::not_found());
    }
    if !p.unlocked(c) {
        return public_page(
            c,
            if p.kind == "page" { "page" } else { "single" },
            &p.title,
            &crate::post_access::form(c, &p, false),
        );
    }
    let title = esc(&p.title);
    let banner = if p.status != "publish" {
        "<p class=\"badge\">Private preview</p>"
    } else {
        ""
    };
    let byline = if p.kind != "page" {
        byline(c, &p)?
    } else {
        String::new()
    };
    let replies = if p.status == "publish" {
        comments::public_html(c, &p)?
    } else {
        String::new()
    };
    let extra = c.registry.display(c.db, &p)?;
    let markup = format!(
        r#"<article class="single">{banner}<div class="tags">{}</div><h1>{title}</h1>{byline}{}<div class="prose">{}</div>{extra}{replies}</article>"#,
        tags(c, &p)?,
        media::featured(c, p.featured)?,
        crate::blocks::content(c, &p)?
    );
    resource_page(
        c,
        if p.kind == "page" { "page" } else { "single" },
        &p.title,
        &markup,
        (p.status == "publish").then_some(&p),
    )
}
fn archive(c: &Ctx, q: &Data, label: &str, kind: &str, path: &str) -> Result<Response> {
    let page = Page::new(q)?;
    let (total, mut list) = posts::listing(c, kind, q)?;
    if page.n > 1 && page.n > page.pages(total) {
        return Err(Fault::not_found());
    }
    if path == "/" && !q.has("search") {
        list.sort_by_key(|p| !p.sticky)
    }
    let mut markup = format!(
        "<header class=\"intro\"><h1>{}</h1><span>{total:02}</span></header><div class=\"stories\">",
        esc(label)
    );
    if list.is_empty() {
        markup.push_str("<p>Nothing to display yet.</p>")
    }
    for p in list {
        let href = esc(&p.link(c)?);
        if !p.unlocked(c) {
            write!(markup,r#"<article class="story"><div><h2><a href="{href}">Protected: {}</a></h2><p>This content is password protected.</p></div></article>"#,esc(&p.title)).unwrap();
            continue;
        }
        write!(markup,r#"<article class="story">{}<div><div class="tags">{}</div><h2><a href="{href}">{}</a></h2>{}<div class="summary">{}</div><a class="more" href="{href}">Continue reading <span aria-hidden="true">↗</span></a></div></article>"#,media::featured(c,p.featured)?,tags(c,&p)?,esc(&p.title),byline(c,&p)?,p.summary()).unwrap();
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
    public_page(
        c,
        if q.has("search") {
            "search"
        } else if path == "/" && !q.has("format") {
            "front"
        } else {
            "archive"
        },
        label,
        &markup,
    )
}
fn feeds(c: &Ctx, kind: &str, atom: bool) -> Result<Response> {
    if kind != "post" && !c.registry.types.contains_key(kind) {
        return Err(Fault::not_found());
    }
    let site = esc(&c.opt("blogname", "")?);
    let desc = esc(&c.opt("blogdescription", "")?);
    let base = if kind == "post" {
        esc(&c.base)
    } else {
        format!("{}/{kind}", esc(&c.base))
    };
    let mut q = Data::default();
    q.set("per_page", c.opt("posts_per_rss", "10")?);
    let posts = posts::syndicated(c, kind, &q)?;
    let mut text = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    if atom {
        let updated = posts
            .first()
            .map(|p| iso(&p.modified))
            .unwrap_or_else(|| iso(&crate::data::now()));
        write!(text,r#"<feed xmlns="http://www.w3.org/2005/Atom"><id>{base}/</id><title>{site}</title><link rel="self" href="{base}/feed/atom/"/><link href="{base}/"/><updated>{updated}Z</updated>"#).unwrap();
    } else {
        write!(text,r#"<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel><title>{site}</title><description>{desc}</description><link>{base}/</link>"#).unwrap();
    }
    for p in posts {
        if p.protected {
            continue;
        }
        let title = esc(&p.title);
        let url = esc(&p.link(c)?);
        let guid = esc(&p.guid);
        let body = esc(&crate::blocks::content(c, &p)?);
        if atom {
            let author = esc(&users::get(c.db, p.author)?.name);
            write!(text,r#"<entry><title>{title}</title><id>{guid}</id><link href="{url}"/><author><name>{author}</name></author><updated>{}Z</updated><published>{}Z</published><content type="html">{body}</content></entry>"#,iso(&p.modified),iso(&p.date)).unwrap();
        } else {
            write!(text,r#"<item><title>{title}</title><link>{url}</link><guid isPermaLink="false">{guid}</guid><pubDate>{}</pubDate><description>{}</description><content:encoded>{body}</content:encoded></item>"#,rfc2822(&p.date)?,esc(&p.summary())).unwrap()
        }
    }
    text.push_str(if atom { "</feed>" } else { "</channel></rss>" });
    Ok(content(
        if atom {
            "application/atom+xml; charset=utf-8"
        } else {
            "application/rss+xml; charset=utf-8"
        },
        text,
    ))
}
fn sitemap(c: &Ctx) -> Result<Response> {
    if c.opt("blog_public", "1")? == "0" {
        return Err(Fault::not_found());
    }
    let mut text = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc>{}/</loc></url>"#,
        esc(&c.base)
    );
    let types = c.registry.public_types();
    let placeholders = vec!["?"; types.len()].join(",");
    let mut statement=c.db.prepare(&format!("SELECT ID,post_modified FROM wp_posts WHERE post_status='publish' AND post_type IN ({placeholders}) ORDER BY ID LIMIT 49999"))?;
    let mut rows = statement.query(rusqlite::params_from_iter(types))?;
    while let Some(r) = rows.next()? {
        write!(
            text,
            "<url><loc>{}</loc><lastmod>{}Z</lastmod></url>",
            esc(&posts::by_id(c.db, r.get(0)?)?.link(c)?),
            iso(&r.get::<_, String>(1)?)
        )
        .unwrap()
    }
    text.push_str("</urlset>");
    Ok(content("application/xml; charset=utf-8", text))
}
pub fn route(c: &Ctx, r: &Http) -> Result<Response> {
    match page_route(c, r) {
        Err(Fault(axum::http::StatusCode::NOT_FOUND, _, _)) => {
            let mut response = public_page(
                c,
                "notFound",
                "Not found",
                &format!(
                    r#"<article class="single"><h1>Page not found</h1><p>We couldn’t find that page.</p><a href="{}/">Return home</a></article>"#,
                    c.prefix
                ),
            )?;
            *response.status_mut() = axum::http::StatusCode::NOT_FOUND;
            Ok(response)
        }
        other => other,
    }
}
fn page_route(c: &Ctx, r: &Http) -> Result<Response> {
    let mut q = Data::default();
    q.set("per_page", c.opt("posts_per_page", "10")?);
    q.set("page", r.q.number("paged", 1)?);
    let path = r.path.trim_matches('/');
    if path.is_empty() {
        if r.q.has("feed") {
            return feeds(
                c,
                r.q.text("post_type", "post"),
                r.q.text("feed", "") == "atom",
            );
        }
        if r.q.has("post_format") {
            let format = r.q.text("post_format", "");
            if !posts::FORMATS.contains(&format) {
                return Err(Fault::not_found());
            }
            q.set("format", format);
            return archive(c, &q, format, "post", "/");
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
                return archive(c, &q, title, kind, "/");
            }
        }
        if r.q.has("s") {
            let s = r.q.text("s", "");
            q.set("search", s);
            return archive(c, &q, &format!("Search: {s}"), "any", "/");
        }
        if r.q.has("name") || r.q.has("pagename") {
            let name = r.q.text("name", r.q.text("pagename", ""));
            return single(
                c,
                posts::by_slug(c.db, name.rsplit('/').next().unwrap_or(""))?,
            );
        }
        if r.q.has("author") {
            let id = positive(r.q.text("author", ""))?;
            let a = users::get(c.db, id)?;
            q.set("author", id);
            let (count, _) = posts::listing(c, "post", &q)?;
            if count == 0 {
                return Err(Fault::not_found());
            }
            return archive(c, &q, &a.name, "post", "/");
        }
        if r.q.has("cat") || r.q.has("category_name") || r.q.has("tag") {
            let tax = if r.q.has("tag") {
                "post_tag"
            } else {
                "category"
            };
            let id = if r.q.has("cat") {
                positive(r.q.text("cat", ""))?
            } else {
                terms::by_slug(c.db, tax, r.q.text("category_name", r.q.text("tag", "")))?
                    .ok_or_else(Fault::not_found)?
            };
            let term = terms::get(c.db, tax, id)?;
            q.set(terms::route_name(tax), id);
            return archive(c, &q, &term.name, "post", "/");
        }
        if r.q.has("p") || r.q.has("page_id") {
            return single(
                c,
                posts::by_id(c.db, r.q.number("p", r.q.number("page_id", 0)?)?)?,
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
                    posts::render(&p.excerpt)
                ),
            );
        }
        if c.opt("show_on_front", "posts")? == "page"
            && let Ok(id) = positive(&c.opt("page_on_front", "0")?)
            && let Ok(p) = posts::get(c.db, "page", id)
            && p.status == "publish"
        {
            return single(c, p);
        }
        return archive(c, &q, "Latest stories", "post", "/");
    }
    let parts: Vec<_> = path.split('/').collect();
    match parts.as_slice() {
        ["feed"] | ["feed", "rss2"] | ["rss"] | ["rss2"] => feeds(c, "post", false),
        ["feed", "atom"] | ["atom"] => feeds(c, "post", true),
        [kind, "feed"] | [kind, "feed", "rss2"] if c.registry.types.contains_key(*kind) => {
            feeds(c, kind, false)
        }
        [kind, "feed", "atom"] if c.registry.types.contains_key(*kind) => feeds(c, kind, true),
        ["wp-sitemap.xml"] | ["sitemap.xml"] => sitemap(c),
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
            q.set("page", positive(number)?);
            archive(c, &q, "Latest stories", "post", "/")
        }
        [kind] if c.registry.types.contains_key(*kind) => {
            archive(c, &q, &c.registry.types[*kind], kind, &r.path)
        }
        [tax, slug] if c.registry.taxonomies.contains_key(*tax) => {
            let id = terms::by_slug(c.db, tax, slug)?.ok_or_else(Fault::not_found)?;
            let term = terms::get(c.db, tax, id)?;
            q.set(tax, id);
            archive(c, &q, &term.name, "any", &r.path)
        }
        [t @ ("category" | "tag"), slug] => {
            let tax = if *t == "category" {
                "category"
            } else {
                "post_tag"
            };
            let id = terms::by_slug(c.db, tax, slug)?.ok_or_else(Fault::not_found)?;
            let term = terms::get(c.db, tax, id)?;
            q.set(terms::route_name(tax), id);
            archive(c, &q, &term.name, "post", &r.path)
        }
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
            archive(c, &q, &name, "any", &r.path)
        }
        _ => {
            let Some((p, redirect)) = crate::permalink::resolve(c, path)? else {
                return date_archive(c, &mut q, &parts, &r.path);
            };
            if redirect {
                let mut resp = crate::web::redirect(&p.link(c)?)?;
                *resp.status_mut() = axum::http::StatusCode::MOVED_PERMANENTLY;
                return Ok(resp);
            }
            if p.kind == "page"
                && c.opt("show_on_front", "posts")? == "page"
                && c.opt("page_for_posts", "0")? == p.id.to_string()
            {
                return archive(c, &q, &p.title, "post", &r.path);
            }
            single(c, p)
        }
    }
}
fn date_archive(c: &Ctx, q: &mut Data, parts: &[&str], path: &str) -> Result<Response> {
    use chrono::{Months, NaiveDate};
    if !(1..=3).contains(&parts.len())
        || parts[0].len() != 4
        || parts
            .iter()
            .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(Fault::not_found());
    }
    let year = parts[0].parse::<i32>().map_err(|_| Fault::not_found())?;
    let month = parts
        .get(1)
        .unwrap_or(&"1")
        .parse::<u32>()
        .map_err(|_| Fault::not_found())?;
    let day = parts
        .get(2)
        .unwrap_or(&"1")
        .parse::<u32>()
        .map_err(|_| Fault::not_found())?;
    let start = NaiveDate::from_ymd_opt(year, month, day).ok_or_else(Fault::not_found)?;
    let end = match parts.len() {
        1 => start.checked_add_months(Months::new(12)),
        2 => start.checked_add_months(Months::new(1)),
        _ => start.succ_opt(),
    }
    .ok_or_else(Fault::not_found)?;
    q.set("after", c.clock.zone.boundary(start, true)?);
    q.set("before", c.clock.zone.boundary(end, false)?);
    archive(c, q, &parts.join("/"), "post", path)
}
