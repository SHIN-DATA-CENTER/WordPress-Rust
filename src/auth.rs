use crate::{
    data::{Data, slug},
    db,
    error::{Fault, Result},
    web::{Ctx, Http, ok, redirect},
};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use axum::{
    http::{HeaderValue, header},
    response::Response,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rand::RngCore;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Subscriber,
    Contributor,
    Author,
    Editor,
    Administrator,
}
impl Role {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "subscriber" => Ok(Role::Subscriber),
            "contributor" => Ok(Role::Contributor),
            "author" => Ok(Role::Author),
            "editor" => Ok(Role::Editor),
            "administrator" => Ok(Role::Administrator),
            _ => Err(Fault::bad("Unsupported role.")),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Subscriber => "subscriber",
            Role::Contributor => "contributor",
            Role::Author => "author",
            Role::Editor => "editor",
            Role::Administrator => "administrator",
        }
    }
}
#[derive(Clone)]
pub struct Actor {
    pub id: i64,
    pub name: String,
    pub role: Role,
    pub nonce: String,
    pub hash: String,
    pub application: bool,
}
impl Actor {
    pub fn require(&self, min: Role) -> Result<&Self> {
        if self.role >= min {
            Ok(self)
        } else {
            Err(Fault::denied())
        }
    }
    pub fn can_edit(&self, author: i64, status: &str) -> bool {
        self.role >= Role::Editor
            || (self.id == author
                && (self.role >= Role::Author
                    || (self.role == Role::Contributor
                        && matches!(status, "draft" | "pending" | "trash"))))
    }
}
pub fn valid_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 60
        && !slug(login).is_empty()
        && login
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-@".contains(&c))
}
pub fn random() -> String {
    let mut bytes = [0; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}
pub fn digest(v: &str) -> String {
    hex::encode(Sha256::digest(v.as_bytes()))
}
pub fn matches(a: &str, b: &str) -> bool {
    !a.is_empty() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}
pub fn hash_password(password: &str) -> Result<String> {
    if password.chars().count() < 12 || password.len() > 1024 {
        return Err(Fault::bad(
            "Use at least 12 characters and at most 1024 bytes for the password.",
        ));
    }
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|x| x.to_string())
        .map_err(Fault::internal)
}
pub fn verify(password: &str, encoded: &str) -> bool {
    if password.is_empty() || password.len() > 1024 {
        return false;
    }
    PasswordHash::new(encoded).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
    })
}
fn load_actor(db: &Connection, hash: &str, app_login: Option<&str>) -> Result<Option<Actor>> {
    let (sql, user) = if let Some(login) = app_login {
        (
            "SELECT u.ID,u.display_name,u.role,'' FROM wp_users u JOIN app_passwords a ON a.user_id=u.ID WHERE a.token_hash=?1 AND u.user_login=?2",
            login,
        )
    } else {
        (
            "SELECT u.ID,u.display_name,u.role,s.nonce FROM wp_users u JOIN sessions s ON s.user_id=u.ID WHERE s.token_hash=?1 AND s.expires>unixepoch() AND ?2=''",
            "",
        )
    };
    let row = db
        .query_row(sql, params![hash, user], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?))
        })
        .optional()?;
    let Some((id, name, role, nonce)) = row else {
        return Ok(None);
    };
    Ok(Some(Actor {
        id,
        name,
        role: Role::parse(&role)?,
        nonce,
        hash: hash.into(),
        application: app_login.is_some(),
    }))
}
pub fn authenticate(db: &Connection, r: &Http, cookie: &str) -> Result<Option<Actor>> {
    if r.is_rest()
        && let Some(basic) = r.header("authorization").strip_prefix("Basic ")
    {
        let decoded = String::from_utf8(STANDARD.decode(basic).map_err(|_| Fault::login())?)
            .map_err(|_| Fault::login())?;
        let (login, pass) = decoded.split_once(':').ok_or_else(Fault::login)?;
        let hash = digest(&pass.replace(' ', ""));
        let actor = load_actor(db, &hash, Some(login))?.ok_or_else(Fault::login)?;
        db.execute("UPDATE app_passwords SET last_used=CURRENT_TIMESTAMP WHERE token_hash=? AND (last_used IS NULL OR last_used<datetime('now','-1 day'))",[hash])?;
        return Ok(Some(actor));
    }
    let token = r
        .header("cookie")
        .split(';')
        .filter_map(|v| v.trim().split_once('='))
        .find_map(|(k, v)| (k == cookie).then_some(v));
    let Some(token) = token.filter(|s| s.len() == 64) else {
        return Ok(None);
    };
    browser_actor(db, r, &digest(token))
}

pub(crate) fn browser_actor(db: &Connection, r: &Http, hash: &str) -> Result<Option<Actor>> {
    let Some(a) = load_actor(db, hash, None)? else {
        return Ok(None);
    };
    let nonce = r.nonce();
    if r.is_rest() && nonce.is_empty() && r.read() {
        return Ok(None);
    }
    if (r.is_rest() || !r.read()) && !matches(&a.nonce, nonce) && r.path != "/wp-login.php" {
        return Err(Fault::denied());
    }
    Ok(Some(a))
}
fn cookie(c: &Ctx, token: &str, age: i64) -> Result<HeaderValue> {
    session_cookie(
        &c.cookie,
        &c.prefix,
        c.base.starts_with("https://"),
        token,
        age,
    )
}

