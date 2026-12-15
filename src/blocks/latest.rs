//! Recent article and discussion lists, bounded by the same render
//! budget as the containing post. No remote avatar lookups.
mod text;
use super::{Ctx, Fault, Post, Renderer, Result, Value, author, number, posts, query_loop, yes};
use crate::{
    data::{esc, link},
    permalink,
};
use chrono::SecondsFormat;
use rusqlite::{OptionalExtension, params};
use std::fmt::Write as _;

fn literal(value: &str) -> String {
    esc(value).replace('[', "&#91;").replace(']', "&#93;")
}

fn title(text: &str, ja: bool) -> String {
    if text.trim().is_empty() {
        if ja {
            "(タイトルなし)"
        } else {
            "(no title)"
        }
        .into()
    } else {
        literal(text)
    }
}

fn date(c: &Ctx, raw: &str, class: &str) -> Result<String> {
    let local = c
        .clock
        .zone
        .local(raw)?
        .to_rfc3339_opts(SecondsFormat::Secs, false);
    let formatted = literal(&c.clock.date(raw)?);
    Ok(format!(
        r#"<time class="{class}" datetime="{local}">{formatted}</time>"#
    ))
}

fn classes(a: &Value) -> String {
    let mut classes = String::from("wp-block-latest-posts wp-block-latest-posts__list");
    let layout = &a["layout"];
    let grid = layout["type"].as_str().or_else(|| a["postLayout"].as_str()) == Some("grid");
    if grid {
        let columns = number(&layout["columnCount"], number(&a["columns"], 3)).clamp(1, 6);
        write!(classes, " is-grid columns-{columns}").unwrap();
    }
    if yes(&a["displayPostDate"]) {
        classes.push_str(" has-dates");
    }
    if yes(&a["displayAuthor"]) {
        classes.push_str(" has-author");
    }
    classes
}

fn summary(c: &Ctx, p: &Post, a: &Value, title: &str, href: &str) -> String {
    let ja = c.clock.japanese;
    let (text, more) = if p.excerpt.trim().is_empty() {
        let len = number(&a["excerptLength"], 55).clamp(1, 500) as usize;
        text::excerpt(posts::sections::teaser(&p.content), len, ja)
    } else {
        // As in core, an explicit excerpt is not trimmed by excerptLength.
        text::excerpt(&p.excerpt, 2048, ja)
    };
    let label = if ja { "続きを読む" } else { "Read more" };
    let more = if more {
        format!(
            r#"… <a class="wp-block-latest-posts__read-more" href="{href}" aria-label="{label}: {title}">{label}</a>"#
        )
    } else {
        String::new()
    };
    format!(
        r#"<div class="wp-block-latest-posts__post-excerpt">{}{more}</div>"#,
        literal(&text)
    )
}

