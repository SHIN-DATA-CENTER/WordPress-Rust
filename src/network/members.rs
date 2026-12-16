//! Explicit, site-scoped network memberships. A linked byline has no
//! credential of its own. Matching IDs, logins or emails never authorize it.
use crate::{
    accounts,
    auth::{self, Actor, Role},
    db,
    error::{Fault, Result},
    web::{Ctx, Http},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

const SUBJECT: &str = "_wpr_network_subject_v1";
const BINDING: &str = "_wpr_network_member_v1";
const ACTIVE: &str = "!network-member-v1";
const DISABLED: &str = "!network-revoked-v1";

fn token(input: &str) -> bool {
    input.len() == 64 && input.bytes().all(|ch| ch.is_ascii_hexdigit())
}

pub(crate) fn managed(db: &Connection, user: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM wp_users WHERE ID=? AND user_pass IN (?,?))",
        params![user, ACTIVE, DISABLED],
        |r| r.get(0),
    )?)
}

pub(super) fn subject(main: &Connection, user: i64) -> Result<Option<String>> {
    let identity: Option<String> = main
        .query_row(
            "SELECT min(m.meta_value) FROM wp_usermeta m JOIN wp_users u ON u.ID=m.user_id
         WHERE m.user_id=? AND m.meta_key=? AND u.user_pass GLOB '$argon2id$*' HAVING count(*)=1",
            params![user, SUBJECT],
            |r| r.get(0),
        )
        .optional()?;
    Ok(identity.filter(|s| token(s)))
}

pub(crate) fn in_network(db: &Connection, user: i64) -> Result<bool> {
    Ok(subject(db, user)?.is_some())
}

fn binding(site: &str, subject: &str) -> String {
    auth::digest(&format!("wpr-site-membership-v1:{site}:{subject}"))
}

