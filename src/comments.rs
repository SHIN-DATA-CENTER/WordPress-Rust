use crate::{
    auth::Role,
    data::{Data, Page, email, esc, iso, link, positive},
    db,
    error::{Fault, Result},
    posts,
    query::{self, Filter},
    users,
    web::{Ctx, Http, created, ok, paged, redirect},
};
use axum::response::Response;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

const FIELDS: &str = "c.comment_ID,c.comment_post_ID,c.comment_parent,c.comment_author,c.comment_author_email,c.comment_author_url,c.comment_date,c.comment_content,c.comment_approved,coalesce(c.user_id,0)";
const FROM: &str = "wp_comments c JOIN wp_posts p ON p.ID=c.comment_post_ID";
pub struct Comment {
    pub id: i64,
    pub post: i64,
    pub parent: i64,
    pub name: String,
    pub email: String,
    pub url: String,
    pub date: String,
    pub content: String,
    pub status: String,
    pub user: i64,
}
impl Comment {
    fn row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            post: r.get(1)?,
            parent: r.get(2)?,
            name: r.get(3)?,
            email: r.get(4)?,
            url: r.get(5)?,
            date: r.get(6)?,
            content: r.get(7)?,
            status: r.get(8)?,
            user: r.get(9)?,
        })
    }
    fn json(&self, c: &Ctx, edit: bool) -> Result<Value> {
        let mut v = json!({"id":self.id,"post":self.post,"parent":self.parent,"author":self.user,"author_name":self.name,"author_url":self.url,"date":c.clock.zone.local_iso(&self.date)?,"date_gmt":iso(&self.date),
            "content":{"rendered":posts::render(&self.content)},"link":format!("{}/?p={}#comment-{}",c.base,self.post,self.id),"status":self.status,"type":"comment","meta":{},
            "_links":{"self":[{"href":format!("{}/wp-json/wp/v2/comments/{}",c.base,self.id)}]}});
        if edit {
            v["author_email"] = json!(self.email);
            v["content"]["raw"] = json!(self.content)
        }
        Ok(v)
    }
}
fn get(db: &Connection, id: i64) -> Result<Comment> {
    db.query_row(
        &format!("SELECT {FIELDS} FROM {FROM} WHERE c.comment_ID=?"),
        [id],
        Comment::row,
    )
    .optional()?
    .ok_or_else(Fault::not_found)
}
pub fn listing(c: &Ctx, q: &Data) -> Result<(i64, Vec<Comment>)> {
    let mut f = Filter::default();
    f.ids(q, "c.comment_ID")?;
    for (k, condition) in [
        ("after", "c.comment_date>?"),
        ("before", "c.comment_date<?"),
    ] {
        if q.has(k) {
            f.one(condition, c.clock.zone.to_utc(q.text(k, ""))?)
        }
    }
    f.any("c.comment_post_ID IN ({})", q.ids("post")?);
    f.any("c.user_id IN ({})", q.ids("author")?);
    if q.has("parent") {
        f.one("c.comment_parent=?", q.number("parent", 0)?)
    }
    f.search(
        q.text("search", ""),
        &["c.comment_author", "c.comment_content"],
    )?;
    if !c.at_least(Role::Editor) {
        f.one(
            "(p.ID=? OR NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID))",
            c.post_access.unwrap_or(0),
        );
    }
    let status = q.text("status", "approve");
    if !matches!(status, "approve" | "approved") || q.text("context", "view") == "edit" {
        c.require(Role::Editor)?;
    }
    if !c.at_least(Role::Editor) || matches!(status, "approve" | "approved") {
        f.clause("c.comment_approved='approved' AND p.post_status='publish'");
        f.any("p.post_type IN ({})", c.registry.public_types())
    } else if status != "all" {
        f.one("c.comment_approved=?", status.to_owned())
    }
    let dir = query::direction(q, "desc")?;
    f.page(
        c.db,
        FIELDS,
        FROM,
        &format!("c.comment_date {dir},c.comment_ID {dir}"),
        Page::new(q)?,
        Comment::row,
    )
}
fn status(s: &str) -> Result<&'static str> {
    Ok(match s {
        "approve" | "approved" => "approved",
        "hold" | "unapproved" => "hold",
        "trash" => "trash",
        "spam" => "spam",
        _ => return Err(Fault::bad("Invalid comment status.")),
    })
}
pub(crate) fn embedded_replies(c: &Ctx, id: i64) -> Result<Vec<Value>> {
    let mut query = Data::default();
    query.set("post", id);
    query.set("per_page", 10);
    let (_, comments) = listing(c, &query)?;
    comments
        .into_iter()
        .map(|item| Ok(crate::rest::embedded("comment", item.json(c, false)?)))
        .collect()
}
pub fn create(c: &Ctx, d: &Data) -> Result<Comment> {
    let post = posts::by_id(c.db, d.number("post", 0)?)?;
    if !c.registry.public(&post.kind)
        || post.status != "publish"
        || post.comments != "open"
        || !post.unlocked(c)
    {
        return Err(Fault::denied());
    }
    let parent = d.number("parent", 0)?;
    if parent != 0 {
        let p = get(c.db, parent)?;
        if p.post != post.id || p.status != "approved" {
            return Err(Fault::bad("Invalid parent comment."));
        }
    }
    let content = d.required("content", 65535)?;
    let (name, mail, url, id) = if let Some(a) = &c.user {
        let author = users::get(c.db, a.id)?;
        (author.name, author.email, author.url, Some(a.id))
    } else {
        let name = d.required("author_name", 120)?;
        let mail = d.required("author_email", 254)?;
        if !email(mail) {
            return Err(Fault::bad("Invalid email."));
        }
        (
            name.into(),
            mail.into(),
            link(d.text("author_url", ""))?.to_owned(),
            None,
        )
    };
    let approved = if c.at_least(Role::Editor) {
        status(d.text("status", "approved"))?
    } else if c.opt("comment_moderation", "1")? == "1" {
        "hold"
    } else {
        "approved"
    };
    if !c.at_least(Role::Editor)&&c.db.query_row("SELECT EXISTS(SELECT 1 FROM wp_comments WHERE comment_author_email=? AND comment_date>=datetime('now','-15 seconds'))",[&mail],|row|row.get::<_,bool>(0))?{return Err(Fault::busy())}
    let stamp = if d.has("date") || d.has("date_gmt") {
        c.require(Role::Editor)?;
        c.clock.zone.requested(d)?
    } else {
        None
    };
    c.db.execute("INSERT INTO wp_comments(comment_post_ID,comment_parent,comment_author,comment_author_email,comment_author_url,comment_content,comment_approved,user_id,comment_date) VALUES(?,?,?,?,?,?,?,?,coalesce(?,CURRENT_TIMESTAMP))",params![post.id,parent,name,mail,url,content,approved,id,stamp])?;
    get(c.db, c.db.last_insert_rowid())
}
pub fn submit_form(c: &Ctx, r: &Http) -> Result<Response> {
    let mut d = Data::default();
    d.set("post", r.body.number("comment_post_ID", 0)?);
    d.set("parent", r.body.number("comment_parent", 0)?);
    for (src, dest) in [
        ("comment", "content"),
        ("author", "author_name"),
        ("email", "author_email"),
        ("url", "author_url"),
    ] {
        d.set(dest, r.body.text(src, ""))
    }
    let comment = db::atomic(c.db, || create(c, &d))?;
    redirect(&format!(
        "{}/?p={}#comment-{}",
        c.prefix, comment.post, comment.id
    ))
}
pub fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    if parts.len() > 1 {
        return Err(Fault::not_found());
    }
    let id = parts.first().map(|s| positive(s)).transpose()?;
    let edit = r.q.only("context", &["view", "edit", "embed"], "view")? == "edit";
    if r.read() {
        if edit {
            c.require(Role::Editor)?;
        }
        if let Some(id) = id {
            let item = get(c.db, id)?;
            let post = posts::by_id(c.db, item.post)?;
            if !c.at_least(Role::Editor)
                && (!post.unlocked(c)
                    || item.status != "approved"
                    || post.status != "publish"
                    || !c.registry.public(&post.kind))
            {
                return Err(Fault::not_found());
            }
            return Ok(ok(r.q.project(crate::rest::contextual(
                &r.q,
                "comment",
                item.json(c, edit)?,
            ))?));
        }
        let (total, list) = listing(c, &r.q)?;
        return paged(
            &r.q,
            Page::new(&r.q)?,
            total,
            list.iter()
                .map(|x| Ok(crate::rest::contextual(&r.q, "comment", x.json(c, edit)?)))
                .collect::<Result<Vec<_>>>()?,
        );
    }
    db::atomic(c.db, || {
        if let Some(id) = id {
            c.require(Role::Editor)?;
            let prior = get(c.db, id)?;
            if r.is_delete() && r.q.flag("force", false)? {
                c.db.execute(
                    "UPDATE wp_comments SET comment_parent=? WHERE comment_parent=?",
                    params![prior.parent, id],
                )?;
                c.db.execute("DELETE FROM wp_comments WHERE comment_ID=?", [id])?;
                return Ok(ok(json!({"deleted":true,"previous":prior.json(c,true)?})));
            }
            let next = if r.is_delete() {
                "trash"
            } else {
                status(r.body.text("status", &prior.status))?
            };
            let text = r.body.text("content", &prior.content);
            if text.trim().is_empty() || text.len() > 65535 {
                return Err(Fault::bad("Invalid comment."));
            }
            c.db.execute(
                "UPDATE wp_comments SET comment_approved=?,comment_content=?,comment_date=coalesce(?,comment_date) WHERE comment_ID=?",
                params![next, text, c.clock.zone.requested(&r.body)?, id],
            )?;
            Ok(ok(get(c.db, id)?.json(c, true)?))
        } else {
            if r.is_delete() {
                return Err(Fault::not_found());
            }
            c.actor()?;
            Ok(created(
                create(c, &r.body)?.json(c, c.at_least(Role::Editor))?,
            ))
        }
    })
}
pub fn public_html(c: &Ctx, p: &posts::Post) -> Result<String> {
    let mut q = Data::default();
    q.set("post", p.id);
    q.set("order", "asc");
    q.set("per_page", 100);
    let (_, comments) = listing(c, &q)?;
    let mut out = String::new();
    if !comments.is_empty() {
        out.push_str("<section class=\"comments\"><h2>Comments</h2>")
    }
    for comment in &comments {
        out.push_str(&format!(
            "<article id=\"comment-{}\"><strong>{}</strong> <time>{}</time>{}</article>",
            comment.id,
            esc(&comment.name),
            esc(&c.clock.datetime(&comment.date)?),
            posts::render(&comment.content)
        ))
    }
    if !comments.is_empty() {
        out.push_str("</section>")
    }
    if p.comments == "open" {
        let identity = if let Some(a) = &c.user {
            format!(
                "<input type=hidden name=_wpnonce value=\"{}\">",
                esc(&a.nonce)
            )
        } else {
            "<label>Name<input name=author required maxlength=120></label><label>Email (not published)<input name=email type=email required></label>".to_owned()
        };
        out.push_str(&format!("<section class=\"reply\"><h2>Leave a reply</h2><form method=post action=\"{}/wp-comments-post.php\"><input type=hidden name=comment_post_ID value=\"{}\">{}<label>Comment<textarea rows=4 name=comment required></textarea></label><p>Comments may be held for moderation.</p><button>Post comment</button></form></section>",c.prefix,p.id,identity))
    }
    Ok(out)
}