impl Renderer<'_, '_> {
    fn spend_recent(&mut self) -> Result<()> {
        self.operations = self
            .operations
            .checked_sub(1)
            .ok_or_else(|| Fault::bad("Block work limit reached."))?;
        Ok(())
    }
    pub(super) fn latest_posts(&mut self, a: &Value, depth: usize) -> Result<()> {
        let c = self.c;
        let ja = c.clock.japanese;
        self.add(&format!(r#"<ul class="{}">"#, classes(a)))?;
        let items = query_loop::latest(c, "post", a, 5)?;
        for post in items {
            self.spend_recent()?;
            let href = literal(&post.link(c)?);
            let title = title(&post.title, ja);
            self.add("<li>")?;
            self.add(&featured(c, &post, a, &title, &href)?)?;
            self.add(&format!(
                r#"<a class="wp-block-latest-posts__post-title" href="{href}">{title}</a>"#
            ))?;
            if yes(&a["displayAuthor"]) {
                let author: Option<String> =
                    c.db.query_row(
                        "SELECT substr(display_name,1,250) FROM wp_users WHERE ID=?",
                        [post.author],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(name) = author.filter(|s| !s.trim().is_empty()) {
                    let prefix = if ja { "投稿者: " } else { "by " };
                    self.add(&format!(
                        r#"<div class="wp-block-latest-posts__post-author">{prefix}{}</div>"#,
                        literal(&name)
                    ))?;
                }
            }
            if yes(&a["displayPostDate"]) {
                self.add(&date(c, &post.date, "wp-block-latest-posts__post-date")?)?;
            }
            if yes(&a["displayPostContent"]) {
                match a["displayPostContentRadio"].as_str().unwrap_or("excerpt") {
                    "full_post" if !self.inside_row && !self.refs.contains(&post.id) => {
                        self.add(r#"<div class="wp-block-latest-posts__post-full-content">"#)?;
                        self.nested(post.id, &post.kind, &post, depth, None)?;
                        self.add("</div>")?;
                    }
                    "excerpt" => self.add(&summary(c, &post, a, &title, &href))?,
                    _ => {}
                }
            }
            self.add("</li>")?;
        }
        self.add("</ul>")
    }
}

fn featured(c: &Ctx, p: &Post, a: &Value, title: &str, href: &str) -> Result<String> {
    if p.featured <= 0 || !yes(&a["displayFeaturedImage"]) {
        return Ok(String::new());
    }
    let size = a["featuredImageSizeSlug"]
        .as_str()
        .filter(|value| matches!(*value, "full" | "medium" | "medium_large" | "large"))
        .unwrap_or("thumbnail");
    let row=c.db.query_row(
        "SELECT coalesce(s.filename,m.filename),substr(m.alt_text,1,2048),
         coalesce(s.width,m.width),coalesce(s.height,m.height)
         FROM media m JOIN wp_posts p ON p.ID=m.attachment
         LEFT JOIN media_sizes s ON s.attachment=m.attachment AND s.size=?2
         WHERE m.attachment=?1 AND m.width>0 AND m.height>0 AND p.post_type='attachment'
         AND p.post_status='inherit' AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)",
        params![p.featured,size],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))
    ).optional()?;
    let Some((file, alt, width, height)) = row else {
        return Ok(String::new());
    };
    if width <= 0 || height <= 0 {
        return Ok(String::new());
    }
    let width_max = number(&a["featuredImageSizeWidth"], width).clamp(1, width);
    let height_max = number(&a["featuredImageSizeHeight"], height).clamp(1, height);
    let ratio = (width_max as f64 / width as f64).min(height_max as f64 / height as f64);
    let width = (width as f64 * ratio).round().max(1.0) as i64;
    let height = (height as f64 * ratio).round().max(1.0) as i64;
    let align = match a["featuredImageAlign"].as_str() {
        Some("left") => " alignleft",
        Some("right") => " alignright",
        Some("center") => " aligncenter",
        _ => "",
    };
    let mut image = format!(
        r#"<img loading="lazy" src="{}/wp-content/uploads/{}" alt="{}" width="{width}" height="{height}">"#,
        c.prefix,
        literal(&file),
        literal(&alt)
    );
    if yes(&a["addLinkToFeaturedImage"]) {
        image = format!(r#"<a href="{href}" aria-label="{title}">{image}</a>"#);
    }
    Ok(format!(
        r#"<div class="wp-block-latest-posts__featured-image{align}">{image}</div>"#
    ))
}

#[derive(Clone, Copy, PartialEq)]
enum CommentText {
    None,
    Excerpt,
    Full,
}
impl CommentText {
    fn from_attributes(a: &Value) -> Self {
        if !a["displayExcerpt"].is_null() {
            return if yes(&a["displayExcerpt"]) {
                Self::Excerpt
            } else {
                Self::None
            };
        }
        match a["displayContent"].as_str() {
            Some("none") => Self::None,
            Some("full") => Self::Full,
            _ => Self::Excerpt,
        }
    }
}

fn comment_author(c: &Ctx, name: &str, url: &str, id: i64) -> Result<String> {
    let href = if !url.is_empty() && link(url).is_ok() {
        Some(url.to_owned())
    } else if id > 0 && author::public_byline(c, id)? {
        let slug: Option<String> =
            c.db.query_row("SELECT user_nicename FROM wp_users WHERE ID=?", [id], |r| {
                r.get(0)
            })
            .optional()?;
        slug.map(|slug| permalink::archive_url(c, "author", &slug))
    } else {
        None
    };
    let name = literal(name);
    Ok(match href {
        Some(href) => format!(
            r#"<a class="wp-block-latest-comments__comment-author" href="{}">{name}</a>"#,
            literal(&href)
        ),
        None => format!(r#"<span class="wp-block-latest-comments__comment-author">{name}</span>"#),
    })
}

impl Renderer<'_, '_> {
    pub(super) fn latest_comments(&mut self, a: &Value) -> Result<()> {
        let c = self.c;
        let ja = c.clock.japanese;
        let avatar = a["displayAvatar"].is_null() || yes(&a["displayAvatar"]);
        let show_date = a["displayDate"].is_null() || yes(&a["displayDate"]);
        let content = CommentText::from_attributes(a);
        let mut classes = String::from("wp-block-latest-comments");
        if avatar {
            classes.push_str(" has-avatars");
        }
        if show_date {
            classes.push_str(" has-dates");
        }
        if content != CommentText::None {
            classes.push_str(" has-excerpts");
        }
        let count = number(&a["commentsToShow"], 5).clamp(1, 100);
        let max = match content {
            CommentText::Full => 65535,
            CommentText::Excerpt => 4096,
            CommentText::None => 0,
        };
        let types = c.registry.public_types();
        let placeholders = vec!["?"; types.len()].join(",");
        // Do not load email, hidden comments, unregistered content types
        // or full parent article bodies for this view.
        let mut stmt=c.db.prepare(&format!(
            "SELECT d.comment_ID,substr(d.comment_author,1,250),substr(d.comment_author_url,1,2048),
             coalesce(d.user_id,0),d.comment_date,substr(d.comment_content,1,{max}),
             p.ID,p.post_type,p.post_author,p.post_date,p.post_name,substr(p.post_title,1,1024),p.post_parent
             FROM {} d JOIN wp_posts p ON d.comment_post_ID=p.ID
             WHERE d.comment_approved='approved' AND p.post_status='publish' AND p.post_type IN ({placeholders})
             AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)
             ORDER BY d.comment_date DESC,d.comment_ID DESC LIMIT {count}",
            crate::comments::DISCUSSION
        ))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(types.iter()))?;
        let mut shown = false;
        while let Some(row) = rows.next()? {
            self.spend_recent()?;
            if !shown {
                self.add(&format!(r#"<ol class="{classes}">"#))?;
                shown = true;
            }
            let entry = Post {
                id: row.get(6)?,
                kind: row.get(7)?,
                status: "publish".to_owned(),
                author: row.get(8)?,
                date: row.get(9)?,
                slug: row.get(10)?,
                title: row.get(11)?,
                parent: row.get(12)?,
                ..Post::default()
            };
            let commenter: String = row.get(1)?;
            let name = if commenter.trim().is_empty() {
                if ja { "匿名" } else { "Anonymous" }
            } else {
                commenter.trim()
            };
            let author = comment_author(c, name, &row.get::<_, String>(2)?, row.get(3)?)?;
            let target = literal(&format!(
                "{}#comment-{}",
                entry.link(c)?,
                row.get::<_, i64>(0)?
            ));
            let page = format!(
                r#"<a class="wp-block-latest-comments__comment-link" href="{target}">{}</a>"#,
                title(&entry.title, ja)
            );
            self.add(r#"<li class="wp-block-latest-comments__comment">"#)?;
            if avatar {
                self.add(&format!(r#"<span class="wp-block-latest-comments__comment-avatar wp-block-avatar__image is-size-48" aria-hidden="true">{}</span>"#,literal(&author::initials(name))))?;
            }
            self.add(r#"<article><footer class="wp-block-latest-comments__comment-meta">"#)?;
            if ja {
                self.add(&format!("{page} への {author} のコメント"))?;
            } else {
                self.add(&format!("{author} on {page}"))?;
            }
            if show_date {
                self.add(&date(
                    c,
                    &row.get::<_, String>(4)?,
                    "wp-block-latest-comments__comment-date",
                )?)?;
            }
            self.add("</footer>")?;
            if content != CommentText::None {
                let raw: String = row.get(5)?;
                let body = if content == CommentText::Full {
                    // Comments never enter the article shortcode interpreter.
                    posts::render(&raw)
                        .replace('[', "&#91;")
                        .replace(']', "&#93;")
                } else {
                    let (part, more) = text::excerpt(&raw, 20, ja);
                    format!("<p>{}{}</p>", literal(&part), if more { "…" } else { "" })
                };
                self.add(&format!(
                    r#"<div class="wp-block-latest-comments__comment-excerpt">{body}</div>"#
                ))?;
            }
            self.add("</article></li>")?;
        }
        if !shown {
            let empty = if ja {
                "表示するコメントはありません。"
            } else {
                "No comments to show."
            };
            return self.add(&format!(
                r#"<div class="{classes} no-comments">{empty}</div>"#
            ));
        }
        self.add("</ol>")
    }
}
