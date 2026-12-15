//! Core RSS/Atom/RDF endpoints. All queries and dynamic blocks execute in an
//! anonymous view, irrespective of the caller's session or post password grant.
use crate::{
    comments,
    data::{Data, iso, positive, rfc2822},
    error::{Fault, Result},
    permalink,
    posts::{self, Post},
    terms, users,
    web::{Ctx, Http},
    wxr::xml,
};
use axum::response::Response;
use rusqlite::OptionalExtension;
use std::fmt::Write as _;

const MAX_FEED: usize = 16 * 1024 * 1024;
#[derive(Clone, Copy, PartialEq)]
enum Format {
    Rss2,
    Atom,
    Rdf,
    Rss,
}
impl Format {
    fn parse(key: &str) -> Result<Self> {
        match key {
            "" | "feed" | "rss2" | "comments-rss2" => Ok(Self::Rss2),
            "atom" | "comments-atom" => Ok(Self::Atom),
            "rdf" => Ok(Self::Rdf),
            "rss" => Ok(Self::Rss),
            _ => Err(Fault::not_found()),
        }
    }
    fn mime(self) -> &'static str {
        match self {
            Self::Atom => "application/atom+xml; charset=utf-8",
            Self::Rdf => "application/rdf+xml; charset=utf-8",
            _ => "application/rss+xml; charset=utf-8",
        }
    }
}

struct Scope {
    query: Data,
    kind: String,
    comments: bool,
    title: String,
}
impl Scope {
    fn term(&mut self, c: &Ctx, tax: &str, id: i64) -> Result<()> {
        let term = terms::get(c.db, tax, id)?;
        if c.registry.taxonomies.contains_key(tax) {
            self.kind = "any".into();
        }
        self.query.set(terms::route_name(tax), id);
        self.title = term.name;
        Ok(())
    }
    fn author(&mut self, c: &Ctx, id: i64) -> Result<()> {
        self.title = users::get(c.db, id)?.name;
        self.kind = "any".into();
        self.query.set("author", id);
        if posts::listing_preview(c, "any", &self.query)?.0 == 0 {
            return Err(Fault::not_found());
        }
        Ok(())
    }
    fn replies(&mut self, c: &Ctx, post: Post) -> Result<()> {
        if !c.registry.public(&post.kind) || post.status != "publish" || post.protected {
            return Err(Fault::not_found());
        }
        self.title = post.title;
        self.comments = true;
        self.query.set("post", post.id);
        Ok(())
    }
    fn new(c: &Ctx, r: &Http, root: &str, format: &str) -> Result<Self> {
        let mut scope = Self {
            query: Data::default(),
            kind: "post".into(),
            comments: format.starts_with("comments-"),
            title: String::new(),
        };
        scope.query.set("per_page", c.opt("posts_per_rss", "10")?);
        scope.query.set("page", r.q.number("paged", 1)?);
        if root.is_empty() {
            if r.q.has("p") || r.q.has("page_id") {
                let id = positive(r.q.text("p", r.q.text("page_id", "")))?;
                scope.replies(c, posts::by_id(c.db, id)?)?;
            } else if r.q.has("cat") {
                scope.term(c, "category", positive(r.q.text("cat", ""))?)?;
            } else if r.q.has("category_name") || r.q.has("tag") {
                let tax = if r.q.has("tag") {
                    "post_tag"
                } else {
                    "category"
                };
                let slug = r.q.text("tag", r.q.text("category_name", ""));
                scope.term(
                    c,
                    tax,
                    terms::by_slug(c.db, tax, slug)?.ok_or_else(Fault::not_found)?,
                )?;
            } else if r.q.has("author") {
                scope.author(c, positive(r.q.text("author", ""))?)?;
            } else if r.q.has("post_type") {
                let kind = r.q.text("post_type", "");
                if !c.registry.public(kind) {
                    return Err(Fault::not_found());
                }
                scope.kind = kind.to_owned();
                scope.title = c.registry.types.get(kind).cloned().unwrap_or_default();
            }
            if r.q.has("s") {
                let text = r.q.text("s", "");
                scope.query.set("search", text);
                scope.title = format!("Search: {text}");
            }
            if r.q.has("post_format") {
                let fmt = r.q.text("post_format", "");
                if !posts::FORMATS.contains(&fmt) {
                    return Err(Fault::not_found());
                }
                scope.query.set("format", fmt);
            }
        } else {
            let parts = root.split('/').collect::<Vec<_>>();
            match parts.as_slice() {
                ["comments"] => scope.comments = true,
                [kind] if c.registry.types.contains_key(*kind) => {
                    scope.kind = kind.to_string();
                    scope.title = c.registry.types[*kind].clone();
                }
                ["author", slug] => {
                    let id: i64 =
                        c.db.query_row(
                            "SELECT ID FROM wp_users WHERE user_nicename=?",
                            [slug],
                            |row| row.get(0),
                        )
                        .optional()?
                        .ok_or_else(Fault::not_found)?;
                    scope.author(c, id)?;
                }
                [base, slug]
                    if matches!(*base, "category" | "tag")
                        || c.registry.taxonomies.contains_key(*base) =>
                {
                    let tax = if *base == "tag" { "post_tag" } else { *base };
                    let id = terms::by_slug(c.db, tax, slug)?.ok_or_else(Fault::not_found)?;
                    scope.term(c, tax, id)?;
                }
                ["search", text] => {
                    scope.query.set("search", *text);
                    scope.title = format!("Search: {text}");
                }
                _ => {
                    if let Some((post, _)) = permalink::resolve(c, root)? {
                        scope.replies(c, post)?;
                    } else {
                        super::date_range(c, &mut scope.query, &parts)?;
                        scope.title = root.to_owned();
                    }
                }
            }
        }
        if scope.comments
            && !scope.query.has("post")
            && (!scope.title.is_empty() || scope.kind != "post" || scope.query.has("format"))
        {
            return Err(Fault::not_found());
        }
        Ok(scope)
    }
}

