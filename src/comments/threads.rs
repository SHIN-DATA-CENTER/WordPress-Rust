//! The public form works without scripts. A page of approved rows is kept in
//! memory; up to ten same-post ancestors per row determine reply eligibility.
mod pages;
use super::{Comment, DISCUSSION};
use crate::{
    data::{Data, esc, iso},
    error::{Fault, Result},
    posts::{self, Post},
    web::{Ctx, redirect},
};
use axum::response::Response;
use pages::Pages;
use rusqlite::params;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

// The lower of the visible ancestry and the site's limit. A non-public parent
// terminates the chain without revealing its identity. Even cycles from old
// imports terminate at the limit and cannot become reply targets.
fn depth() -> String {
    format!(
        "WITH RECURSIVE ancestors(parent,depth) AS (
    SELECT c.comment_parent,1
    UNION ALL
    SELECT a.comment_parent,ancestors.depth+1 FROM ancestors
    JOIN {DISCUSSION} a ON a.comment_ID=ancestors.parent
    WHERE ancestors.depth < ?2 AND ancestors.parent>0
      AND a.comment_post_ID=?1 AND a.comment_approved='approved'
) SELECT max(depth) FROM ancestors"
    )
}

fn max_depth(c: &Ctx) -> Result<usize> {
    if c.opt("thread_comments", "1")? != "1" {
        return Ok(1);
    }
    Ok(c.opt("thread_comments_depth", "5")?
        .parse::<usize>()
        .unwrap_or(5)
        .clamp(2, 10))
}

pub(super) fn can_reply(c: &Ctx, post: i64, parent: i64) -> Result<bool> {
    if parent <= 0 {
        return Ok(false);
    }
    Ok(c.db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM {DISCUSSION} c WHERE c.comment_ID=?3
            AND c.comment_post_ID=?1 AND c.comment_approved='approved' AND ({})<?2)",
            depth()
        ),
        params![post, max_depth(c)?, parent],
        |r| r.get(0),
    )?)
}

fn page_of(c: &Ctx, post: i64, id: i64, size: i64) -> Result<i64> {
    Ok(c.db.query_row(
        &format!(
            "SELECT 1+count(*)/?3 FROM {DISCUSSION} WHERE comment_post_ID=?1
         AND comment_approved='approved' AND (comment_date,comment_ID) <
         (SELECT comment_date,comment_ID FROM {DISCUSSION}
          WHERE comment_ID=?2 AND comment_post_ID=?1 AND comment_approved='approved')"
        ),
        params![post, id, size],
        |r| r.get(0),
    )?)
}

// Only add locally generated keys to a canonical URL. This also keeps ?p=,
// ?page_id=, encoded slugs and subsite prefixes intact.
fn with_arg(url: &str, arg: &str) -> String {
    let join = if url.contains('?') { '&' } else { '?' };
    format!("{url}{join}{arg}")
}

pub(crate) fn permalink(c: &Ctx, post: &Post, id: i64) -> Result<String> {
    let pages = Pages::load(c, post.id, max_depth(c)?)?;
    let page = pages.for_comment(c, id)?;
    Ok(format!("{}#comment-{id}", pages.url(&post.link(c)?, page)))
}
pub(super) fn submitted(c: &Ctx, item: &Comment) -> Result<Response> {
    let page = posts::link_preview(c.db, item.post)?;
    if item.status != "approved" {
        // Do not put a guest's email, moderation token or pending ID in URLs.
        return redirect(&format!(
            "{}#respond",
            with_arg(&page.link(c)?, "comment_pending=1")
        ));
    }
    redirect(&permalink(c, &page, item.id)?)
}

struct Entry {
    id: i64,
    parent: i64,
    name: String,
    date: String,
    body: String,
    depth: usize,
}

