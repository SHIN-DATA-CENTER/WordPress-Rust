//! A local network is a set of independent site files. Authority to manage
//! other sites is deliberately separate from the administrator role.
pub(crate) mod jobs;
pub(crate) mod members;
pub use jobs::scheduled;
mod snapshots;

use crate::{
    auth::{self, Role},
    data::Data,
    db,
    error::{Fault, Result},
    web::{Ctx, Http, collection, created, ok},
};
use axum::{
    http::{Method, StatusCode},
    response::Response,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

const OPERATOR: &str = "_wpr_network_operator";
const ARCHIVED: &str = "_wpr_network_archived";
const VERSION: &str = "_wpr_network_version";

pub fn site_url(origin: &str, key: &str) -> String {
    if key.is_empty() {
        origin.into()
    } else {
        format!("{origin}/sites/{key}")
    }
}

pub fn archived(db: &Connection) -> Result<bool> {
    Ok(db::opt(db, ARCHIVED, "0")? != "0")
}

pub fn guard(db: &Connection) -> Result<()> {
    if archived(db)? {
        return Err(Fault(
            StatusCode::GONE,
            "site_archived",
            "This site has been archived.".into(),
        ));
    }
    Ok(())
}

pub fn operator(db: &Connection, user: i64) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM wp_users u JOIN wp_usermeta m ON u.ID=m.user_id WHERE u.ID=?1 AND u.role='administrator' AND m.meta_key=?2 AND m.meta_value='1')",params![user,OPERATOR],|row|row.get(0))?)
}

pub fn allowed(c: &Ctx) -> Result<bool> {
    if !c.prefix.is_empty() {
        return Ok(false);
    }
    let Some(a) = &c.user else { return Ok(false) };
    if a.application || a.role != Role::Administrator {
        return Ok(false);
    }
    operator(c.db, a.id)
}

fn authorize(c: &Ctx) -> Result<()> {
    let actor = c.require(Role::Administrator)?;
    if !allowed(c)? || !c.db.query_row("SELECT EXISTS(SELECT 1 FROM sessions WHERE token_hash=? AND user_id=? AND expires>unixepoch())",params![actor.hash,actor.id], |row|row.get::<_,bool>(0))? {
        return Err(Fault::denied());
    }
    Ok(())
}

// Granting privileges forces a fresh interactive sign-in. Restoring an
// administrator role later does not re-grant a revoked network capability.
fn access(db: &Connection, login: &str, grant: bool) -> Result<()> {
    db::atomic(db, || {
        let (id, role) = db
            .query_row(
                "SELECT ID,role FROM wp_users WHERE user_login=?",
                [login],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
            .ok_or_else(Fault::not_found)?;
        if grant && role != "administrator" {
            return Err(Fault::bad("Choose a main-site administrator."));
        }
        db.execute(
            "DELETE FROM wp_usermeta WHERE user_id=? AND meta_key=?",
            params![id, OPERATOR],
        )?;
        if grant {
            db.execute(
                "INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(?,?,'1')",
                params![id, OPERATOR],
            )?;
        }
        db.execute("DELETE FROM sessions WHERE user_id=?", [id])?;
        db.execute("DELETE FROM wp_usermeta WHERE user_id=? AND meta_key IN ('_wpr_reset_hash','_wpr_reset_until')",[id])?;
        Ok(())
    })
}

fn details(db: &Connection, origin: &str, slug: &str) -> Result<Value> {
    let (users,posts,scheduled) = db.query_row("SELECT (SELECT count(*) FROM wp_users),(SELECT count(*) FROM wp_posts WHERE post_type='post' AND post_status='publish'),(SELECT count(*) FROM wp_posts WHERE post_status='future')",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?)))?;
    Ok(json!({
        "slug":slug, "primary":slug.is_empty(), "url":format!("{}/",site_url(origin,slug)),
        "title":db::opt(db,"blogname","")?, "theme":db::opt(db,"stylesheet","paper")?,
        "archived":archived(db)?, "version":version(db)?,
        "users":users, "published_posts":posts, "scheduled":scheduled
    }))
}

pub(crate) fn version(db: &Connection) -> Result<i64> {
    db::opt(db, VERSION, "1")?
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0)
        .ok_or_else(|| Fault::conflict("Invalid network operation version."))
}

fn list(root: &Path, origin: &str) -> Result<Vec<Value>> {
    db::all_sites(root)?
        .into_iter()
        .map(|(slug, path)| {
            let db = db::open(&path, false)?;
            details(&db, origin, &slug)
        })
        .collect()
}

fn subsite(root: &Path, key: &str) -> Result<Connection> {
    if key.is_empty() {
        return Err(Fault::bad("The primary site cannot be archived."));
    }
    db::open(&db::site_path(root, key)?, false)
}

