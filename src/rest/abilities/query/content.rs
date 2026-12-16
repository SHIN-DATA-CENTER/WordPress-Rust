use super::{Ctx, Request, Result, STATUSES, Value, date, denied, json};
use crate::{auth::Role, posts, rest::Selection, users};
use rusqlite::OptionalExtension;

fn visible_author(c: &Ctx, id: i64) -> Result<bool> {
    Ok(c.at_least(Role::Administrator) || c.actor()?.id == id || users::public_byline(c, id)?)
}

pub(super) fn select(c: &Ctx, req: &Request) -> Result<(i64, Vec<i64>)> {
    let q = &req.where_;
    let kind = q.text("type", "");
    let mut f = req.select()?;
    f.one("post_type=?", kind.to_owned());
    f.any("post_name IN ({})", q.list("slug")?);
    if q.has("parent") {
        f.one("post_parent=?", q.number("parent", 0)?);
    }
    if q.has("author") {
        f.one("post_author=?", q.number("author", 0)?);
    }
    if q.has("author_slug") {
        let found =
            c.db.query_row(
                "SELECT ID FROM wp_users WHERE user_nicename=?",
                [q.text("author_slug", "")],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        let Some(id) = found else {
            return Ok((0, vec![]));
        };
        if !visible_author(c, id)? {
            return Ok((0, vec![]));
        }
        f.one("post_author=?", id);
    }
    let actor = c.actor()?;
    let can_edit = actor.role >= posts::editable_kind(kind);
    let mut statuses = q.list("status")?;
    if statuses.is_empty() {
        statuses = if req.specific && can_edit {
            STATUSES.iter().map(|s| s.to_string()).collect()
        } else {
            vec!["publish".into()]
        };
    }
    if !can_edit
        && statuses
            .iter()
            .any(|s| !matches!(s.as_str(), "publish" | "private"))
    {
        return Err(denied());
    }
    f.any("post_status IN ({})", statuses);
    // Mirror Post::visible / Post::editable before counting: a role unable
    // to read a row must not observe its presence in the pagination totals.
    if !can_edit {
        f.clause("post_status='publish'");
    } else if actor.role == Role::Contributor {
        f.one(
            "(post_status='publish' OR (post_status IN ('draft','pending') AND post_author=?))",
            actor.id,
        );
    } else if actor.role == Role::Author {
        f.one("(post_status='publish' OR post_author=?)", actor.id);
    }
    // Fetch only IDs first. A single large body does not multiply by page size.
    f.page(
        c.db,
        "ID",
        "wp_posts",
        "post_date DESC, ID DESC",
        req.page,
        |row| row.get(0),
    )
}

pub(super) fn render(c: &Ctx, req: &Request, id: i64) -> Result<Value> {
    let p = posts::get(c.db, req.where_.text("type", ""), id)?;
    let selection = Selection::from_query(&req.fields)?;
    let mut item = p.representation(c, p.editable(c.actor()?), &selection)?;
    if selection.field("date") {
        item["date"] = date(c, &p.date);
    }
    if selection.field("modified") {
        item["modified"] = date(c, &p.modified);
    }
    if selection.field("author") {
        // Author IDs are part of a post. Unlisted profiles supply no extra
        // information when explicitly selected by a lower privilege caller.
        let mut author = json!({"id":p.author,"name":null,"slug":null});
        if visible_author(c, p.author)?
            && let Some((name, slug)) =
                c.db.query_row(
                    "SELECT display_name,user_nicename FROM wp_users WHERE ID=?",
                    [p.author],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()?
        {
            author["name"] = json!(name);
            author["slug"] = json!(slug);
        }
        item["author"] = author;
    }
    Ok(item)
}
