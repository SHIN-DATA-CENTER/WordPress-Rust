//! A browser owner manages named credentials. An application-authenticated
//! request can only inspect its own public metadata, never other keys.
use super::{digest, load_actor, matches, random};
use crate::{
    db,
    error::{Fault, Result},
    web::{Ctx, Http, created, ok},
};
use axum::response::Response;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

const SELECT: &str = "SELECT k.uuid,k.name,k.created,k.last_used,
    COALESCE((SELECT meta_value FROM wp_usermeta WHERE user_id=k.user_id
      AND meta_key='_wpr_app_id:'||k.uuid ORDER BY umeta_id DESC LIMIT 1),'')
    FROM app_passwords k WHERE k.user_id=?1";

fn metadata(c: &Ctx, user: i64, row: &rusqlite::Row<'_>, embed: bool) -> rusqlite::Result<Value> {
    let uuid = row.get::<_, String>(0)?;
    let mut value = json!({"uuid":uuid,"app_id":row.get::<_,String>(4)?,"name":row.get::<_,String>(1)?,
        "_links":{"self":[{"href":format!("{}/wp-json/wp/v2/users/{user}/application-passwords/{uuid}",c.base)}]}});
    if !embed {
        value["created"] = json!(row.get::<_, String>(2)?.replace(' ', "T"));
        value["last_used"] = json!(
            row.get::<_, Option<String>>(3)?
                .map(|stamp| stamp.replace(' ', "T"))
        );
        // The server deliberately does not collect addresses.
        value["last_ip"] = Value::Null;
    }
    Ok(value)
}
fn one(c: &Ctx, user: i64, id: &str, embed: bool) -> Result<Value> {
    c.db.query_row(&format!("{SELECT} AND k.uuid=?2"), params![user, id], |r| {
        metadata(c, user, r, embed)
    })
    .optional()?
    .ok_or_else(Fault::not_found)
}
fn set_application(db: &Connection, user: i64, uuid: &str, app: &str) -> Result<()> {
    if !app.is_empty()
        && (app.len() != 36
            || !app.as_bytes().iter().enumerate().all(|(idx, ch)| {
                if matches!(idx, 8 | 13 | 18 | 23) {
                    *ch == b'-'
                } else {
                    ch.is_ascii_hexdigit()
                }
            }))
    {
        return Err(Fault::bad("app_id must be a UUID or an empty string."));
    }
    let key = format!("_wpr_app_id:{uuid}");
    db.execute(
        "DELETE FROM wp_usermeta WHERE user_id=? AND meta_key=?",
        params![user, key],
    )?;
    if !app.is_empty() {
        db.execute(
            "INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(?,?,?)",
            params![user, key, app],
        )?;
    }
    Ok(())
}
pub(crate) fn revoke_all(db: &Connection, user: i64) -> Result<usize> {
    db.execute(
        "DELETE FROM wp_usermeta WHERE user_id=? AND meta_key GLOB '_wpr_app_id:*'",
        [user],
    )?;
    Ok(db.execute("DELETE FROM app_passwords WHERE user_id=?", [user])?)
}

pub fn application_passwords(c: &Ctx, r: &Http, user: i64, uuid: Option<&str>) -> Result<Response> {
    let actor = c.actor()?;
    if actor.id != user || crate::network::members::managed(c.db, user)? {
        return Err(Fault::denied());
    }
    let embed = r.q.only("context", &["view", "edit", "embed"], "view")? == "embed";
    if uuid == Some("introspect") {
        if !r.read() || !actor.application {
            return Err(Fault::not_found());
        }
        let data =
            c.db.query_row(
                &format!("{SELECT} AND k.token_hash=?2"),
                params![user, actor.hash],
                |row| metadata(c, user, row, embed),
            )
            .optional()?
            .ok_or_else(Fault::not_found)?;
        return Ok(ok(r.q.project(data)?));
    }
    if actor.application {
        return Err(Fault::denied());
    }
    if r.read() {
        if let Some(id) = uuid {
            return Ok(ok(r.q.project(one(c, user, id, embed)?)?));
        }
        let mut stmt =
            c.db.prepare(&format!("{SELECT} ORDER BY k.created DESC,k.uuid"))?;
        let list = stmt
            .query_map([user], |row| metadata(c, user, row, embed))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        return Ok(ok(r.q.project(Value::Array(list))?));
    }
    db::atomic(c.db, || {
        load_actor(c.db, &actor.hash, None)?
            .filter(|a| a.id == user && matches(&actor.nonce, &a.nonce))
            .ok_or_else(Fault::login)?;
        if r.is_delete() {
            if let Some(id) = uuid {
                let previous = one(c, user, id, false)?;
                set_application(c.db, user, id, "")?;
                c.db.execute(
                    "DELETE FROM app_passwords WHERE user_id=? AND uuid=?",
                    params![user, id],
                )?;
                return Ok(ok(r
                    .q
                    .project(json!({"deleted":true,"previous":previous}))?));
            }
            let count = revoke_all(c.db, user)?;
            return Ok(ok(r.q.project(json!({"deleted":true,"count":count}))?));
        }
        if [
            "password",
            "token_hash",
            "uuid",
            "created",
            "last_used",
            "last_ip",
        ]
        .iter()
        .any(|field| r.body.has(field))
        {
            return Err(Fault::bad("Only name and app_id may be set."));
        }
        let app = r
            .body
            .0
            .get("app_id")
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| Fault::bad("Expected a UUID string."))
            })
            .transpose()?;
        let name = if uuid.is_none() || r.body.has("name") {
            let name = r.body.required("name", 128)?;
            if name.chars().any(char::is_control) {
                return Err(Fault::bad("Use a plain application label."));
            }
            Some(name)
        } else {
            None
        };
        if let Some(id) = uuid {
            one(c, user, id, false)?;
            if name.is_none() && app.is_none() {
                return Err(Fault::bad("Specify name or app_id."));
            }
            if let Some(name) = name {
                c.db.execute(
                    "UPDATE app_passwords SET name=? WHERE user_id=? AND uuid=?",
                    params![name, user, id],
                )?;
            }
            if let Some(value) = app {
                set_application(c.db, user, id, value)?;
            }
            return Ok(ok(r.q.project(one(c, user, id, false)?)?));
        }
        let key = random();
        let uuid = format!(
            "{}-{}-4{}-8{}-{}",
            &key[..8],
            &key[8..12],
            &key[13..16],
            &key[17..20],
            &key[20..32]
        );
        let secret = random();
        c.db.execute(
            "INSERT INTO app_passwords(uuid,user_id,name,token_hash) VALUES(?,?,?,?)",
            params![uuid, user, name, digest(&secret)],
        )?;
        if let Some(value) = app {
            set_application(c.db, user, &uuid, value)?;
        }
        let mut item = one(c, user, &uuid, false)?;
        item["password"] = json!(secret);
        let projected = r.q.project(item)?;
        if projected.get("password").is_none() {
            return Err(Fault::bad(
                "Include password when selecting fields for a new application password.",
            ));
        }
        Ok(created(projected))
    })
}