fn set_status(db: &Connection, desired: bool, expected: Option<i64>) -> Result<()> {
    db::atomic(db, || {
        let current = version(db)?;
        if expected.is_some_and(|e| e != current) {
            return Err(Fault::conflict(
                "This site changed. Refresh the network list.",
            ));
        }
        if archived(db)? == desired {
            return Ok(());
        }
        let next = current
            .checked_add(1)
            .ok_or_else(|| Fault::conflict("Site version limit reached."))?;
        db::set(db, ARCHIVED, if desired { "1" } else { "0" })?;
        db::set(db, VERSION, &next.to_string())?;
        db.execute_batch(
            "DELETE FROM sessions; DELETE FROM post_grants;
            DELETE FROM wp_usermeta WHERE meta_key IN ('_wpr_reset_hash','_wpr_reset_until');",
        )?;
        Ok(())
    })
}

fn create(root: &Path, origin: &str, key: &str, data: &Data, password: &str) -> Result<Value> {
    if key.is_empty() {
        return Err(Fault::bad("Choose a subsite slug."));
    }
    let path = db::site_path(root, key)?;
    db::provision(&path, &site_url(origin, key), data, password)?;
    details(&db::open(&path, false)?, origin, key)
}

pub fn route(c: &Ctx, r: &Http, rest: &[&str]) -> Result<Response> {
    authorize(c)?;
    match rest {
        ["sites"] if r.read() => {
            let mut items = list(c.root, &c.base)?;
            let search = r.q.text("search", "").to_lowercase();
            if !search.is_empty() {
                items.retain(|v| {
                    ["slug", "title"].iter().any(|k| {
                        v[*k]
                            .as_str()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&search)
                    })
                });
            }
            if r.q.has("archived") {
                let archived = r.q.flag("archived", false)?;
                items.retain(|v| v["archived"] == archived);
            }
            collection(&r.q, items)
        }
        ["sites", key] if r.read() => Ok(ok(r.q.project(details(
            &subsite(c.root, key)?,
            &c.base,
            key,
        )?)?)),
        ["sites"] | ["sites", _] if r.method == Method::POST => {
            let actor = c.actor()?;
            let hash: String = c.db.query_row(
                "SELECT user_pass FROM wp_users WHERE ID=?",
                [actor.id],
                |r| r.get(0),
            )?;
            if !auth::verify(r.body.text("current_password", ""), &hash) {
                return Err(Fault::denied());
            }
            // Serialize grant/revoke and network mutations on the primary.
            db::atomic(c.db, || {
                authorize(c)?;
                if let ["sites", key] = rest {
                    if !r.body.has("archived") {
                        return Err(Fault::bad("Specify archived and version."));
                    }
                    let sub = subsite(c.root, key)?;
                    set_status(
                        &sub,
                        r.body.flag("archived", false)?,
                        Some(r.body.number("version", 0)?),
                    )?;
                    return Ok(ok(details(&sub, &c.base, key)?));
                }
                let key = r.body.required("slug", 48)?;
                let password = r.body.text("password", "");
                if auth::matches(password, r.body.text("current_password", "")) {
                    return Err(Fault::bad("Use a different password for the subsite."));
                }
                Ok(created(create(c.root, &c.base, key, &r.body, password)?))
            })
        }
        _ => Err(Fault::not_found()),
    }
}

fn print_json(data: &impl serde::Serialize) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(data).map_err(Fault::internal)?
    );
    Ok(())
}

pub fn command(root: &Path, origin: &str, args: &[String]) -> Result<()> {
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let main = || db::open(&db::site_path(root, "")?, false);
    match args.as_slice() {
        ["member", rest @ ..] => print_json(&members::command(root, rest)?),
        ["list"] => print_json(&list(root, origin)?),
        ["operators"] => {
            let db = main()?;
            let mut stmt=db.prepare("SELECT DISTINCT user_login FROM wp_users u JOIN wp_usermeta m ON m.user_id=u.ID WHERE m.meta_key=? AND m.meta_value='1' AND u.role='administrator' ORDER BY user_login")?;
            let rows = stmt
                .query_map([OPERATOR], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            print_json(&rows)
        }
        [op @ ("grant" | "revoke"), login] => {
            access(&main()?, login, *op == "grant")?;
            println!("Network access updated. Sign in again on the primary site.");
            Ok(())
        }
        [op @ ("archive" | "unarchive"), key] => {
            let db = subsite(root, key)?;
            set_status(&db, *op == "archive", None)?;
            print_json(&details(&db, origin, key)?)
        }
        ["plugin", options @ ..] => {
            print_json(&crate::extensions::fleet::command(root, origin, options)?)
        }
        ["cron", options @ ..] => jobs::command(root, origin, options),
        ["check"] => snapshots::check_all(root),
        ["backup", directory] => snapshots::backup(root, Path::new(directory)),
        ["verify", directory] => snapshots::verify(Path::new(directory)),
        ["restore", options @ ..] => snapshots::restore::run(origin, options),
        _ => Err(Fault::bad(
            "Use network list|operators|member SUBCOMMAND|grant LOGIN|revoke LOGIN|archive SLUG|unarchive SLUG|plugin SUBCOMMAND|cron [--dry-run | --run]|check|backup NEW_DIR|verify DIR|restore DIR NEW_CONTAINER [--dry-run | --apply PLAN_SHA256].",
        )),
    }
}
