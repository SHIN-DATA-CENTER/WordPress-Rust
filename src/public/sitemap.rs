//! Core-style sitemap providers. URLs are always generated from active public
//! types on this site. Private, non-public, protected and attachment rows do
//! not become discoverable through this path, even for an administrator.
use crate::{
    data::{iso, positive},
    error::{Fault, Result},
    permalink,
    posts::Post,
    terms,
    web::{Ctx, Http},
    wxr::xml,
};
use axum::response::Response;
use rusqlite::params_from_iter;
use std::fmt::Write as _;

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;
const NS: &str = "http://www.sitemaps.org/schemas/sitemap/0.9";
const LIMIT: i64 = 2000;
const MAX_MAPS: i64 = 50_000;
const VISIBLE: &str =
    "p.post_status='publish' AND NOT EXISTS(SELECT 1 FROM post_passwords pw WHERE pw.post_id=p.ID)";

#[derive(Clone, Copy)]
enum Provider<'a> {
    Posts(&'a str),
    Taxonomies(&'a str),
    Users,
    Flat,
}
impl<'a> Provider<'a> {
    fn find(c: &Ctx, key: &'a str) -> Result<Self> {
        if key == "users" {
            return Ok(Self::Users);
        }
        if let Some(name) = key.strip_prefix("posts-")
            && c.registry.public(name)
        {
            return Ok(Self::Posts(name));
        }
        if let Some(name) = key.strip_prefix("taxonomies-")
            && (matches!(name, "category" | "post_tag") || c.registry.taxonomies.contains_key(name))
        {
            return Ok(Self::Taxonomies(name));
        }
        Err(Fault::not_found())
    }
    fn key(self) -> String {
        match self {
            Self::Posts(k) => format!("posts-{k}"),
            Self::Taxonomies(k) => format!("taxonomies-{k}"),
            Self::Users => "users".into(),
            Self::Flat => String::new(),
        }
    }
    fn types(self, c: &Ctx) -> Vec<String> {
        match self {
            Self::Posts(k) => vec![k.to_owned()],
            Self::Taxonomies(k) => c
                .registry
                .taxonomies
                .get(k)
                .map_or_else(|| vec!["post".to_owned()], |spec| spec.types.clone()),
            Self::Users | Self::Flat => c.registry.public_types(),
        }
    }
    fn records(self, c: &Ctx) -> (String, Vec<String>) {
        let mut args = self.types(c);
        let marks = vec!["?"; args.len()].join(",");
        let visible = format!("{VISIBLE} AND p.post_type IN ({marks})");
        let sql = match self {
            Self::Posts(_) | Self::Flat => format!(
                "SELECT p.ID,p.post_name,p.post_type,p.post_modified,p.post_date,p.post_parent,p.post_author FROM wp_posts p WHERE {visible}"
            ),
            Self::Taxonomies(tax) => {
                args.push(tax.into());
                format!("SELECT t.term_id,t.slug,x.parent FROM wp_terms t JOIN wp_term_taxonomy x USING(term_id) WHERE EXISTS(
                    SELECT 1 FROM wp_term_relationships r JOIN wp_posts p ON p.ID=r.object_id WHERE r.term_taxonomy_id=x.term_taxonomy_id AND {visible}
                ) AND x.taxonomy=?")
            }
            Self::Users => format!(
                "SELECT u.ID,u.user_nicename FROM wp_users u WHERE EXISTS(
                SELECT 1 FROM wp_posts p WHERE p.post_author=u.ID AND {visible})"
            ),
        };
        (sql, args)
    }
    fn includes_home(self, c: &Ctx) -> Result<bool> {
        Ok(matches!(self, Self::Posts("page") | Self::Flat)
            && c.opt("show_on_front", "posts")? == "posts")
    }
    fn count(self, c: &Ctx) -> Result<i64> {
        let (base, args) = self.records(c);
        let n: i64 = c.db.query_row(
            &format!("SELECT count(*) FROM ({base})"),
            params_from_iter(args),
            |r| r.get(0),
        )?;
        Ok(n + i64::from(self.includes_home(c)?))
    }
    fn page(self, c: &Ctx, page: i64) -> Result<String> {
        let (base, args) = self.records(c);
        let has_home = self.includes_home(c)?;
        let mut out = format!(r#"{XML}<urlset xmlns="{NS}">"#);
        let mut limit = if matches!(self, Self::Flat) {
            50_000
        } else {
            LIMIT
        };
        let mut offset = (page - 1).checked_mul(limit).ok_or_else(Fault::not_found)?;
        let mut found = false;
        if has_home {
            if offset == 0 {
                write!(out, "<url><loc>{}/</loc></url>", xml(&c.base)).unwrap();
                found = true;
                limit -= 1;
            } else {
                offset -= 1;
            }
        }
        let front = if c.opt("show_on_front", "posts")? == "page" {
            c.opt("page_on_front", "0")?
                .parse::<i64>()
                .unwrap_or_default()
        } else {
            0
        };
        let mut st = c.db.prepare(&format!(
            "{base} ORDER BY 1 ASC LIMIT {limit} OFFSET {offset}"
        ))?;
        let mut rows = st.query(params_from_iter(args))?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let slug: String = row.get(1)?;
            let (url, lastmod) = match self {
                Self::Posts(_) | Self::Flat => {
                    let post = Post {
                        id,
                        slug,
                        kind: row.get(2)?,
                        status: "publish".into(),
                        modified: row.get(3)?,
                        date: row.get(4)?,
                        parent: row.get(5)?,
                        author: row.get(6)?,
                        ..Default::default()
                    };
                    let link = if id == front && post.kind == "page" {
                        format!("{}/", c.base)
                    } else {
                        post.link(c)?
                    };
                    (
                        link,
                        format!("<lastmod>{}Z</lastmod>", xml(&iso(&post.modified))),
                    )
                }
                Self::Taxonomies(tax) => (
                    format!(
                        "{}{}",
                        c.base,
                        terms::term_path(c.db, &c.registry, tax, id, row.get(2)?, &slug)
                    ),
                    String::new(),
                ),
                Self::Users => (permalink::archive_url(c, "author", &slug), String::new()),
            };
            write!(out, "<url><loc>{}</loc>{lastmod}</url>", xml(&url)).unwrap();
            found = true;
            if out.len() > 50 * 1024 * 1024 {
                return Err(Fault::bad("Sitemap exceeds 50 MiB. Use the index."));
            }
        }
        if !found {
            return Err(Fault::not_found());
        }
        out.push_str("</urlset>");
        Ok(out)
    }
}

