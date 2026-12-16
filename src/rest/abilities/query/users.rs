use super::{Ctx, Request, Result, Value, date, denied};
use crate::{
    auth::Role,
    users::{self, collection},
};

pub(super) fn select(c: &Ctx, req: &Request) -> Result<(i64, Vec<i64>)> {
    let q = &req.where_;
    if !c.at_least(Role::Administrator) && (q.has("roles") || q.has("usernames")) {
        return Err(denied());
    }
    let mut f = req.select()?;
    // The REST byline policy excludes password-protected publication. A
    // subscriber cannot turn this into a list of accounts by requesting IDs.
    collection::publication(c, q, &mut f)?;
    f.any("user_nicename IN ({})", q.list("slug")?);
    f.any("user_login IN ({})", q.list("usernames")?);
    f.any("role IN ({})", q.list("roles")?);
    f.page(
        c.db,
        "ID",
        "wp_users",
        "user_login COLLATE NOCASE ASC, ID ASC",
        req.page,
        |row| row.get(0),
    )
}

pub(super) fn render(c: &Ctx, _req: &Request, id: i64) -> Result<Value> {
    let user = users::get(c.db, id)?;
    let sensitive = c.actor()?.id == id || c.at_least(Role::Administrator);
    let mut item = user.json(c, sensitive)?;
    if sensitive {
        item["registered"] = date(c, &user.registered);
    }
    Ok(item)
}
