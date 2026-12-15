//! Account recovery is local-operator initiated. No email, webhook or external service is contacted.
mod imported;
use crate::{
    auth::{self, Role},
    data::{Data, esc},
    db,
    error::{Fault, Result},
    users,
    web::{Ctx, Http, html, redirect},
};
use axum::{
    http::{HeaderValue, Method},
    response::Response,
};
use rusqlite::{Connection, OptionalExtension, params};

pub fn revoke(db: &Connection, user: i64) -> Result<()> {
    db.execute("DELETE FROM sessions WHERE user_id=?", [user])?;
    db.execute("DELETE FROM app_passwords WHERE user_id=?", [user])?;
    db.execute("DELETE FROM wp_usermeta WHERE user_id=? AND meta_key IN ('_wpr_reset_hash','_wpr_reset_until','_wpr_network_operator')",[user])?;
    db.execute(
        "DELETE FROM failed_logins WHERE account=?",
        [user.to_string()],
    )?;
    Ok(())
}
fn id(db: &Connection, login: &str) -> Result<i64> {
    db.query_row("SELECT ID FROM wp_users WHERE user_login=?", [login], |r| {
        r.get(0)
    })
    .optional()?
    .ok_or_else(Fault::not_found)
}
pub fn issue_reset(db: &Connection, login: &str) -> Result<String> {
    let user = id(db, login)?;
    let key = auth::random();
    db::atomic(db, || {
        db.execute("DELETE FROM wp_usermeta WHERE user_id=? AND meta_key IN ('_wpr_reset_hash','_wpr_reset_until')",[user])?;
        db.execute("INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(?1,'_wpr_reset_hash',?2),(?1,'_wpr_reset_until',CAST(unixepoch()+900 AS TEXT))",params![user,auth::digest(&key)])?;
        Ok(())
    })?;
    Ok(key)
}
fn validate_reset(db: &Connection, login: &str, key: &str) -> Result<i64> {
    if key.len() != 64 || !key.bytes().all(|ch| ch.is_ascii_hexdigit()) {
        return Err(Fault::denied());
    }
    let record=db.query_row("SELECT u.ID,h.meta_value FROM wp_users u JOIN wp_usermeta h ON h.user_id=u.ID AND h.meta_key='_wpr_reset_hash'
        JOIN wp_usermeta t ON t.user_id=u.ID AND t.meta_key='_wpr_reset_until' WHERE u.user_login=? AND CAST(t.meta_value AS INTEGER)>unixepoch()",[login],
        |r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional()?.ok_or_else(Fault::denied)?;
    if !auth::matches(&record.1, &auth::digest(key)) {
        return Err(Fault::denied());
    }
    Ok(record.0)
}
fn set_hash(db: &Connection, user: i64, hash: &str) -> Result<()> {
    db.execute(
        "UPDATE wp_users SET user_pass=? WHERE ID=?",
        params![hash, user],
    )?;
    revoke(db, user)
}
fn layout(c: &Ctx, title: &str, body: &str) -> Response {
    let mut resp = html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
    <link rel="stylesheet" href="{0}/assets/style.css"><title>{title}</title></head>
    <body class="access"><main><h1>{title}</h1>{body}<a href="{0}/wp-login.php">Return to log in</a></main></body></html>"#,
        c.prefix
    ));
    resp.headers_mut()
        .insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    resp
}
pub fn login(c: &Ctx, r: &Http) -> Result<Response> {
    let post = r.method == Method::POST;
    if !post && !r.read() {
        return Err(Fault::not_found());
    }
    match r.q.text("action", "login") {
        "logout" if post => auth::signout(c, r),
        "logout" => {
            let actor = c.actor()?;
            let target = auth::return_field(auth::return_post(c, &r.q)?);
            Ok(layout(
                c,
                "Log out",
                &format!(
                    r#"<form action="{}/wp-login.php?action=logout" method="post">{target}<input type="hidden" name="_wpnonce" value="{}"><button>Confirm log out</button></form>"#,
                    c.prefix,
                    esc(&actor.nonce)
                ),
            ))
        }
        "login" if post => auth::signin(c, &r.body),
        "login" => crate::admin::login_with_return(c, auth::return_post(c, &r.q)?),
        "lostpassword" | "retrievepassword" => Ok(layout(
            c,
            "Reset your password",
            "<p>Ask your site operator for a private, single-use reset link. This development site does not send email.</p>",
        )),
        "rp" | "resetpass" => {
            let data = if post { &r.body } else { &r.q };
            let login = data.required("login", 60)?;
            let key = data.required("key", 64)?;
            validate_reset(c.db, login, key)?;
            if !post {
                let body = format!(
                    r#"<form method="post" action="{}/wp-login.php?action=resetpass">
                <input type="hidden" name="login" value="{}"><input type="hidden" name="key" value="{}">
                <label>New password<input name="pass1" type="password" autocomplete="new-password" required minlength="12"></label>
                <label>Repeat password<input name="pass2" type="password" autocomplete="new-password" required minlength="12"></label>
                <button>Set password</button></form>"#,
                    c.prefix,
                    esc(login),
                    esc(key)
                );
                return Ok(layout(c, "Choose a new password", &body));
            }
            let pwd = data.text("pass1", "");
            if !auth::matches(pwd, data.text("pass2", "")) {
                return Err(Fault::bad("Passwords do not match."));
            }
            let hash = auth::hash_password(pwd)?;
            db::atomic(c.db, || {
                let user = validate_reset(c.db, login, key)?;
                set_hash(c.db, user, &hash)
            })?;
            redirect(&format!("{}/wp-login.php?reset=success", c.prefix))
        }
        "register" => {
            if c.opt("users_can_register", "0")? != "1" || c.user.is_some() {
                return Err(Fault::denied());
            }
            if !post {
                return Ok(layout(
                    c,
                    "Create an account",
                    &format!(
                        r#"<form method="post" action="{}/wp-login.php?action=register">
                <label>Username<input name="user_login" autocomplete="username" maxlength="60" required></label>
                <label>Email<input name="user_email" type="email" required></label>
                <label>Password<input name="password" type="password" autocomplete="new-password" minlength="12" required></label><button>Create account</button></form>"#,
                        c.prefix
                    ),
                ));
            }
            let mut d = Data::default();
            d.set("username", r.body.text("user_login", ""));
            d.set("email", r.body.text("user_email", ""));
            d.set("password", r.body.text("password", ""));
            d.set("role", "subscriber");
            db::atomic(c.db, || users::create(c.db, &d))?;
            redirect(&format!("{}/wp-login.php?registered=1", c.prefix))
        }
        _ => Err(Fault::not_found()),
    }
}
pub fn command(db: &Connection, base: &str, args: &[String]) -> Result<()> {
    if args
        .first()
        .is_some_and(|v| matches!(v.as_str(), "imported-authors" | "reassign-import"))
    {
        return imported::command(db, base, args);
    }
    let secret = || {
        std::env::var("WP_USER_PASSWORD")
            .map_err(|_| Fault::bad("Set WP_USER_PASSWORD for this process only."))
    };
    match args {
        [command] if command == "list" => {
            let mut q = db.prepare("SELECT ID,user_login,role FROM wp_users ORDER BY ID")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                println!(
                    "{}\t{}\t{}",
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?
                )
            }
        }
        [command, login, email, role] if command == "create" => {
            let mut input = Data::default();
            input.set("username", login.clone());
            input.set("email", email.clone());
            input.set("role", Role::parse(role)?.as_str());
            input.set("password", secret()?);
            let user = db::atomic(db, || users::create(db, &input))?;
            println!("Created user {user}.");
        }
        [command, login] if command == "reset-link" => {
            let key = issue_reset(db, login)?;
            let query = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("action", "rp")
                .append_pair("login", login)
                .append_pair("key", &key)
                .finish();
            println!("{base}/wp-login.php?{query}");
        }
        [command, login] if command == "set-password" => {
            let hash = auth::hash_password(&secret()?)?;
            db::atomic(db, || set_hash(db, id(db, login)?, &hash))?;
            println!("Password updated; sessions, reset links and application passwords revoked.")
        }
        [command, login] if command == "revoke" => {
            db::atomic(db, || revoke(db, id(db, login)?))?;
            println!("Sessions, reset links and application passwords revoked.")
        }
        _ => {
            return Err(Fault::bad(format!(
                "user list | create LOGIN EMAIL ROLE | set-password LOGIN | reset-link LOGIN | revoke LOGIN | {}",
                imported::HELP
            )));
        }
    }
    Ok(())
}