pub(crate) fn session_cookie(
    name: &str,
    prefix: &str,
    secure: bool,
    token: &str,
    age: i64,
) -> Result<HeaderValue> {
    let secure = if secure { "; Secure" } else { "" };
    let s =
        format!("{name}={token}; Path={prefix}/; Max-Age={age}; HttpOnly; SameSite=Lax{secure}");
    HeaderValue::from_str(&s).map_err(Fault::internal)
}
/// Login/out blocks may request a return to a local public post, never an
/// arbitrary URL. Check again on POST because publication can change after GET.
pub(crate) fn return_post(c: &Ctx, d: &Data) -> Result<Option<i64>> {
    let id = d.number("wpr_return", 0).unwrap_or(0);
    if id <= 0 {
        return Ok(None);
    }
    let kind =
        c.db.query_row(
            "SELECT post_type FROM wp_posts WHERE ID=? AND post_status='publish'",
            [id],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(kind
        .is_some_and(|kind| c.registry.public(&kind))
        .then_some(id))
}

pub(crate) fn return_field(id: Option<i64>) -> String {
    id.map_or_else(String::new, |id| {
        format!(r#"<input type="hidden" name="wpr_return" value="{id}">"#)
    })
}

pub(crate) fn account_destination(c: &Ctx, id: Option<i64>, fallback: &str) -> String {
    match id {
        Some(id) => format!("{}/?p={id}", c.prefix),
        None => format!("{}{fallback}", c.prefix),
    }
}

pub fn signin(c: &Ctx, d: &Data) -> Result<Response> {
    let login = d.required("log", 254)?;
    let pwd = d.text("pwd", "");
    let user =
        c.db.query_row(
            "SELECT ID,user_pass FROM wp_users WHERE user_login=?1 OR user_email=?1",
            [login],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    let key = user
        .as_ref()
        .map(|x| x.0.to_string())
        .unwrap_or_else(|| "unknown".into());
    let limited=c.db.query_row("SELECT EXISTS(SELECT 1 FROM failed_logins WHERE account=? AND attempts>=8 AND until>unixepoch())",[&key],|r|r.get::<_,bool>(0))?;
    if limited {
        return Err(Fault::busy());
    }
    let (id, verified) = match user {
        Some((id, hash)) if verify(pwd, &hash) => (id, hash),
        _ => {
            c.db.execute("INSERT INTO failed_logins VALUES(?1,1,unixepoch()+300) ON CONFLICT(account) DO UPDATE SET attempts=CASE WHEN until<=unixepoch() THEN 1 ELSE attempts+1 END,until=CASE WHEN until<=unixepoch() THEN unixepoch()+300 ELSE until END",[&key])?;
            return Err(Fault::login());
        }
    };
    let age = if d.has("rememberme") {
        14 * 86400
    } else {
        2 * 86400
    };
    let destination = account_destination(c, return_post(c, d)?, "/wp-admin/");
    let token = random();
    let nonce = random();
    db::atomic(c.db, || {
        if !c.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM wp_users WHERE ID=? AND user_pass=?)",
            params![id, verified],
            |row| row.get::<_, bool>(0),
        )? {
            return Err(Fault::login());
        }
        c.db.execute("DELETE FROM failed_logins WHERE account=?", [key])?;
        c.db.execute(
            "INSERT INTO sessions(token_hash,user_id,nonce,expires) VALUES(?,?,?,unixepoch()+?)",
            params![digest(&token), id, nonce, age],
        )?;
        Ok(())
    })?;
    let mut out = redirect(&destination)?;
    out.headers_mut()
        .insert(header::SET_COOKIE, cookie(c, &token, age)?);
    Ok(out)
}
pub fn signout(c: &Ctx, r: &Http) -> Result<Response> {
    let a = c.actor()?;
    if a.application || !matches(&a.nonce, r.nonce()) {
        return Err(Fault::denied());
    }
    let destination = account_destination(c, return_post(c, &r.body)?, "/");
    c.db.execute("DELETE FROM sessions WHERE token_hash=?", [&a.hash])?;
    let mut out = redirect(&destination)?;
    out.headers_mut()
        .insert(header::SET_COOKIE, cookie(c, "", 0)?);
    Ok(out)
}
/// Match the browser-session scope of wp_ajax_destroy_sessions. The much
/// broader account revocation path also revokes API credentials and grants;
/// it must not be used for this operation.
pub(crate) fn destroy_sessions(c: &Ctx, r: &Http) -> Result<Response> {
    let actor = c.actor()?;
    if actor.application
        || !r.session_action()
        || !matches(&actor.nonce, r.nonce())
        || r.body.has("nonce") && !matches(&actor.nonce, r.body.text("nonce", ""))
        || r.q.has("action") && r.q.text("action", "") != "destroy-sessions"
    {
        return Err(Fault::denied());
    }
    let id = r.body.number("user_id", 0)?;
    if id < 1 {
        return Err(Fault::bad("A positive user_id is required."));
    }
    db::atomic(c.db, || {
        // A concurrent role change or sign-out invalidates a pending request.
        let current = load_actor(c.db, &actor.hash, None)?
            .filter(|a| a.id == actor.id && matches(&a.nonce, &actor.nonce))
            .ok_or_else(Fault::login)?;
        let own = current.id == id;
        if !own {
            current.require(Role::Administrator)?;
            if crate::network::operator(c.db, id)? || crate::accounts::imported_byline(c.db, id)? {
                return Err(Fault::denied());
            }
            crate::users::get(c.db, id)?;
        }
        let removed = c.db.execute(
            "DELETE FROM sessions WHERE user_id=?1 AND token_hash<>?2 AND expires>unixepoch()",
            params![id, current.hash],
        )?;
        let message = if own {
            "You are now logged out everywhere else."
        } else {
            "This user’s browser sessions have ended."
        };
        Ok(ok(
            json!({"success":true,"data":{"message":message,"removed":removed,"kept_current":own}}),
        ))
    })
}
mod applications;
pub use applications::application_passwords;
pub(crate) use applications::revoke_all as revoke_applications;
