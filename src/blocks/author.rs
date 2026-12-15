//! Subset of WordPress 7.2 author fields and article navigation.
//! Names and biographies are plain text; no remote avatar service is contacted.
use super::{number, yes};
use crate::{comments, data::esc, error::Result, permalink, posts::Post, web::Ctx};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::fmt::Write as _;

fn literal(raw: &str) -> String {
    esc(raw).replace('[', "&#91;").replace(']', "&#93;")
}
fn align(a: &Value) -> &'static str {
    match a["textAlign"].as_str() {
        Some("left") => " has-text-align-left",
        Some("center") => " has-text-align-center",
        Some("right") => " has-text-align-right",
        _ => "",
    }
}
pub(super) fn public_byline(c: &Ctx, id: i64) -> Result<bool> {
    let mut stmt = c.db.prepare_cached(
        "SELECT DISTINCT post_type FROM wp_posts p
        WHERE p.post_author=? AND p.post_status='publish'
        AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)",
    )?;
    let mut rows = stmt.query([id])?;
    while let Some(row) = rows.next()? {
        if c.registry.public(&row.get::<_, String>(0)?) {
            return Ok(true);
        }
    }
    Ok(false)
}
pub(super) fn initials(name: &str) -> String {
    let mut words = name
        .split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()));
    let Some(first) = words.next() else {
        return "•".into();
    };
    let last = words.next_back();
    std::iter::once(first)
        .chain(last)
        .flat_map(char::to_uppercase)
        .take(2)
        .collect()
}
fn avatar(name: &str, url: &str, size: i64, linked: bool) -> String {
    let px = [24, 32, 40, 48, 64, 80, 96, 128, 160]
        .into_iter()
        .min_by_key(|n| i64::abs_diff(*n, size))
        .unwrap_or(48);
    let mark = format!(
        r#"<span class="wp-block-avatar__image is-size-{px}">{}</span>"#,
        literal(&initials(name))
    );
    if linked {
        format!(
            r#"<a class="wp-block-avatar__link" href="{url}" aria-label="{}">{mark}</a>"#,
            literal(name)
        )
    } else {
        mark
    }
}
pub(super) fn profile(c: &Ctx, p: &Post, k: &str, a: &Value) -> Result<String> {
    let requested = k == "avatar" && a.get("userId").is_some();
    let user = if requested {
        number(&a["userId"], 0)
    } else {
        p.author
    };
    if user <= 0 || requested && !public_byline(c, user)? {
        return Ok(String::new());
    }
    // Read only public fields. Never derive a fallback from a login or address.
    let Some((name,slug,description))=c.db.query_row(
        "SELECT substr(display_name,1,250),user_nicename,substr(description,1,16384) FROM wp_users WHERE ID=?",[user],
        |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))
    ).optional()? else{return Ok(String::new())};
    let url = esc(&permalink::archive_url(c, "author", &slug));
    let linked = yes(&a["isLink"]);
    let bio = literal(&description);
    let align = align(a);
    let body = match k {
        "avatar" => format!(
            r#"<div class="wp-block-avatar">{}</div>"#,
            avatar(&name, &url, number(&a["size"], 96), linked)
        ),
        "post-author-biography" => {
            if description.trim().is_empty() {
                return Ok(String::new());
            }
            format!(r#"<div class="wp-block-post-author-biography{align}">{bio}</div>"#)
        }
        "post-author-name" => {
            let label = literal(&name);
            let text = if linked {
                format!(r#"<a class="wp-block-post-author-name__link" href="{url}">{label}</a>"#)
            } else {
                label
            };
            format!(r#"<div class="wp-block-post-author-name{align}">{text}</div>"#)
        }
        _ => {
            let mut html = format!(r#"<div class="wp-block-post-author{align}">"#);
            if a.get("showAvatar").is_none_or(yes) {
                let mark = avatar(&name, &url, number(&a["avatarSize"], 48), false);
                write!(
                    html,
                    r#"<div class="wp-block-post-author__avatar">{mark}</div>"#
                )
                .unwrap();
            }
            html.push_str(r#"<div class="wp-block-post-author__content">"#);
            if let Some(v) = a["byline"].as_str().filter(|s| !s.is_empty()) {
                write!(
                    html,
                    r#"<p class="wp-block-post-author__byline">{}</p>"#,
                    literal(v)
                )
                .unwrap();
            }
            let name = literal(&name);
            let text = if linked {
                format!(r#"<a class="wp-block-post-author__link" href="{url}">{name}</a>"#)
            } else {
                name
            };
            write!(html, r#"<p class="wp-block-post-author__name">{text}</p>"#).unwrap();
            if yes(&a["showBio"]) && !bio.is_empty() {
                write!(html, r#"<p class="wp-block-post-author__bio">{bio}</p>"#).unwrap();
            }
            html.push_str("</div></div>");
            html
        }
    };
    Ok(body)
}

pub(super) fn adjacent(c: &Ctx, p: &Post, a: &Value) -> Result<String> {
    if p.id <= 0 || p.status != "publish" || p.protected || !c.registry.public(&p.kind) {
        return Ok(String::new());
    }
    let (dir, cmp, sort, default, arrow, chevron) = match a["type"].as_str().unwrap_or("next") {
        "previous" => (
            "previous",
            "<",
            "DESC",
            if c.clock.japanese {
                "前へ"
            } else {
                "Previous"
            },
            "←",
            "«",
        ),
        "next" => (
            "next",
            ">",
            "ASC",
            if c.clock.japanese { "次へ" } else { "Next" },
            "→",
            "»",
        ),
        _ => return Ok(String::new()),
    };
    let taxonomy = a["taxonomy"].as_str().unwrap_or("");
    if !(taxonomy.is_empty()
        || (p.kind == "post" && matches!(taxonomy, "category" | "post_tag"))
        || c.registry.taxes(&p.kind).any(|name| name == taxonomy))
    {
        return Ok(String::new());
    }
    // Comparison and order are fixed constants, fields from the block are
    // always parameters. Resolve equal publication dates by post ID.
    let sql=format!("SELECT q.ID,q.post_author,q.post_date,q.post_name,substr(q.post_title,1,4096),q.post_parent
        FROM wp_posts q WHERE q.post_type=?1 AND q.post_status='publish'
          AND (q.post_date,q.ID) {cmp} (?2,?3)
          AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=q.ID)
          AND (?4='' OR EXISTS(
              SELECT 1 FROM wp_term_relationships a
              JOIN wp_term_relationships b ON b.term_taxonomy_id=a.term_taxonomy_id
              JOIN wp_term_taxonomy t ON t.term_taxonomy_id=a.term_taxonomy_id
              WHERE a.object_id=?3 AND b.object_id=q.ID AND t.taxonomy=?4))
        ORDER BY q.post_date {sort},q.ID {sort} LIMIT 1");
    let Some(peer) =
        c.db.query_row(&sql, params![p.kind, p.date, p.id, taxonomy], |r| {
            Ok(Post {
                id: r.get(0)?,
                author: r.get(1)?,
                date: r.get(2)?,
                slug: r.get(3)?,
                title: r.get(4)?,
                parent: r.get(5)?,
                kind: p.kind.clone(),
                status: "publish".into(),
                ..Post::default()
            })
        })
        .optional()?
    else {
        return Ok(String::new());
    };
    let href = esc(&peer.link(c)?);
    let title = literal(if peer.title.is_empty() {
        &peer.slug
    } else {
        &peer.title
    });
    let custom = a["label"].as_str().filter(|s| !s.is_empty());
    let mut outside = String::new();
    let text = if yes(&a["showTitle"]) {
        if yes(&a["linkLabel"]) {
            let label = custom.map(literal).unwrap_or_else(|| format!("{default}:"));
            format!(
                r#"<span class="post-navigation-link__label">{label}</span> <span class="post-navigation-link__title">{title}</span>"#
            )
        } else {
            if let Some(v) = custom {
                outside = format!(
                    r#"<span class="post-navigation-link__label">{}</span> "#,
                    literal(v)
                )
            }
            title
        }
    } else {
        // Repeated tokens must not multiply arbitrarily large labels.
        literal(custom.unwrap_or(default)).replacen("%title", &title, 8)
    };
    let link = format!(r#"{outside}<a href="{href}">{text}</a>"#);
    let arrow = match a["arrow"].as_str() {
        Some("arrow") => arrow,
        Some("chevron") => chevron,
        _ => "",
    };
    let icon = if arrow.is_empty() {
        String::new()
    } else {
        format!(
            r#"<span class="wp-block-post-navigation-link__arrow-{dir}" aria-hidden="true">{arrow}</span>"#
        )
    };
    let parts = if dir == "next" {
        format!("{link}{icon}")
    } else {
        format!("{icon}{link}")
    };
    Ok(format!(
        r#"<div class="wp-block-post-navigation-link post-navigation-link-{dir}{}">{parts}</div>"#,
        align(a)
    ))
}
pub(super) fn comments_link(c: &Ctx, p: &Post, a: &Value) -> Result<String> {
    if p.comments != "open" || p.id <= 0 || p.protected || !c.registry.public(&p.kind) {
        return Ok(String::new());
    }
    let n = comments::approved_count(c.db, p.id)?;
    let label = match (c.clock.japanese, n) {
        (true, 0) => "コメントはありません".into(),
        (true, _) => format!("{n}件のコメント"),
        (false, 0) => "No comments".into(),
        (false, 1) => "1 comment".into(),
        _ => format!("{n} comments"),
    };
    let title = literal(&p.title);
    let aria = if c.clock.japanese {
        format!("{title}: {label}")
    } else {
        format!("{label} on {title}")
    };
    let anchor = if n == 0 { "respond" } else { "comments" };
    let url = esc(&p.link(c)?);
    Ok(format!(
        r#"<div class="wp-block-post-comments-link{}"><a href="{url}#{anchor}" aria-label="{aria}">{label}</a></div>"#,
        align(a)
    ))
}