fn index(c: &Ctx) -> Result<String> {
    let mut text = format!(r#"{XML}<sitemapindex xmlns="{NS}">"#);
    let mut emitted = 0;
    let types = c.registry.public_types();
    let posts = types.iter().map(|k| Provider::Posts(k.as_str()));
    let taxes = ["category", "post_tag"]
        .into_iter()
        .chain(c.registry.taxonomies.keys().map(String::as_str))
        .map(Provider::Taxonomies);
    for provider in posts.chain(taxes).chain([Provider::Users]) {
        let total = provider.count(c)?;
        for page in 1..=(total + LIMIT - 1) / LIMIT {
            emitted += 1;
            if emitted > MAX_MAPS {
                return Err(Fault::bad("Sitemap index exceeds its size limit."));
            }
            write!(
                text,
                "<sitemap><loc>{}/wp-sitemap-{}-{page}.xml</loc></sitemap>",
                xml(&c.base),
                xml(&provider.key())
            )
            .unwrap();
        }
    }
    text.push_str("</sitemapindex>");
    Ok(text)
}

pub(super) fn route(c: &Ctx, r: &Http, path: &str) -> Result<Response> {
    if c.opt("blog_public", "1")? == "0" {
        return Err(Fault::not_found());
    }
    let tx = c.db.unchecked_transaction()?;
    let text = if path == "wp-sitemap.xml" || path.is_empty() && r.q.text("sitemap", "") == "index"
    {
        index(c)?
    } else if path == "sitemap.xml" {
        // Early Rust builds exposed a flat list here. Never silently truncate.
        if Provider::Flat.count(c)? > 50_000 {
            index(c)?
        } else {
            Provider::Flat.page(c, 1)?
        }
    } else {
        let (key, page) = if path.is_empty() {
            let group = r.q.text("sitemap", "");
            let subtype = r.q.text("sitemap-subtype", "");
            let key = if subtype.is_empty() {
                group.to_owned()
            } else {
                format!("{group}-{subtype}")
            };
            (key, r.q.number("paged", 1)?)
        } else {
            let file = path
                .strip_prefix("wp-sitemap-")
                .and_then(|p| p.strip_suffix(".xml"))
                .ok_or_else(Fault::not_found)?;
            let (key, num) = file.rsplit_once('-').ok_or_else(Fault::not_found)?;
            (
                key.to_owned(),
                positive(num).map_err(|_| Fault::not_found())?,
            )
        };
        if !(1..=MAX_MAPS).contains(&page) {
            return Err(Fault::not_found());
        }
        Provider::find(c, &key)?.page(c, page)?
    };
    tx.commit()?;
    super::xml::respond(r, "application/xml; charset=utf-8", text)
}
