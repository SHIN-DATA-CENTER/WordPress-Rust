//! Opt-in, bounded alternatives to showing the selected article's stored
//! body. Only the selected custom page template can replace it; REST records,
//! feeds and exports continue to use the page's source. No template code runs.
use crate::{
    data::{Data, esc, iso},
    error::{Fault, Result},
    posts::{self, Post},
    web::Ctx,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Body {
    RecentPosts { count: u8 },
    Contributors {},
    MissingPage {},
}

impl Body {
    pub(super) fn validate(&self) -> Result<()> {
        if let Self::RecentPosts { count } = self
            && !(1..=20).contains(count)
        {
            return Err(Fault::bad("Choose between one and twenty recent posts."));
        }
        Ok(())
    }
    pub(super) fn render(&self, c: &Ctx, page: &Post) -> Result<String> {
        if page.kind != "page" || !page.unlocked(c) {
            return Err(Fault::denied());
        }
        let ja = c.clock.japanese;
        let preview = if page.status == "publish" {
            ""
        } else if ja {
            "<p class=\"badge\">非公開プレビュー</p>"
        } else {
            "<p class=\"badge\">Private preview</p>"
        };
        let title = esc(&page.title);
        let mut html = format!(r#"<article class="single">{preview}<h1>{title}</h1>"#);
        match self {
            Self::RecentPosts { count } => {
                let mut q = Data::default();
                q.set("per_page", *count);
                q.set("order", "desc");
                q.set("orderby", "date");
                let (_, items) = posts::listing_preview(c, "post", &q)?;
                html.push_str(r#"<ol class="wp-block-post-template wpr-recent-posts">"#);
                for post in items {
                    let title = if post.title.trim().is_empty() {
                        if ja { "（無題）" } else { "(no title)" }
                    } else {
                        &post.title
                    };
                    html.push_str(&format!(
                        r#"<li><time datetime="{}Z">{}</time><h2><a href="{}">{}</a></h2></li>"#,
                        esc(&iso(&post.date)),
                        esc(&c.clock.date(&post.date)?),
                        esc(&post.link(c)?),
                        esc(title)
                    ));
                }
                html.push_str("</ol>");
            }
            Self::Contributors {} => {
                // No avatars, email addresses or logins. Match users able to edit
                // posts and count only unprotected, published ordinary posts.
                let mut stmt=c.db.prepare(
                    "SELECT substr(u.display_name,1,200),u.user_nicename,substr(u.description,1,500),COUNT(*)
                     FROM wp_users u JOIN wp_posts p ON p.post_author=u.ID
                     WHERE u.role IN ('administrator','editor','author','contributor')
                     AND p.post_type='post' AND p.post_status='publish'
                     AND NOT EXISTS(SELECT 1 FROM post_passwords x WHERE x.post_id=p.ID)
                     GROUP BY u.ID ORDER BY COUNT(*) DESC,u.display_name COLLATE NOCASE,u.ID LIMIT 100")?;
                let mut rows = stmt.query([])?;
                html.push_str(r#"<div class="contributors">"#);
                while let Some(row) = rows.next()? {
                    let name: String = row.get(0)?;
                    let slug: String = row.get(1)?;
                    let description: String = row.get(2)?;
                    let count: i64 = row.get(3)?;
                    let label = if ja {
                        format!("投稿 {count} 件")
                    } else if count == 1 {
                        "1 article".into()
                    } else {
                        format!("{count} articles")
                    };
                    let url = format!("{}/author/{}/", c.base, slug);
                    html.push_str(&format!(r#"<section class="contributor"><h2>{}</h2><p>{}</p><a href="{}">{label}</a></section>"#,
                        esc(&name),esc(&description),esc(&url)));
                }
                html.push_str("</div>");
            }
            Self::MissingPage {} => {
                // Selecting the missing-page design on a real page does not change
                // its status code. Unmatched URLs still go through the 404 route.
                return Ok(format!("{preview}{}", crate::public::missing(c)?.1));
            }
        }
        html.push_str("</article>");
        Ok(html)
    }
}
