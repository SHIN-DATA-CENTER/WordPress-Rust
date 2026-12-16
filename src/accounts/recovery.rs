//! Optional, private mail-capture sink for a test system. No mail transport,
//! third-party API, external URL or public directory participates in recovery.
use super::{reset_url, save_reset};
use crate::{
    admin::access::Screen,
    auth,
    data::email,
    db,
    error::{Fault, Result},
    network, paths,
    web::{Ctx, Http},
};
use axum::{http::Method, response::Response};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// A single service process owns the dedicated local folder. Entries include
/// live, short-lived secrets; even expired drafts are never auto-deleted.
pub(crate) struct Outbox {
    directory: PathBuf,
    gate: Mutex<()>,
}
const MAX_FILES: usize = 64;
const MAX_ACTIVE: i64 = 12;

fn local_dir(raw: &Path, root: &Path) -> Result<PathBuf> {
    if !raw.is_absolute() {
        return Err(Fault::bad("Choose an absolute private recovery directory."));
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(raw.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        {
            return Err(Fault::bad("Use a local disk for recovery drafts."));
        }
    }
    let dir = paths::ordinary(raw)?;
    let data = paths::ordinary(root)?;
    if !data.is_dir() || !dir.is_dir() || data.starts_with(&dir) || dir.starts_with(&data) {
        return Err(Fault::bad(
            "Keep the recovery directory separate from site data.",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(&dir)?.permissions().mode() & 0o077 != 0 {
            return Err(Fault::bad("Use a private mode 0700 recovery directory."));
        }
    }
    Ok(dir)
}
impl Outbox {
    pub(crate) fn new(raw: &Path, root: &Path) -> Result<Self> {
        Ok(Self {
            directory: local_dir(raw, root)?,
            gate: Mutex::new(()),
        })
    }

    fn capture(&self, c: &Ctx, identity: &str) -> Result<()> {
        let who = identity.trim();
        if !auth::valid_login(who) && !email(who) {
            return Ok(());
        }
        let _guard = self.gate.lock().map_err(|_| Fault::busy())?;
        let dir = local_dir(&self.directory, c.root)?;
        if dir != self.directory || fs::read_dir(&dir)?.take(MAX_FILES).count() >= MAX_FILES {
            return Ok(());
        }
        db::atomic(c.db, || {
            // Never let a web request choose a delivery address or select a
            // different record by entering a login that is another user's email.
            let account =
                c.db.query_row(
                    "SELECT ID,user_login,user_email FROM wp_users
                 WHERE (user_login=?1 OR user_email=?1) AND user_pass GLOB '$argon2id$*'
                   AND 1=(SELECT count(*) FROM wp_users WHERE user_login=?1 OR user_email=?1)",
                    [who],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?;
            let Some((user, login, to)) = account else {
                return Ok(());
            };
            if !auth::valid_login(&login) || !email(&to) || network::operator(c.db, user)? {
                return Ok(());
            }
            // One unexpired link per user, including links from the operator.
            // The operator can still explicitly replace a lost capture.
            let (active,pending)=c.db.query_row("SELECT COUNT(*),COUNT(CASE WHEN user_id=? THEN 1 END)
                 FROM wp_usermeta WHERE meta_key='_wpr_reset_until' AND CAST(meta_value AS INTEGER)>unixepoch()",
                 [user],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?)))?;
            if active >= MAX_ACTIVE || pending > 0 {
                return Ok(());
            }
            let key = auth::random();
            save_reset(c.db, user, &key)?;
            let expires:i64=c.db.query_row("SELECT CAST(meta_value AS INTEGER) FROM wp_usermeta WHERE user_id=? AND meta_key='_wpr_reset_until'",[user],|r|r.get(0))?;
            let subject = if c.opt("WPLANG", "en_US")? == "ja" {
                "パスワードの再設定"
            } else {
                "Reset your password"
            };
            let draft = json!({"type":"wpr-local-reset-v1","local_only":true,"to":to,"subject":subject,
                "reset_url":reset_url(&c.base,&login,&key),"expires_unix":expires});
            // Failure rolls back token creation. A process crash before COMMIT
            // can leave an incomplete or inactive draft, never a different key.
            let bytes = serde_json::to_vec_pretty(&draft).map_err(Fault::internal)?;
            paths::write_new(&dir.join(format!("reset-{}.json", auth::random())), &bytes)
        })
    }
}

pub(super) fn request(c: &Ctx, r: &Http, screen: Screen, outbox: Option<&Outbox>) -> Response {
    let t = |s| screen.t(s);
    let title = "Reset your password";
    let Some(outbox) = outbox else {
        return screen.layout(c,title,&format!("<p>{}</p>",t("Ask your site operator for a private, single-use reset link. This development site does not send email.")));
    };
    if r.method == Method::POST {
        // Account eligibility, local paths and filesystem failures must not
        // be disclosed in this public response, nor written to request logs.
        if outbox.capture(c, r.body.text("user_login", "")).is_err() {
            eprintln!("Recovery capture unavailable. Check the private outbox and site storage.");
        }
        return screen.layout(c,title,&format!("<p role=\"status\">{}</p>",t("If eligible, a local reset draft may be available to your site operator. No email is sent.")));
    }
    screen.layout(
        c,
        title,
        &format!(
            r#"<form method="post" action="{}/wp-login.php?action=lostpassword">
<p>{}</p><label>{}<input name="user_login" maxlength="254" autocomplete="username" required></label>
<button type="submit">{}</button></form>"#,
            c.prefix,
            t("Only your site operator can retrieve the private draft. No email is sent."),
            t("Username or email"),
            t("Request password reset")
        ),
    )
}