struct Item {
    title: String,
    url: String,
    guid: String,
    author: String,
    published: String,
    modified: String,
    summary: String,
    body: Option<String>,
    categories: Vec<String>,
    replies: Option<(String, i64)>,
}
pub(super) fn replies_link(href: &str) -> String {
    if href.contains('?') {
        format!("{href}&feed=rss2")
    } else {
        format!("{}/feed/", href.trim_end_matches('/'))
    }
}

impl Item {
    fn from_post(c: &Ctx, p: Post, summary_only: bool) -> Result<Self> {
        let url = p.link(c)?;
        let replies = if p.comments == "open" {
            let count=c.db.query_row("SELECT count(*) FROM wp_comments WHERE comment_post_ID=? AND comment_approved='approved'",[p.id],|r|r.get(0))?;
            Some((xml(&replies_link(&url)), count))
        } else {
            None
        };
        let mut categories = vec![];
        for tax in ["category", "post_tag"]
            .into_iter()
            .chain(c.registry.taxes(&p.kind))
        {
            for id in terms::relationships(c.db, p.id, tax)? {
                categories.push(xml(&terms::get(c.db, tax, id)?.name));
            }
        }
        let author = users::get(c.db, p.author)?.name;
        let body = if summary_only {
            None
        } else {
            Some(xml(&crate::blocks::content(c, &p)?))
        };
        Ok(Self {
            title: xml(&p.title),
            url: xml(&url),
            guid: xml(if p.guid.is_empty() { &url } else { &p.guid }),
            author: xml(&author),
            summary: xml(&p.summary()),
            body,
            published: p.date,
            modified: p.modified,
            categories,
            replies,
        })
    }
    fn from_comment(c: &Ctx, row: comments::Comment) -> Result<Self> {
        let parent = posts::by_id(c.db, row.post)?;
        if !c.registry.public(&parent.kind)
            || parent.status != "publish"
            || parent.protected
            || row.status != "approved"
        {
            return Err(Fault::not_found());
        }
        let url = xml(&format!("{}#comment-{}", parent.link(c)?, row.id));
        let rendered = xml(&posts::render(&row.content));
        Ok(Self {
            title: xml(&format!("Comment on {} by {}", parent.title, row.name)),
            author: xml(&row.name),
            guid: url.clone(),
            url,
            published: row.date.clone(),
            modified: row.date,
            summary: rendered.clone(),
            body: Some(rendered),
            categories: vec![],
            replies: None,
        })
    }
    fn size(&self) -> usize {
        self.title.len()
            + self.url.len()
            + self.guid.len()
            + self.author.len()
            + self.summary.len()
            + self.body.as_ref().map_or(0, String::len)
            + self.categories.iter().map(String::len).sum::<usize>()
    }
}

