use crate::{
    auth::Role,
    data::{Data, Page, email, iso, link, positive},
    db,
    error::{Fault, Result},
    posts,
    query::{self, Filter},
    users,
    web::{Ctx, Http, created, ok, paged},
};
use axum::response::Response;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

pub(crate) mod moderation;
mod policy;
pub(crate) use policy::{MAX_DAYS, is_open};
mod threads;
pub use threads::requested_html;
pub(crate) use threads::{Discussion, discussion, permalink};

// Approval alone does not make editor notes, reactions, or plugin records
// (e.g. order notes) public. Leave them intact for round-trip migration.
pub(crate) const DISCUSSION: &str =
    "(SELECT * FROM wp_comments WHERE comment_type IN ('', 'comment', 'pingback', 'trackback'))";
pub(crate) fn approved_count(db: &Connection, post: i64) -> Result<i64> {
    Ok(db.query_row(
        &format!("SELECT count(*) FROM {DISCUSSION} WHERE comment_post_ID=? AND comment_approved='approved'"),
        [post],
        |r| r.get(0),
    )?)
}
const FIELDS: &str = "c.comment_ID,c.comment_post_ID,c.comment_parent,c.comment_author,c.comment_author_email,c.comment_author_url,c.comment_date,c.comment_content,c.comment_approved,coalesce(c.user_id,0),coalesce(nullif(c.comment_type,''),'comment'),coalesce(a.comment_ID,0)";
fn joined() -> String {
    format!(
        "{DISCUSSION} c JOIN wp_posts p ON p.ID=c.comment_post_ID
        LEFT JOIN {DISCUSSION} a ON a.comment_ID=c.comment_parent AND a.comment_ID<>c.comment_ID
        AND a.comment_post_ID=c.comment_post_ID AND a.comment_approved='approved'"
    )
}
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
    kind: String,
    public_parent: i64,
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
            kind: r.get(10)?,
            public_parent: r.get(11)?,
        })
    }
    fn json(&self, c: &Ctx, edit: bool) -> Result<Value> {
        self.representation(c, edit, &crate::rest::Selection::full(false))
    }
    fn representation(
        &self,
        c: &Ctx,
        edit: bool,
        select: &crate::rest::Selection,
    ) -> Result<Value> {
        use crate::rest::{Selection, embedded};
        let parent = if edit {
            self.parent
        } else {
            self.public_parent
        };
        let page = posts::link_preview(c.db, self.post)?;
        let api = format!("{}/wp-json/wp/v2", c.base);
        let root = format!("{api}/comments");
        let url = if self.status == "approved" {
            threads::permalink(c, &page, self.id)?
        } else {
            // No link to an unpublished comment's position.
            page.link(c)?
        };
        let mut value = json!({
            "id":self.id,"post":self.post,"parent":parent,
            "author":self.user,"author_name":self.name,"author_url":self.url,
            "date":c.clock.zone.local_iso(&self.date)?,"date_gmt":iso(&self.date),
            "content":{"rendered":crate::smilies::display(c,posts::render(&self.content))?},
            "link":url,"status":self.status,"type":self.kind,"meta":{},
            "_links":{"self":[{"href":format!("{root}/{}",self.id)}],"collection":[{"href":root}]}
        });
        if edit {
            value["version"] = json!(moderation::token(self));
            value["author_email"] = json!(self.email);
            value["content"]["raw"] = json!(self.content);
        }
        let public = page.status == "publish" && page.unlocked(c) && c.registry.public(&page.kind);
        if edit {
            value["can_reply"] = json!(
                public
                    && is_open(c, &page)?
                    && self.status == "approved"
                    && self.kind == "comment"
                    && threads::can_reply(c, self.post, self.id)?
            );
        }
        if public {
            let endpoint = posts::endpoint(&page.kind);
            value["_links"]["up"] = json!([{"href":format!("{api}/{endpoint}/{}",self.post),"post_type":page.kind,"embeddable":true}]);
            if select.relation("up") {
                value["_embedded"]["up"] =
                    json!([page.representation(c, false, &Selection::brief())?]);
            }
        }
        if self.user > 0 && users::public_byline(c, self.user)? {
            value["_links"]["author"] =
                json!([{"href":format!("{api}/users/{}",self.user),"embeddable":true}]);
            if select.relation("author") {
                let author = users::get(c.db, self.user)?;
                value["_embedded"]["author"] = json!([embedded("user", author.json(c, false)?)]);
            }
        }
        if public && self.public_parent > 0 {
            value["_links"]["in-reply-to"] =
                json!([{"href":format!("{root}/{}",self.public_parent),"embeddable":true}]);
            if select.relation("in-reply-to") {
                let parent = get(c.db, self.public_parent)?;
                value["_embedded"]["in-reply-to"] =
                    json!([embedded("comment", parent.json(c, false)?)]);
            }
        }
        if public && self.status=="approved" && c.db.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM {DISCUSSION} WHERE comment_parent=? AND comment_post_ID=? AND comment_approved='approved' AND comment_ID<>comment_parent)"),
            params![self.id,self.post],|r|r.get::<_,bool>(0)
        )?{
            // Keep high-fanout collections linked, never recursively materialized.
            value["_links"]["children"]=json!([{"href":format!("{root}?parent={}",self.id)}]);
        }
        Ok(value)
    }
}
fn get(db: &Connection, id: i64) -> Result<Comment> {
    db.query_row(
        &format!("SELECT {FIELDS} FROM {} WHERE c.comment_ID=?", joined()),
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
    let edit = q.text("context", "view") == "edit";
    let parent = if edit {
        "c.comment_parent"
    } else {
        "coalesce(a.comment_ID,0)"
    };
    for (param, op) in [("parent", "IN"), ("parent_exclude", "NOT IN")] {
        let values = q
            .list(param)?
            .iter()
            .map(|raw| {
                raw.parse::<i64>()
                    .ok()
                    .filter(|id| *id >= 0)
                    .ok_or_else(|| Fault::bad("Expected a list of nonnegative parent IDs."))
            })
            .collect::<Result<Vec<_>>>()?;
        f.any(&format!("{parent} {op} ({{}})"), values);
    }
    let authors = q.ids("author")?;
    let exclude = q.ids("author_exclude")?;
    if !authors.is_empty() || !exclude.is_empty() {
        c.require(Role::Contributor)?;
    }
    f.any("coalesce(c.user_id,0) IN ({})", authors);
    f.any("coalesce(c.user_id,0) NOT IN ({})", exclude);
    if q.has("author_email") {
        c.require(Role::Editor)?;
        let address = q.text("author_email", "").trim();
        if !email(address) {
            return Err(Fault::bad("Invalid author email."));
        }
        f.one(
            "c.comment_author_email=? COLLATE NOCASE",
            address.to_owned(),
        );
    }
    if q.has("type") {
        match q.text("type", "") {
            "comment" => f.clause("c.comment_type IN ('', 'comment')"),
            "pingback" | "trackback" => {
                c.require(Role::Contributor)?;
                f.one("c.comment_type=?", q.text("type", "").to_owned());
            }
            _ => return Err(Fault::bad("Unsupported discussion type.")),
        }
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
    let requested = q.list("status")?;
    let all = requested.iter().any(|v| v == "all");
    if all && requested.len() != 1 {
        return Err(Fault::bad("Do not combine all and individual statuses."));
    }
    let mut states = Vec::new();
    if !all {
        for raw in requested {
            let value = status(&raw)?;
            if !states.contains(&value) {
                states.push(value);
            }
        }
        if states.is_empty() {
            states.push("approved");
        }
    }
    if edit || all || states != ["approved"] {
        c.require(Role::Editor)?;
    }
    if !all {
        f.any(
            "c.comment_approved IN ({})",
            states.iter().copied().map(str::to_owned).collect(),
        );
    }
    if !c.at_least(Role::Editor) || states == ["approved"] {
        f.clause("p.post_status='publish'");
        f.any("p.post_type IN ({})", c.registry.public_types());
    }
    let dir = query::direction(q, "desc")?;
    let order = match q.text("orderby", "date_gmt") {
        "date" | "date_gmt" => format!("c.comment_date {dir},c.comment_ID {dir}"),
        "id" => format!("c.comment_ID {dir}"),
        "post" => format!("c.comment_post_ID {dir},c.comment_ID {dir}"),
        "parent" => format!("{parent} {dir},c.comment_ID {dir}"),
        "type" => format!("coalesce(nullif(c.comment_type,''),'comment') {dir},c.comment_ID {dir}"),
        "include" => f.explicit_order("c.comment_ID", q.ids("include")?)?,
        _ => return Err(Fault::bad("Unsupported comment ordering.")),
    };
    f.page(c.db, FIELDS, &joined(), &order, Page::new(q)?, Comment::row)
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
    if d.has("type") && d.text("type", "") != "comment" {
        return Err(Fault::bad("Only comments can be posted."));
    }
    let post = posts::by_id(c.db, d.number("post", 0)?)?;
    if !c.registry.public(&post.kind)
        || post.status != "publish"
        || !is_open(c, &post)?
        || !post.unlocked(c)
    {
        return Err(Fault::denied());
    }
    if policy::requires_login(c)? {
        return Err(Fault::login());
    }
    let parent = d.number("parent", 0)?;
    if d.has("parent_version") {
        c.require(Role::Editor)?;
        if parent <= 0 {
            return Err(Fault::bad("A parent version requires a parent."));
        }
        let prior = get(c.db, parent)?;
        if prior.post != post.id || prior.kind != "comment" {
            return Err(Fault::bad("Invalid parent comment."));
        }
        moderation::check(d, "parent_version", &prior)?;
    }
    if parent != 0 && !threads::can_reply(c, post.id, parent)? {
        return Err(Fault::bad("Invalid parent comment."));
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
    db::atomic(c.db, || threads::submitted(c, &create(c, &d)?))
}
/// Read only routing and authorization fields until visibility is established.
/// This gate is shared by single-item GET and permission-aware OPTIONS.
pub(crate) fn can_read(c: &Ctx, id: i64) -> Result<bool> {
    let row =
        c.db.query_row(
            &format!(
                "SELECT d.comment_approved,p.ID,p.post_type,p.post_status,p.post_author,
        EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)
        FROM {DISCUSSION} d JOIN wp_posts p ON p.ID=d.comment_post_ID WHERE d.comment_ID=?"
            ),
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    posts::Post {
                        id: r.get(1)?,
                        kind: r.get(2)?,
                        status: r.get(3)?,
                        author: r.get(4)?,
                        protected: r.get(5)?,
                        ..posts::Post::default()
                    },
                ))
            },
        )
        .optional()?;
    Ok(row.is_some_and(|(status, post)| {
        c.at_least(Role::Editor)
            || status == "approved"
                && post.status == "publish"
                && c.registry.public(&post.kind)
                && post.unlocked(c)
    }))
}
pub fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    if parts.len() > 1 {
        return Err(Fault::not_found());
    }
    let id = parts.first().map(|s| positive(s)).transpose()?;
    let edit = r.q.only("context", &["view", "edit", "embed"], "view")? == "edit";
    if r.read() {
        let select = crate::rest::Selection::from_query(&r.q)?;
        if edit {
            c.require(Role::Editor)?;
        }
        if let Some(id) = id {
            if !can_read(c, id)? {
                return Err(Fault::not_found());
            }
            let item = get(c.db, id)?;
            return Ok(ok(r.q.project(crate::rest::contextual(
                &r.q,
                "comment",
                item.representation(c, edit, &select)?,
            ))?));
        }
        let (total, list) = listing(c, &r.q)?;
        return paged(
            &r.q,
            Page::new(&r.q)?,
            total,
            list.iter()
                .map(|x| {
                    Ok(crate::rest::contextual(
                        &r.q,
                        "comment",
                        x.representation(c, edit, &select)?,
                    ))
                })
                .collect::<Result<Vec<_>>>()?,
        );
    }
    db::atomic(c.db, || {
        if let Some(id) = id {
            c.require(Role::Editor)?;
            let prior = get(c.db, id)?;
            moderation::check(&r.body, "version", &prior)?;
            moderation::check(&r.q, "version", &prior)?;
            if r.is_delete() && r.q.flag("force", false)? {
                c.db.execute(
                    &format!("UPDATE wp_comments SET comment_parent=? WHERE comment_ID IN (
                        SELECT comment_ID FROM {DISCUSSION} WHERE comment_parent=? AND comment_post_ID=?)"),
                    params![prior.parent, id,prior.post],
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
    requested_html(c, p, &Data::default())
}
