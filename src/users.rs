mod profile;
use crate::{
    auth::{self, Role},
    data::{Data, Page, email, iso, link, positive, slug},
    db,
    error::{Fault, Result},
    query::{self, Filter},
    web::{Ctx, Http, created, ok, paged},
};
use axum::response::Response;
use profile::Profile;
pub(crate) use profile::locale;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

const COLUMNS: &str =
    "ID,user_login,user_nicename,user_email,display_name,user_url,description,role,user_registered";
pub struct User {
    pub id: i64,
    pub login: String,
    pub slug: String,
    pub email: String,
    pub name: String,
    pub url: String,
    pub description: String,
    pub role: Role,
    pub registered: String,
}
impl User {
    fn row(r: &Row) -> rusqlite::Result<Self> {
        let role: String = r.get(7)?;
        Ok(Self {
            id: r.get(0)?,
            login: r.get(1)?,
            slug: r.get(2)?,
            email: r.get(3)?,
            name: r.get(4)?,
            url: r.get(5)?,
            description: r.get(6)?,
            role: Role::parse(&role).map_err(|_| rusqlite::Error::InvalidQuery)?,
            registered: r.get(8)?,
        })
    }
    pub fn json(&self, c: &Ctx, edit: bool) -> Result<Value> {
        let api = format!("{}/wp-json/wp/v2/users", c.base);
        let mut value = json!({"id":self.id,"name":self.name,"slug":self.slug,"url":self.url,"description":self.description,"link":format!("{}/author/{}/",c.base,self.slug),
            "meta":{},"avatar_urls":{},"_links":{"self":[{"href":format!("{api}/{}",self.id)}],"collection":[{"href":api}]}});
        if edit {
            Profile::read(c.db, self.id)?.add(c.db, &self.login, &mut value)?;
            value["username"] = json!(self.login);
            value["email"] = json!(self.email);
            value["roles"] = json!([self.role.as_str()]);
            value["registered_date"] = json!(iso(&self.registered));
            value["capabilities"] = json!({"read":true,"edit_posts":self.role>=Role::Contributor,"publish_posts":self.role>=Role::Author,"upload_files":self.role>=Role::Author,"edit_others_posts":self.role>=Role::Editor,"manage_options":self.role==Role::Administrator});
        }
        Ok(value)
    }
}
pub(crate) fn public_byline(c: &Ctx, id: i64) -> Result<bool> {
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
pub fn get(db: &Connection, id: i64) -> Result<User> {
    db.query_row(
        &format!("SELECT {COLUMNS} FROM wp_users WHERE ID=?"),
        [id],
        User::row,
    )
    .optional()?
    .ok_or_else(Fault::not_found)
}
pub fn create(db: &Connection, d: &Data) -> Result<i64> {
    let username = d.required("username", 60)?;
    let mail = d.required("email", 254)?;
    if !auth::valid_login(username) || !email(mail) {
        return Err(Fault::bad("Invalid username or email."));
    }
    let profile = Profile::default().merge(d)?;
    let hash = auth::hash_password(d.text("password", ""))?;
    let name = d.text("name", username);
    let nick = slug(d.text("slug", username));
    if nick.is_empty() || name.trim().is_empty() || name.len() > 250 {
        return Err(Fault::bad("Invalid display name or slug."));
    }
    let role = selected_role(d, Role::Subscriber)?;
    let url = link(d.text("url", ""))?;
    db.execute("INSERT INTO wp_users(user_login,user_pass,user_email,user_nicename,display_name,user_url,description,role) VALUES(?,?,?,?,?,?,?,?)",params![username,hash,mail,nick,name,url,d.text("description",""),role.as_str()])?;
    let user_id = db.last_insert_rowid();
    if profile::changed(d) {
        profile.write(db, user_id)?;
    }
    Ok(user_id)
}
fn selected_role(d: &Data, default: Role) -> Result<Role> {
    if d.has("roles") {
        let roles = d.list("roles")?;
        if roles.len() != 1 {
            return Err(Fault::bad("Supply exactly one role."));
        }
        Role::parse(&roles[0])
    } else {
        Role::parse(d.text("role", default.as_str()))
    }
}
fn check_last(db: &Connection, user: &User) -> Result<()> {
    if user.role == Role::Administrator
        && db.query_row(
            "SELECT count(*) FROM wp_users WHERE role='administrator'",
            [],
            |row| row.get::<_, i64>(0),
        )? <= 1
    {
        return Err(Fault::conflict("Keep at least one administrator."));
    }
    Ok(())
}
fn update(c: &Ctx, u: &User, d: &Data) -> Result<()> {
    let actor = c.actor()?;
    if actor.id != u.id {
        actor.require(Role::Administrator)?;
        if crate::network::operator(c.db, u.id)? {
            return Err(Fault::denied());
        }
    }
    if d.has("username") && d.text("username", "") != u.login {
        return Err(Fault::bad("Username cannot be changed."));
    }
    let role = selected_role(d, u.role)?;
    if role != u.role {
        actor.require(Role::Administrator)?;
        check_last(c.db, u)?;
    }
    let mail = d.text("email", &u.email);
    let name = d.text("name", &u.name);
    let nick = slug(d.text("slug", &u.slug));
    if name.trim().is_empty() || name.len() > 250 || nick.is_empty() || !email(mail) {
        return Err(Fault::bad("Check name, slug and email."));
    }
    if actor.application && (d.has("password") || mail != u.email) {
        return Err(Fault::denied());
    }
    if actor.id == u.id && (d.has("password") || mail != u.email) {
        let hash: String =
            c.db.query_row("SELECT user_pass FROM wp_users WHERE ID=?", [u.id], |row| {
                row.get(0)
            })?;
        if !auth::verify(d.text("current_password", ""), &hash) {
            return Err(Fault::bad(
                "Confirm your current password to change these settings.",
            ));
        }
    }
    if profile::changed(d) {
        Profile::read(c.db, u.id)?.merge(d)?.write(c.db, u.id)?;
    }
    c.db.execute("UPDATE wp_users SET user_email=?,display_name=?,user_nicename=?,user_url=?,description=?,role=? WHERE ID=?",
        params![mail,name,nick,link(d.text("url",&u.url))?,d.text("description",&u.description),role.as_str(),u.id])?;
    if d.has("password") {
        let hash = auth::hash_password(d.text("password", ""))?;
        c.db.execute(
            "UPDATE wp_users SET user_pass=? WHERE ID=?",
            params![hash, u.id],
        )?;
    }
    if d.has("password") || role != u.role {
        crate::accounts::revoke(c.db, u.id)?;
    }
    Ok(())
}
pub fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    let id = match parts.first() {
        Some(&"me") => Some(c.actor()?.id),
        Some(s) => Some(positive(s)?),
        None => None,
    };
    if parts.len() > 1 {
        if parts[1] != "application-passwords" || parts.len() > 3 {
            return Err(Fault::not_found());
        }
        return auth::application_passwords(
            c,
            r,
            id.ok_or_else(Fault::not_found)?,
            parts.get(2).copied(),
        );
    }
    if r.read() {
        let edit = r.q.only("context", &["view", "edit", "embed"], "view")? == "edit";
        let admin = c.at_least(Role::Administrator);
        if let Some(id) = id {
            let user = get(c.db, id)?;
            let owner = c.user.as_ref().is_some_and(|u| u.id == id);
            if !admin && !owner {
                if edit {
                    return Err(Fault::denied());
                }
                let mut statement=c.db.prepare("SELECT DISTINCT post_type FROM wp_posts WHERE post_author=? AND post_status='publish'")?;
                let names = statement
                    .query_map([id], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                if !names.iter().any(|kind| c.registry.public(kind)) {
                    return Err(Fault::not_found());
                }
            }
            return Ok(ok(r.q.project(crate::rest::contextual(
                &r.q,
                "user",
                user.json(c, edit)?,
            ))?));
        }
        if (edit || r.q.has("roles")) && !admin {
            return Err(Fault::denied());
        }
        let mut f = Filter::default();
        if !admin {
            f.any("EXISTS(SELECT 1 FROM wp_posts p WHERE p.post_author=wp_users.ID AND p.post_type IN ({}) AND p.post_status='publish')",c.registry.public_types())
        }
        f.ids(&r.q, "ID")?;
        f.any("role IN ({})", r.q.list("roles")?);
        f.any("user_nicename IN ({})", r.q.list("slug")?);
        f.search(r.q.text("search", ""), &["display_name", "user_nicename"])?;
        let order = match r.q.text("orderby", "name") {
            "id" => "ID",
            "name" => "display_name",
            "slug" => "user_nicename",
            "registered_date" => "user_registered",
            _ => return Err(Fault::bad("Invalid orderby.")),
        };
        let page = Page::new(&r.q)?;
        let (total, items) = f.page(
            c.db,
            COLUMNS,
            "wp_users",
            &format!("{order} {},ID", query::direction(&r.q, "asc")?),
            page,
            User::row,
        )?;
        return paged(
            &r.q,
            page,
            total,
            items
                .iter()
                .map(|u| Ok(crate::rest::contextual(&r.q, "user", u.json(c, edit)?)))
                .collect::<Result<Vec<_>>>()?,
        );
    }
    db::atomic(c.db, || {
        if r.is_delete() {
            let actor = c.require(Role::Administrator)?;
            let user = get(c.db, id.ok_or_else(Fault::not_found)?)?;
            if actor.id == user.id
                || crate::network::operator(c.db, user.id)?
                || !r.q.flag("force", false)?
            {
                return Err(Fault::denied());
            }
            check_last(c.db, &user)?;
            let to = get(c.db, r.q.number("reassign", 0)?)?;
            if to.id == user.id || to.role < Role::Author {
                return Err(Fault::bad("Reassign content to a different author."));
            }
            c.db.execute(
                "UPDATE wp_posts SET post_author=? WHERE post_author=?",
                params![to.id, user.id],
            )?;
            c.db.execute(
                "UPDATE revisions SET author=? WHERE author=?",
                params![to.id, user.id],
            )?;
            let previous = user.json(c, true)?;
            profile::remove(c.db, user.id)?;
            c.db.execute("DELETE FROM wp_users WHERE ID=?", [user.id])?;
            Ok(ok(json!({"deleted":true,"previous":previous})))
        } else if let Some(id) = id {
            let user = get(c.db, id)?;
            update(c, &user, &r.body)?;
            Ok(ok(get(c.db, id)?.json(c, true)?))
        } else {
            c.require(Role::Administrator)?;
            let id = create(c.db, &r.body)?;
            Ok(created(get(c.db, id)?.json(c, true)?))
        }
    })
}
