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
    fn term(&mut self, c: &Ctx, term: terms::Term) {
        self.kind = term.archive_filter(c, &mut self.query).into();
        self.title = term.name;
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
    fn new(c: &Ctx, params: &Data, root: &str, format: &str) -> Result<Self> {
        let mut scope = Self {
            query: Data::default(),
            kind: "post".into(),
            comments: format.starts_with("comments-"),
            title: String::new(),
        };
        scope.query.set("per_page", c.opt("posts_per_rss", "10")?);
        scope.query.set("page", params.number("paged", 1)?);
        if root.is_empty() {
            if let Some(title) = super::dates::from_query(c, params, &mut scope.query)? {
                scope.title = title;
            } else if params.has("p") || params.has("page_id") {
                let id = positive(params.text("p", params.text("page_id", "")))?;
                scope.replies(c, posts::by_id(c.db, id)?)?;
            } else if let Some(term) = super::selected_term(c, params)? {
                scope.term(c, term);
            } else if params.has("author") {
                scope.author(c, positive(params.text("author", ""))?)?;
            } else if params.has("post_type") {
                let kind = params.text("post_type", "");
                if !c.registry.public(kind) {
                    return Err(Fault::not_found());
                }
                scope.kind = kind.to_owned();
                scope.title = c.registry.types.get(kind).cloned().unwrap_or_default();
            }
            if params.has("s") {
                let text = params.text("s", "");
                scope.query.set("search", text);
                scope.title = format!("Search: {text}");
            }
            if params.has("post_format") {
                let fmt = params.text("post_format", "");
                if !posts::FORMATS.contains(&fmt) {
                    return Err(Fault::not_found());
                }
                scope.query.set("format", fmt);
            }
        } else if let Some((term, page)) = terms::archive_at(c, root)? {
            if let Some(n) = page {
                scope.query.set("page", n);
            }
            scope.term(c, term);
        } else {
            let parts = root.split('/').collect::<Vec<_>>();
            match parts.as_slice() {
                ["comments"] => scope.comments = true,
                [kind] if c.registry.types.contains_key(*kind) => {
                    scope.kind = kind.to_string();
                    scope.title = c.registry.types[*kind].clone();
                }
                ["author", slug] => scope.author(c, super::archives::author_info(c, slug)?.0)?,
                _ => {
                    if let Some((post, _)) = permalink::resolve(c, root)? {
                        scope.replies(c, post)?;
                    } else {
                        let base = super::archives::split_paging(root, &mut scope.query)?;
                        if let Some(text) = super::archives::search(base)? {
                            if params.has("post_type") {
                                let kind = params.text("post_type", "");
                                if !c.registry.public(kind) {
                                    return Err(Fault::not_found());
                                }
                                scope.kind = kind.to_owned();
                            }
                            scope.query.set("search", text.as_str());
                            scope.title = format!("Search: {text}");
                        } else if let Some(kind) = c.registry.types.get(base) {
                            scope.kind = base.to_owned();
                            scope.title = kind.clone();
                        } else if let Some(slug) =
                            base.strip_prefix("author/").filter(|s| !s.contains('/'))
                        {
                            let (id, _) = super::archives::author_info(c, slug)?;
                            scope.author(c, id)?;
                        } else {
                            let parts = base.split('/').collect::<Vec<_>>();
                            super::dates::range(c, &mut scope.query, &parts)?;
                            scope.title = base.to_owned();
                        }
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

/// Resolve an article-feed URL inside this site only. This does not perform
/// HTTP or invoke the full feed renderer, which can contain this block again.
pub(crate) fn block_rows(c: &Ctx, url: &str, limit: usize) -> Result<Vec<Post>> {
    if url.is_empty()
        || url.len() > 2048
        || url.contains(['#', '\\'])
        || url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(Fault::not_found());
    }
    let local = if url.starts_with('/') {
        url.strip_prefix(&c.prefix)
    } else {
        url.strip_prefix(&c.base)
    }
    .and_then(|raw| raw.strip_prefix('/'))
    .ok_or_else(Fault::not_found)?;
    let (path, query) = local.split_once('?').unwrap_or((local, ""));
    let path = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .map_err(|_| Fault::not_found())?;
    if path.starts_with('/')
        || path.contains("//")
        || path.contains(['\\', '?', '#'])
        || path.chars().any(char::is_control)
        || path.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err(Fault::not_found());
    }
    let q = Data::form(query.as_bytes())?;
    if q.0.iter().any(|(k, v)| {
        !v.is_string()
            || !matches!(
                k.as_str(),
                "feed"
                    | "m"
                    | "year"
                    | "monthnum"
                    | "day"
                    | "w"
                    | "wpr_week"
                    | "cat"
                    | "category_name"
                    | "taxonomy"
                    | "term"
                    | "tag"
                    | "author"
                    | "post_type"
                    | "post_format"
                    | "s"
                    | "paged"
            )
    }) {
        return Err(Fault::not_found());
    }
    let (root, key) = detect(path.trim_end_matches('/'), &q).ok_or_else(Fault::not_found)?;
    Format::parse(key)?;
    let guest = c.anonymous();
    let scope = Scope::new(&guest, &q, root, key)?;
    if scope.comments {
        return Err(Fault::not_found());
    }
    // Preserve the underlying feed's page boundaries, including posts_per_rss.
    let rows = posts::listing_preview(&guest, &scope.kind, &scope.query)?.1;
    Ok(rows
        .into_iter()
        .filter(|p| p.status == "publish" && !p.protected)
        .take(limit)
        .collect())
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
        let replies = if comments::is_open(c, &p)? {
            let count = comments::approved_count(c.db, p.id)?;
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
            summary: xml(&crate::smilies::display(c, p.summary())?),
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
        let rendered = xml(&crate::smilies::display(c, posts::render(&row.content))?);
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
        "m",
        "year",
        "monthnum",
        "day",
        "w",
        "wpr_week",
        "cat",
        "category_name",
        "taxonomy",
        "term",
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
    let scope = Scope::new(&guest, &r.q, root, key)?;
    if scope.comments && !matches!(format, Format::Atom | Format::Rss2) {
        return Err(Fault::not_found());
    }
    let records = items(&guest, &scope)?;
    let body = render(&guest, r, &scope, format, &records)?;
    tx.commit()?;
    super::xml::respond(r, format.mime(), body)
}
