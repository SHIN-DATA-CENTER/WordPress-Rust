//! Post protection is separate from account sessions. Store no plaintext
//! passwords; a successful verification grants one post for at most one hour.
use crate::{
    auth,
    data::{Data, esc},
    db,
    error::{Fault, Result},
    posts::{self, Post},
    web::{Ctx, Http, html, redirect},
};
use axum::{
    http::{HeaderValue, Method, StatusCode, header},
    response::Response,
};
use rusqlite::{Connection, OptionalExtension, params};

fn cookie_name(session: &str) -> String {
    format!("{session}_post")
}
pub fn granted(db: &Connection, session: &str, header: &str) -> Result<Option<i64>> {
    let name = cookie_name(session);
    let Some(token) = header
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(k, v)| (k == name).then_some(v))
        .filter(|v| v.len() == 64)
    else {
        return Ok(None);
    };
    Ok(db
        .query_row(
            "SELECT post_id FROM post_grants WHERE token_hash=? AND expires>unixepoch()",
            [auth::digest(token)],
            |r| r.get(0),
        )
        .optional()?)
}
pub fn update(db: &Connection, p: &Post, d: &Data) -> Result<()> {
    if !d.has("password") {
        if p.protected && (p.sticky || p.status == "private") {
            return Err(Fault::bad(
                "Clear the post password explicitly before selecting private or sticky.",
            ));
        }
        return Ok(());
    }
    let key = d.0["password"]
        .as_str()
        .ok_or_else(|| Fault::bad("Use a string for the post password."))?;
    if !matches!(p.kind.as_str(), "post" | "page")
        || !key.is_empty() && (p.sticky || p.status == "private")
    {
        return Err(Fault::bad(
            "Passwords apply only to non-sticky posts or pages that are not private.",
        ));
    }
    // Cascading deletion revokes previous grants, including on password rotation.
    db.execute("DELETE FROM post_passwords WHERE post_id=?", [p.id])?;
    if !key.is_empty() {
        let hash = auth::hash_password(key)?;
        db.execute(
            "INSERT INTO post_passwords(post_id,password_hash) VALUES(?,?)",
            params![p.id, hash],
        )?;
    }
    Ok(())
}
pub fn form(c: &Ctx, p: &Post, failed: bool) -> String {
    let warning = if failed {
        "<p role=\"alert\">Password not accepted. Try again later.</p>"
    } else {
        ""
    };
    format!(
        r#"<article class="single"><h1>Protected: {}</h1><p>This content is password protected.</p>{warning}
    <form class="card" method="post" action="{}/wp-login.php?action=postpass">
    <input type="hidden" name="post_id" value="{}"><label>Post password<input type="password" name="post_password" required maxlength="1024" autocomplete="off"></label>
    <button>View content</button></form></article>"#,
        esc(&p.title),
        c.prefix,
        p.id
    )
}
pub fn unlock(c: &Ctx, r: &Http) -> Result<Response> {
    if r.method != Method::POST {
        return Err(Fault::bad("Submit a password in the request body."));
    }
    let id = r.body.number("post_id", 0)?;
    let p = posts::by_id(c.db, id)?;
    if !p.protected || p.status != "publish" || !matches!(p.kind.as_str(), "post" | "page") {
        return Err(Fault::not_found());
    }
    let token = auth::random();
    let ok = db::atomic(c.db, || {
        let (encoded, blocked): (String, bool) = c.db.query_row(
            "SELECT password_hash,blocked_until>unixepoch() FROM post_passwords WHERE post_id=?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if blocked {
            return Err(Fault::busy());
        }
        if !auth::verify(r.body.text("post_password", ""), &encoded) {
            c.db.execute("UPDATE post_passwords SET failed_attempts=(failed_attempts+1)%5,blocked_until=CASE WHEN failed_attempts>=4 THEN unixepoch()+300 ELSE 0 END WHERE post_id=?",[id])?;
            return Ok(false);
        }
        c.db.execute(
            "UPDATE post_passwords SET failed_attempts=0,blocked_until=0 WHERE post_id=?",
            [id],
        )?;
        c.db.execute(
            "INSERT INTO post_grants(token_hash,post_id,expires) VALUES(?,?,unixepoch()+3600)",
            params![auth::digest(&token), id],
        )?;
        Ok(true)
    })?;
    if !ok {
        let mut resp = html(format!(
            "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Protected content</title><link rel=\"stylesheet\" href=\"{}/assets/style.css\"><body class=\"site\"><main>{}</main></body></html>",
            c.prefix,
            form(c, &p, true)
        ));
        *resp.status_mut() = StatusCode::FORBIDDEN;
        return Ok(resp);
    }
    let mut resp = redirect(&p.link(c)?)?;
    let secure = if c.base.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{}={token}; HttpOnly; SameSite=Lax; Path={}/; Max-Age=3600{secure}",
        cookie_name(&c.cookie),
        c.prefix
    );
    resp.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(Fault::internal)?,
    );
    Ok(resp)
}