fn grant(
    child: &Connection,
    main: &Connection,
    site: &str,
    login: &str,
    role: Role,
) -> Result<Value> {
    if role == Role::Administrator {
        return Err(Fault::bad(
            "Network memberships do not grant site administrator access.",
        ));
    }
    super::guard(child)?;
    let conflict =
        || Fault::conflict("An existing account or byline cannot be linked automatically.");
    if child.query_row(
        "SELECT EXISTS(SELECT 1 FROM wp_users WHERE user_login=? AND user_pass NOT IN (?,?))",
        params![login, ACTIVE, DISABLED],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(conflict());
    }
    let (key, login, slug, name) = db::atomic(main, || {
        let (id, login, slug, name): (i64, String, String, String) = main
            .query_row(
                "SELECT ID,user_login,user_nicename,display_name FROM wp_users
             WHERE user_login=? AND user_pass GLOB '$argon2id$*'",
                [login],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or_else(Fault::not_found)?;
        let identity = if let Some(key) = subject(main, id)? {
            key
        } else {
            let key = auth::random();
            main.execute("INSERT INTO wp_usermeta(user_id,meta_key,meta_value)
                SELECT ?1,?2,?3 WHERE NOT EXISTS(SELECT 1 FROM wp_usermeta WHERE user_id=?1 AND meta_key=?2)",
                params![id,SUBJECT,key])?;
            subject(main, id)?
                .ok_or_else(|| Fault::conflict("Review the primary network identity."))?
        };
        Ok((binding(site, &identity), login, slug, name))
    })?;
    // Two independent site files, not a distributed transaction. The only
    // primary change is an inert identifier; authority lives on the target.
    db::atomic(child, || {
        super::guard(child)?;
        let existing: Option<(i64, String, String)> = child
            .query_row(
                "SELECT ID,user_pass,role FROM wp_users WHERE user_login=?",
                [&login],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (local, changed) = if let Some((id, state, current)) = existing {
            if !matches!(state.as_str(), ACTIVE | DISABLED) || !bound(child, id, &key)? {
                return Err(conflict());
            }
            let changed = state != ACTIVE || current != role.as_str();
            if changed {
                accounts::revoke(child, id)?;
                child.execute(
                    "UPDATE wp_users SET user_pass=?,role=? WHERE ID=?",
                    params![ACTIVE, role.as_str(), id],
                )?;
            }
            (id, changed)
        } else {
            // A non-deliverable alias is unique to the child. Do not replicate
            // the owner's real mailbox, password, reset codes or application keys.
            let mail = format!("member-{}@example.invalid", &auth::random()[..32]);
            if child.query_row(
                "SELECT EXISTS(SELECT 1 FROM wp_users WHERE user_nicename=? OR user_email=?)
                  OR EXISTS(SELECT 1 FROM wp_usermeta WHERE meta_key=? AND meta_value=?)",
                params![slug, mail, BINDING, key],
                |r| r.get::<_, bool>(0),
            )? {
                return Err(conflict());
            }
            child.execute("INSERT INTO wp_users(user_login,user_pass,user_nicename,user_email,display_name,role)
                VALUES(?,?,?,?,?,?)",params![login,ACTIVE,slug,mail,name,role.as_str()])?;
            let id = child.last_insert_rowid();
            child.execute(
                "INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(?,?,?)",
                params![id, BINDING, key],
            )?;
            (id, true)
        };
        Ok(
            json!({"site":site,"login":login,"local_user":local,"role":role.as_str(),"active":true,"changed":changed}),
        )
    })
}

fn bound(child: &Connection, id: i64, key: &str) -> Result<bool> {
    Ok(child.query_row(
        "SELECT count(*)=1 AND coalesce(min(meta_value)=?3,0) FROM wp_usermeta WHERE user_id=?1 AND meta_key=?2",
        params![id,BINDING,key],|r|r.get(0))?)
}

fn revoke(child: &Connection, site: &str, login: &str) -> Result<Value> {
    // Also usable for an archived site or an orphan after the primary user
    // was deleted. Never select an ordinary account by a matching login.
    db::atomic(child, || {
        let (id, active): (i64, bool) = child
            .query_row(
                "SELECT ID,user_pass=?2 FROM wp_users WHERE user_login=?1 AND user_pass IN (?2,?3)",
                params![login, ACTIVE, DISABLED],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(Fault::not_found)?;
        accounts::revoke(child, id)?;
        child.execute(
            "UPDATE wp_users SET user_pass=?,role='subscriber' WHERE ID=?",
            params![DISABLED, id],
        )?;
        Ok(
            json!({"site":site,"login":login,"local_user":id,"role":"subscriber","active":false,"changed":active}),
        )
    })
}

fn list(child: &Connection, site: &str) -> Result<Value> {
    let mut query=child.prepare(
        "SELECT ID,user_login,role,user_pass=?1 FROM wp_users WHERE user_pass IN (?1,?2) ORDER BY ID")?;
    let rows = query
        .query_map([ACTIVE, DISABLED], |r| {
            Ok(json!({
                "local_user":r.get::<_,i64>(0)?,"login":r.get::<_,String>(1)?,
                "role":r.get::<_,String>(2)?,"active":r.get::<_,bool>(3)?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"site":site,"archived":super::archived(child)?,"members":rows}))
}

pub(super) fn command(root: &Path, args: &[&str]) -> Result<Value> {
    match args {
        ["list", site] => list(&super::subsite(root, site)?, site),
        ["grant", site, login, role] => {
            let child = super::subsite(root, site)?;
            let main = db::open(&db::site_path(root, "")?, false)?;
            grant(&child, &main, site, login, Role::parse(role)?)
        }
        ["revoke", site, login] => revoke(&super::subsite(root, site)?, site, login),
        _ => Err(Fault::bad(
            "Use network member list SITE | grant SITE PRIMARY_LOGIN ROLE | revoke SITE LOGIN.",
        )),
    }
}

// A member session must present two independent random cookies every time.
// Only a domain-separated digest of the pair is stored on the child. Never
// persist a primary cookie, primary session digest or its nonce on a child.
const PREFIX: &str = "member-v1.";
fn pair(parent_hash: &str, secondary: &str, site: &str) -> String {
    auth::digest(&format!("wpr-member-v1:{site}:{parent_hash}:{secondary}"))
}

fn primary(main: &Connection, hash: &str) -> Result<Option<(String, i64)>> {
    let current:Option<(i64,i64)>=main.query_row(
        "SELECT user_id,expires-unixepoch() FROM sessions WHERE token_hash=? AND expires>unixepoch()",
        [hash],|r|Ok((r.get(0)?,r.get(1)?))
    ).optional()?;
    let Some((user, remaining)) = current else {
        return Ok(None);
    };
    Ok(subject(main, user)?.map(|s| (s, remaining.min(86400))))
}

fn linked(child: &Connection, site: &str, identity: &str) -> Result<Option<(i64, Role)>> {
    let key = binding(site, identity);
    let entry: Option<(i64, String)> = child
        .query_row(
            "SELECT min(u.ID),min(u.role) FROM wp_users u JOIN wp_usermeta m ON m.user_id=u.ID
         WHERE u.user_pass=? AND m.meta_key=? AND m.meta_value=? HAVING count(*)=1",
            params![ACTIVE, BINDING, key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((id, role)) = entry else {
        return Ok(None);
    };
    let role = Role::parse(&role)?;
    if role == Role::Administrator || !bound(child, id, &key)? {
        return Ok(None);
    }
    Ok(Some((id, role)))
}

fn one_cookie<'a>(r: &'a Http, key: &str) -> Option<&'a str> {
    let mut values = r
        .header("cookie")
        .split(';')
        .filter_map(|v| v.trim().split_once('='))
        .filter_map(|(name, value)| (name == key).then_some(value));
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

pub(crate) fn authenticate(
    root: &Path,
    site: &str,
    db: &Connection,
    r: &Http,
    cookie: &str,
) -> Result<Option<Actor>> {
    let Some(secondary) = one_cookie(r, cookie)
        .and_then(|v| v.strip_prefix(PREFIX))
        .filter(|v| {
            token(v)
                && !site.is_empty()
                && !(r.is_rest() && r.header("authorization").starts_with("Basic "))
        })
    else {
        let regular = auth::authenticate(db, r, cookie)?;
        if let Some(actor) = &regular
            && managed(db, actor.id)?
        {
            return Err(Fault::login());
        }
        return Ok(regular);
    };
    let Some(parent) = one_cookie(r, "wpr_session").filter(|v| token(v)) else {
        return Ok(None);
    };
    let parent_hash = auth::digest(parent);
    let hash = pair(&parent_hash, secondary, site);
    let Some(actor) = auth::browser_actor(db, r, &hash)? else {
        return Ok(None);
    };
    let main = db::open(&db::site_path(root, "")?, false)?;
    let Some((identity, _)) = primary(&main, &parent_hash)? else {
        return Ok(None);
    };
    if linked(db, site, &identity)? != Some((actor.id, actor.role)) {
        return Ok(None);
    }
    Ok(Some(actor))
}

fn switch(c: &Ctx, r: &Http, identity: &str, age: i64) -> Result<axum::response::Response> {
    use axum::http::header;
    let actor = c.actor()?;
    if !auth::matches(&actor.nonce, r.body.text("_wpnonce", "")) {
        return Err(Fault::denied());
    }
    let key = r.body.required("site", 48)?;
    let site = super::subsite(c.root, key).map_err(|_| Fault::denied())?;
    let raw = auth::random();
    let hash = pair(&actor.hash, &raw, key);
    let prefix = format!("/sites/{key}");
    let scope = format!("wpr_session_{key}");
    let cookie = auth::session_cookie(
        &scope,
        &prefix,
        c.base.starts_with("https://"),
        &format!("{PREFIX}{raw}"),
        age,
    )?;
    let mut response = crate::web::redirect(&format!("{prefix}/wp-admin/"))?;
    db::atomic(&site, || {
        let (id, _) = linked(&site, key, identity)?.ok_or_else(Fault::denied)?;
        if super::archived(&site)? {
            return Err(Fault::denied());
        }
        // Reopening a child from this root session need not leave an
        // unlimited number of active sessions on disk.
        site.execute(
            "DELETE FROM sessions WHERE user_id=?1 AND token_hash NOT IN
            (SELECT token_hash FROM sessions WHERE user_id=?1 AND expires>unixepoch()
             ORDER BY expires DESC,rowid DESC LIMIT 15)",
            [id],
        )?;
        site.execute(
            "INSERT INTO sessions(token_hash,user_id,nonce,expires) VALUES(?,?,?,unixepoch()+?)",
            params![hash, id, auth::random(), age],
        )?;
        Ok(())
    })?;
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(response)
}

pub(crate) fn route(c: &Ctx, r: &Http) -> Result<axum::response::Response> {
    use crate::{
        data::esc,
        web::{html, redirect},
    };
    use axum::http::Method;
    if !c.prefix.is_empty() {
        return Err(Fault::not_found());
    }
    let Some(actor) = c.user.as_ref() else {
        return redirect("/wp-login.php");
    };
    if actor.application {
        return Err(Fault::denied());
    }
    let current = primary(c.db, &actor.hash)?;
    if r.method == Method::POST {
        let (identity, remaining) = current.ok_or_else(Fault::denied)?;
        return switch(c, r, &identity, remaining);
    }
    if !r.read() {
        return Err(Fault::not_found());
    }
    let ja = crate::users::locale(c.db, actor.id)? == "ja";
    let (lang, title, back, open, hint, empty) = if ja {
        (
            "ja",
            "参加サイト",
            "管理画面へ戻る",
            "管理画面を開く",
            "選んだサイトで現在のログインが切り替わります。メインサイトでログアウトすると、切り替え先でもログインが無効になります。",
            "現在、参加できるサイトはありません。",
        )
    } else {
        (
            "en",
            "My Sites",
            "Back to dashboard",
            "Open dashboard",
            "Switching replaces the sign-in for that site in this browser. Signing out of the primary site ends your linked access.",
            "There are no available memberships.",
        )
    };
    let mut rows = String::new();
    if let Some((identity, _)) = current {
        for (key, path) in db::all_sites(c.root)? {
            if key.is_empty() {
                continue;
            }
            let child = db::open(&path, false)?;
            if super::archived(&child)? {
                continue;
            }
            let Some((_, role)) = linked(&child, &key, &identity)? else {
                continue;
            };
            let name = esc(&db::opt(&child, "blogname", &key)?);
            let label = if ja {
                match role {
                    Role::Subscriber => "購読者",
                    Role::Contributor => "寄稿者",
                    Role::Author => "投稿者",
                    Role::Editor => "編集者",
                    Role::Administrator => continue,
                }
            } else {
                role.as_str()
            };
            let site = esc(&key);
            let nonce = esc(&actor.nonce);
            rows.push_str(&format!(r#"<li class="card"><h2>{name}</h2><p>/sites/{site}/ · {label}</p>
<form method="post" action="/wp-admin/my-sites.php"><input type="hidden" name="_wpnonce" value="{nonce}"><input type="hidden" name="site" value="{site}"><button type="submit">{open}</button></form></li>"#));
        }
    }
    let list = if rows.is_empty() {
        format!("<p>{empty}</p>")
    } else {
        format!("<p>{hint}</p><ul>{rows}</ul>")
    };
    Ok(html(format!(
        r#"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title}</title><link rel="stylesheet" href="/assets/style.css"></head><body><main class="site"><a href="/wp-admin/">{back}</a><h1>{title}</h1>{list}</main></body></html>"#
    )))
}