fn items(c: &Ctx, scope: &Scope) -> Result<Vec<Item>> {
    let mut out = vec![];
    let mut bytes = 0;
    let mut push = |item: Item| -> Result<()> {
        bytes += item.size();
        if bytes > MAX_FEED {
            return Err(Fault::bad("Reduce the feed length or select excerpts."));
        }
        out.push(item);
        Ok(())
    };
    if scope.comments {
        for row in comments::listing(c, &scope.query)?.1 {
            push(Item::from_comment(c, row)?)?;
        }
    } else {
        let excerpts = c.opt("rss_use_excerpt", "0")? == "1";
        for preview in posts::listing_preview(c, &scope.kind, &scope.query)?.1 {
            if !preview.protected {
                push(Item::from_post(
                    c,
                    posts::by_id(c.db, preview.id)?,
                    excerpts,
                )?)?;
            }
        }
    }
    if out.is_empty() && scope.query.number("page", 1)? > 1 {
        return Err(Fault::not_found());
    }
    Ok(out)
}

fn append(out: &mut String, format: Format, item: &Item) -> Result<()> {
    let Item {
        url,
        guid,
        title,
        author,
        summary,
        body,
        categories,
        replies,
        ..
    } = item;
    let date = iso(&item.published);
    match format {
        Format::Rss2 => {
            write!(out,r#"<item><title>{title}</title><link>{url}</link><guid isPermaLink="false">{guid}</guid><pubDate>{}</pubDate><dc:creator>{author}</dc:creator><description>{summary}</description>"#,rfc2822(&item.published)?).unwrap();
            for cat in categories {
                write!(out, "<category>{cat}</category>").unwrap();
            }
            if let Some(html) = body {
                write!(out, "<content:encoded>{html}</content:encoded>").unwrap();
            }
            if let Some((feed, n)) = replies {
                write!(out,"<comments>{url}#comments</comments><wfw:commentRss>{feed}</wfw:commentRss><slash:comments>{n}</slash:comments>").unwrap();
            }
            out.push_str("</item>");
        }
        Format::Atom => {
            write!(out,r#"<entry><title>{title}</title><id>{guid}</id><link rel="alternate" href="{url}"/><author><name>{author}</name></author><updated>{}Z</updated><published>{date}Z</published><summary type="html">{summary}</summary>"#,iso(&item.modified)).unwrap();
            for cat in categories {
                write!(out, r#"<category term="{cat}"/>"#).unwrap();
            }
            if let Some(html) = body {
                write!(out, r#"<content type="html">{html}</content>"#).unwrap();
            }
            if let Some((feed, _)) = replies {
                write!(
                    out,
                    r#"<link rel="replies" type="application/rss+xml" href="{feed}"/>"#
                )
                .unwrap();
            }
            out.push_str("</entry>");
        }
        Format::Rss => {
            write!(out,"<item><title>{title}</title><link>{url}</link><description>{summary}</description></item>").unwrap();
        }
        Format::Rdf => {
            write!(out,r#"<item rdf:about="{url}"><title>{title}</title><link>{url}</link><dc:date>{date}Z</dc:date><dc:creator>{author}</dc:creator><description>{summary}</description>"#).unwrap();
            for cat in categories {
                write!(out, "<dc:subject>{cat}</dc:subject>").unwrap();
            }
            if let Some(html) = body {
                write!(out, "<content:encoded>{html}</content:encoded>").unwrap();
            }
            out.push_str("</item>");
        }
    }
    Ok(())
}

fn self_link(c: &Ctx, r: &Http) -> Result<String> {
    let mut link = url::Url::parse(&c.base).map_err(Fault::internal)?;
    link.set_path(&format!("{}{}", c.prefix, r.path));
    for k in [
        "feed",
        "cat",
        "category_name",
        "tag",
        "p",
        "page_id",
        "author",
        "post_type",
        "post_format",
        "s",
        "paged",
    ] {
        if r.q.has(k) {
            link.query_pairs_mut().append_pair(k, r.q.text(k, ""));
        }
    }
    Ok(xml(link.as_str()))
}

fn render(c: &Ctx, r: &Http, scope: &Scope, format: Format, entries: &[Item]) -> Result<String> {
    let mut out = String::from(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    let mut name = c.opt("blogname", "")?;
    if !scope.title.is_empty() {
        name = format!("{} – {name}", scope.title);
    }
    if scope.comments {
        name = format!("Comments: {name}");
    }
    let name = xml(&name);
    let desc = xml(&c.opt("blogdescription", "")?);
    let lang = xml(&c.opt("WPLANG", "en_US")?.replace('_', "-"));
    let site = xml(&format!("{}/", c.base));
    let this = self_link(c, r)?;
    let latest = entries
        .iter()
        .map(|e| e.modified.as_str())
        .max()
        .unwrap_or("1970-01-01 00:00:00");
    match format{
        Format::Rss2=>write!(out,r#"<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:wfw="http://wellformedweb.org/CommentAPI/" xmlns:slash="http://purl.org/rss/1.0/modules/slash/"><channel><title>{name}</title><description>{desc}</description><link>{site}</link><atom:link href="{this}" rel="self" type="application/rss+xml"/><lastBuildDate>{}</lastBuildDate><language>{lang}</language>"#,rfc2822(latest)?).unwrap(),
        Format::Atom=>write!(out,r#"<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="{lang}"><id>{this}</id><title>{name}</title><subtitle>{desc}</subtitle><link rel="self" href="{this}"/><link rel="alternate" href="{site}"/><updated>{}Z</updated>"#,iso(latest)).unwrap(),
        Format::Rss=>write!(out,r#"<rss version="0.92"><channel><title>{name}</title><link>{site}</link><description>{desc}</description><language>{lang}</language>"#).unwrap(),
        Format::Rdf=>{
            write!(out,r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns="http://purl.org/rss/1.0/" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/"><channel rdf:about="{this}"><title>{name}</title><link>{site}</link><description>{desc}</description><items><rdf:Seq>"#).unwrap();
            for item in entries{write!(out,r#"<rdf:li rdf:resource="{}"/>"#,item.url).unwrap();}
            out.push_str("</rdf:Seq></items></channel>");
        }
    }
    for item in entries {
        append(&mut out, format, item)?;
    }
    out.push_str(match format {
        Format::Rss2 | Format::Rss => "</channel></rss>",
        Format::Atom => "</feed>",
        Format::Rdf => "</rdf:RDF>",
    });
    if out.len() > MAX_FEED {
        return Err(Fault::bad("Reduce the feed length or select excerpts."));
    }
    Ok(out)
}

pub(super) fn detect<'a>(path: &'a str, q: &'a Data) -> Option<(&'a str, &'a str)> {
    if q.has("feed") {
        return Some((path, q.text("feed", "")));
    }
    if matches!(path, "feed" | "rss" | "rss2" | "atom" | "rdf") {
        return Some(("", path));
    }
    if let Some(kind) = path.strip_prefix("feed/") {
        return Some(("", kind));
    }
    if let Some(root) = path.strip_suffix("/feed") {
        return Some((root, "rss2"));
    }
    path.rsplit_once("/feed/")
}

pub(super) fn route(c: &Ctx, r: &Http, root: &str, key: &str) -> Result<Response> {
    let format = Format::parse(key)?;
    let tx = c.db.unchecked_transaction()?;
    let guest = c.anonymous();
    let scope = Scope::new(&guest, r, root, key)?;
    if scope.comments && !matches!(format, Format::Atom | Format::Rss2) {
        return Err(Fault::not_found());
    }
    let records = items(&guest, &scope)?;
    let body = render(&guest, r, &scope, format, &records)?;
    tx.commit()?;
    super::xml::respond(r, format.mime(), body)
}