fn approved(
    c: &Ctx,
    post: i64,
    limit: usize,
    count: i64,
    offset: i64,
    ids: &[i64],
) -> Result<Vec<Entry>> {
    let mut args = vec![post, limit as i64, count, offset];
    let scope = if ids.is_empty() {
        String::new()
    } else {
        args.extend_from_slice(ids);
        let slots = (5..5 + ids.len())
            .map(|n| format!("?{n}"))
            .collect::<Vec<_>>()
            .join(",");
        format!(" AND c.comment_ID IN ({slots})")
    };
    let mut stmt = c.db.prepare(&format!(
        "SELECT c.comment_ID,c.comment_parent,c.comment_author,c.comment_date,c.comment_content,({})
         FROM {DISCUSSION} c WHERE c.comment_post_ID=?1 AND c.comment_approved='approved'{scope}
         ORDER BY c.comment_date,c.comment_ID LIMIT ?3 OFFSET ?4",depth()
    ))?;
    let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| {
        Ok(Entry {
            id: r.get(0)?,
            parent: r.get(1)?,
            name: r.get(2)?,
            date: r.get(3)?,
            body: r.get(4)?,
            depth: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// Date order is preserved among siblings. Orphans and cross-page children
// become top-level rows for this window, not references to hidden comments.
// Display deeper descendants inline at the last level (Walker_Comment).
fn ordered(rows: &[Entry], limit: usize, desc: bool) -> Vec<(&Entry, usize)> {
    let mut children = HashMap::<i64, Vec<usize>>::new();
    let listed = rows.iter().map(|r| r.id).collect::<HashSet<_>>();
    let mut stack = vec![];
    for (i, row) in rows.iter().enumerate().rev() {
        if limit == 1 || row.depth == 1 || !listed.contains(&row.parent) {
            stack.push((i, 1));
        } else {
            children.entry(row.parent).or_default().push(i);
        }
    }
    if desc {
        stack.reverse();
    }
    let mut seen = vec![false; rows.len()];
    let mut ordered = Vec::with_capacity(rows.len());
    // Include every approved row exactly once, even a component with no root.
    for seed in 0..=rows.len() {
        if seed > 0 && !seen[seed - 1] {
            stack.push((seed - 1, 1));
        }
        while let Some((i, level)) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let row = &rows[i];
            ordered.push((row, level));
            if let Some(list) = children.remove(&row.id) {
                stack.extend(list.into_iter().map(|j| (j, limit.min(level + 1))));
            }
        }
    }
    ordered
}

fn reply_label(name: &str, ja: bool) -> String {
    if ja {
        format!("{} さんに返信", esc(name))
    } else {
        format!("Reply to {}", esc(name))
    }
}

fn list(
    c: &Ctx,
    rows: &[Entry],
    limit: usize,
    open: bool,
    url: &str,
    out: &mut String,
) -> Result<()> {
    let ja = c.clock.japanese;
    let mut level = 0;
    let desc = c.opt("comment_order", "asc")? == "desc";
    for (row, depth) in ordered(rows, limit, desc) {
        if depth > level {
            out.push_str(if level == 0 {
                r#"<ol class="comment-list">"#
            } else {
                r#"<ol class="children">"#
            });
        } else {
            for _ in depth..level {
                out.push_str("</li></ol>");
            }
            out.push_str("</li>");
        }
        level = depth;
        write!(out,r#"<li class="comment depth-{depth}"><article class="comment-body" id="comment-{}"><strong>{}</strong> <a href="{}#comment-{}"><time datetime="{}Z">{}</time></a>{}"#,
            row.id,esc(&row.name),esc(url),row.id,esc(&iso(&row.date)),esc(&c.clock.datetime(&row.date)?),crate::smilies::display(c,posts::render(&row.body))?).unwrap();
        if open && row.depth < limit {
            let reply = with_arg(url, &format!("replytocom={}", row.id));
            write!(out,r#"<a rel="nofollow" class="comment-reply-link" href="{}#respond" aria-label="{}">{}</a>"#,
                esc(&reply),reply_label(&row.name,ja),if ja{"返信"}else{"Reply"}).unwrap();
        }
        out.push_str("</article>");
    }
    for _ in 0..level {
        out.push_str("</li></ol>");
    }
    Ok(())
}

fn form(c: &Ctx, post: i64, target: Option<&Entry>, url: &str, pending: bool, out: &mut String) {
    let ja = c.clock.japanese;
    let tr = |en: &'static str, jp: &'static str| if ja { jp } else { en };
    out.push_str(r#"<section id="respond" class="reply"><h2 id="reply-title">"#);
    let mut parent = 0;
    if let Some(item) = target {
        parent = item.id;
        write!(out,r#"<a href="{}#comment-{parent}">{}</a></h2><a id="cancel-comment-reply-link" rel="nofollow" href="{}#respond">{}</a>"#,
            esc(url),reply_label(&item.name,ja),esc(url),tr("Cancel reply","返信をキャンセル")).unwrap();
    } else {
        write!(out, "{}</h2>", tr("Leave a reply", "コメントを残す")).unwrap();
        if pending {
            write!(
                out,
                r#"<p role="status">{}</p>"#,
                tr(
                    "Held comments appear after approval.",
                    "承認待ちのコメントは承認後に表示されます。"
                )
            )
            .unwrap();
        }
    }
    write!(out,r#"<form id="commentform" method="post" action="{}/wp-comments-post.php" aria-labelledby="reply-title"><input type="hidden" name="comment_post_ID" id="comment_post_ID" value="{post}"><input type="hidden" name="comment_parent" id="comment_parent" value="{parent}">"#,esc(&c.prefix)).unwrap();
    if let Some(actor) = &c.user {
        write!(
            out,
            r#"<input type="hidden" name="_wpnonce" value="{}">"#,
            esc(&actor.nonce)
        )
        .unwrap();
    } else {
        write!(out,r#"<label>{}<input name="author" autocomplete="name" required maxlength="120"></label><label>{}<input name="email" type="email" autocomplete="email" required maxlength="254"></label>"#,
            tr("Name","名前"),tr("Email (not published)","メールアドレス（非公開）")).unwrap();
    }
    write!(out,r#"<label>{}<textarea rows="4" name="comment" id="comment" required maxlength="65535"></textarea></label><p>{}</p><button type="submit">{}</button></form></section>"#,
        tr("Comment","コメント"),tr("Comments may be held for moderation.","コメントは承認待ちになる場合があります。"),tr("Post comment","コメントを送信")).unwrap();
}

#[derive(Default)]
pub(crate) struct Discussion {
    pub(crate) rows: String,
    pub(crate) nav: String,
    pub(crate) form: String,
}
impl Discussion {
    pub(crate) fn native(self, c: &Ctx) -> String {
        if self.rows.is_empty() && self.form.is_empty() {
            return String::new();
        }
        let mut out = String::from(r#"<div id="comments">"#);
        if !self.rows.is_empty() {
            let label = if c.clock.japanese {
                "コメント"
            } else {
                "Comments"
            };
            write!(
                out,
                r#"<section class="comments"><h2>{label}</h2>{}{}</section>"#,
                self.rows, self.nav
            )
            .unwrap();
        }
        out.push_str(&self.form);
        out.push_str("</div>");
        out
    }
}
pub fn requested_html(c: &Ctx, p: &Post, q: &Data) -> Result<String> {
    Ok(discussion(c, p, q)?.native(c))
}
pub(crate) fn discussion(c: &Ctx, p: &Post, q: &Data) -> Result<Discussion> {
    if p.status != "publish" || !c.registry.public(&p.kind) || !p.unlocked(c) {
        return Ok(Discussion::default());
    }
    let open = super::is_open(c, p)?;
    let sign_in = open && super::policy::requires_login(c)?;
    let can_post = open && !sign_in;
    let limit = max_depth(c)?;
    let pages = Pages::load(c, p.id, limit)?;
    let id = q.number("replytocom", 0).unwrap_or(0);
    let page = if can_post && id > 0 && can_reply(c, p.id, id)? {
        pages.for_comment(c, id)?
    } else if !q.has("cpage") {
        pages.default_page(c)?
    } else {
        q.number("cpage", 1)?.max(1)
    };
    if page > 1_000_000 {
        return Err(Fault::not_found());
    }
    let (rows, more) = pages.entries(c, limit, page)?;
    if rows.is_empty() {
        if page != 1 {
            return Err(Fault::not_found());
        }
        if !open {
            return Ok(Discussion::default());
        }
    }
    let base = p.link(c)?;
    let current = pages.url(&base, page);
    let ja = c.clock.japanese;
    let mut parts = Discussion::default();
    if !rows.is_empty() {
        list(c, &rows, limit, can_post, &current, &mut parts.rows)?;
        if page > 1 || more {
            write!(
                parts.nav,
                r#"<nav class="comment-navigation" aria-label="{}">"#,
                if ja {
                    "コメントのページ送り"
                } else {
                    "Comment navigation"
                }
            )
            .unwrap();
            if page > 1 {
                write!(
                    parts.nav,
                    r#"<a href="{}#comments">{}</a>"#,
                    esc(&pages.url(&base, page - 1)),
                    if ja {
                        "以前のコメント"
                    } else {
                        "Older comments"
                    }
                )
                .unwrap();
            }
            if more {
                write!(
                    parts.nav,
                    r#"<a href="{}#comments">{}</a>"#,
                    esc(&pages.url(&base, page + 1)),
                    if ja {
                        "新しいコメント"
                    } else {
                        "Newer comments"
                    }
                )
                .unwrap();
            }
            parts.nav.push_str("</nav>");
        }
    }
    if sign_in {
        let label = if ja {
            "コメントするにはログインしてください。"
        } else {
            "Log in to leave a comment."
        };
        write!(parts.form,r#"<p id="respond" class="must-log-in"><a href="{}/wp-login.php?wpr_return={}">{label}</a></p>"#,esc(&c.prefix),p.id).unwrap();
    } else if can_post {
        let target = rows.iter().find(|row| row.id == id && row.depth < limit);
        form(
            c,
            p.id,
            target,
            &current,
            q.text("comment_pending", "") == "1",
            &mut parts.form,
        );
    }
    Ok(parts)
}
