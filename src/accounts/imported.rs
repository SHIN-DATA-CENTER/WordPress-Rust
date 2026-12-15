//! Offline, explicit byline transfer. The untrusted source identity never becomes
//! a login, and the importer never learns a persistent mapping to a local account.
use crate::{
    auth::{self, Role},
    clock::Clock,
    data::{link, positive},
    db,
    error::{Fault, Result},
    extensions::Registry,
    permalink, posts, users,
    web::Ctx,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) const HELP: &str = "user imported-authors SOURCE_URL | user reassign-import SOURCE_URL FROM_ID TO_ID [--include-nonpublic] [--dry-run | --apply PLAN_SHA256]";

fn source<'a>(db: &Connection, raw: &'a str) -> Result<&'a str> {
    let value = link(raw)?.trim_end_matches('/');
    if value.is_empty()
        || value.len() > 2048
        || value.contains(['?', '#'])
        || value.chars().any(char::is_control)
    {
        return Err(Fault::bad(
            "Expected the original import URL without query or fragment.",
        ));
    }
    if !db
        .prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='wxr_objects'")?
        .exists([])?
    {
        return Err(Fault::bad("No imported identities on this site."));
    }
    Ok(value)
}

fn authors(db: &Connection, source: &str) -> Result<Value> {
    let mut query = db.prepare(
        "SELECT u.ID,u.user_nicename,u.user_pass='!disabled-wxr' AND u.role='subscriber',
                a.external_id='wpr-unattributed',count(p.ID)
         FROM wxr_objects a JOIN wp_users u ON u.ID=a.local_id
         LEFT JOIN wp_posts p ON p.post_author=u.ID
         WHERE a.source=? AND a.kind='author'
         GROUP BY a.external_id,u.ID ORDER BY u.ID",
    )?;
    let items = query
        .query_map([source], |r| {
            Ok(json!({
                "local_id":r.get::<_,i64>(0)?,
                "author_slug":r.get::<_,String>(1)?,
                "disabled_subscriber":r.get::<_,bool>(2)?,
                "unattributed":r.get::<_,bool>(3)?,
                "owned_entries":r.get::<_,i64>(4)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"source":source,"authors":items}))
}

fn validate_source(db: &Connection, source: &str, id: i64) -> Result<()> {
    let identity:Option<(String,String)>=db.query_row(
        "SELECT a.external_id,u.user_login
         FROM wxr_objects a JOIN wp_users u ON u.ID=a.local_id
         WHERE a.source=?1 AND a.local_id=?2 AND a.kind='author' AND a.external_id<>'wpr-unattributed'
           AND u.user_pass='!disabled-wxr' AND u.role='subscriber'
           AND (SELECT count(*) FROM wxr_objects m WHERE m.local_id=?2 AND m.kind='author')=1
           AND NOT EXISTS(SELECT 1 FROM sessions WHERE user_id=?2)
           AND NOT EXISTS(SELECT 1 FROM app_passwords WHERE user_id=?2)
           AND NOT EXISTS(SELECT 1 FROM wp_usermeta WHERE user_id=?2 AND meta_key IN ('_wpr_reset_hash','_wpr_network_operator'))",
         params![source,id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    if let Some((external, login)) = identity
        && login
            == format!(
                "wxr-{}",
                &auth::digest(&format!("{source}\0{external}"))[..16]
            )
    {
        return Ok(());
    }
    Err(Fault::conflict(
        "Expected one uncredentialed, attributed author placeholder from this source.",
    ))
}

#[derive(Serialize)]
struct Record {
    id: i64,
    version: i64,
    kind: String,
    status: String,
    protected: bool,
    decision: &'static str,
    #[serde(skip)]
    old_path: Option<String>,
}

struct Request<'a> {
    source: &'a str,
    from: i64,
    to: i64,
    include_nonpublic: bool,
    approval: Option<&'a str>,
}

impl Request<'_> {
    fn run(&self, db: &Connection, base: &str) -> Result<Value> {
        validate_source(db, self.source, self.from)?;
        let target = users::get(db, self.to)?;
        if self.from == self.to
            || target.role < Role::Author
            || !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM wp_users WHERE ID=?1 AND user_pass GLOB '$argon2id$*'
             AND NOT EXISTS(SELECT 1 FROM wxr_objects WHERE kind='author' AND local_id=?1))",
                [self.to],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(Fault::bad(
                "Select a separate, verified native author, editor or administrator.",
            ));
        }
        let ctx = Ctx {
            root: Path::new("."),
            db,
            prefix: String::new(),
            base: base.into(),
            cookie: String::new(),
            user: None,
            post_access: None,
            registry: Registry::load(db)?,
            clock: Clock::load(db)?,
        };
        let structure = db::opt(db, "permalink_structure", "/%postname%/")?;
        // IDs, effective site and role, eligible data, statuses and versions must all
        // agree with the operator's original review. Do not log passwords or content.
        let mut sha = Sha256::new();
        sha.update(
            serde_json::to_vec(&(
                "wordpress-rust/byline-transfer-v1",
                self.source,
                base,
                db.path(),
                db::opt(db, "home", "")?,
                self.from,
                self.to,
                &target.login,
                &target.slug,
                &target.email,
                target.role.as_str(),
                self.include_nonpublic,
                &structure,
            ))
            .map_err(Fault::internal)?,
        );
        let mut query=db.prepare(
            "WITH provenance AS (
              SELECT local_id,count(*) AS mappings, max(source) AS source, max(external_id) AS external_id
              FROM wxr_objects WHERE kind='post' GROUP BY local_id
             )
             SELECT p.ID,p.version,p.post_type,p.post_status,
               EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID),
               coalesce(m.mappings=1 AND m.source=?1,0),m.external_id,
               EXISTS(SELECT 1 FROM media WHERE attachment=p.ID),
               p.post_name,p.post_title,p.post_content,p.post_excerpt,p.post_modified
             FROM wp_posts p LEFT JOIN provenance m ON m.local_id=p.ID
             WHERE p.post_author=?2 ORDER BY p.ID")?;
        let mut rows = query.query(params![self.source, self.from])?;
        let mut records = Vec::new();
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let kind: String = row.get(2)?;
            let status: String = row.get(3)?;
            let protected: bool = row.get(4)?;
            let public = (!protected)
                && (status == "publish" || kind == "attachment" && status == "inherit");
            let decision = if !row.get::<_, bool>(5)? {
                "skip_unmapped_or_ambiguous"
            } else if !ctx.registry.public(&kind)
                && !matches!(kind.as_str(), "attachment" | "wp_block" | "wp_navigation")
            {
                "skip_unregistered_type"
            } else if status == "trash" {
                "skip_trash"
            } else if kind == "attachment" && !row.get::<_, bool>(7)? {
                "skip_pending_media"
            } else if !public && !self.include_nonpublic {
                "skip_nonpublic"
            } else if posts::editable_kind(&kind) > target.role {
                "skip_requires_editor"
            } else {
                "transfer"
            };
            let old_path = if decision == "transfer"
                && kind == "post"
                && status == "publish"
                && structure.contains("%author%")
            {
                Some(permalink::relative(&ctx, &posts::get(db, "post", id)?)?)
            } else {
                None
            };
            let record = Record {
                id,
                version: row.get(1)?,
                kind,
                status,
                protected,
                decision,
                old_path,
            };
            sha.update(
                serde_json::to_vec(&(&record, &record.old_path, row.get::<_, Option<String>>(6)?))
                    .map_err(Fault::internal)?,
            );
            for col in 8..=12 {
                let bytes = row
                    .get_ref(col)?
                    .as_str()
                    .map_err(Fault::internal)?
                    .as_bytes();
                sha.update((bytes.len() as u64).to_le_bytes());
                sha.update(bytes);
            }
            records.push(record);
        }
        drop(rows);
        drop(query);
        let digest = hex::encode(sha.finalize());
        let eligible = records.iter().filter(|v| v.decision == "transfer").count();
        if let Some(reviewed) = self.approval {
            if eligible == 0 || !auth::matches(reviewed, &digest) {
                return Err(Fault::conflict(
                    "No eligible entries or the reviewed plan has changed. Run a new dry run.",
                ));
            }
            for entry in records.iter().filter(|v| v.decision == "transfer") {
                if db.execute(
                    "UPDATE wp_posts SET post_author=?,version=version+1 WHERE ID=? AND post_author=? AND version=?",
                    params![self.to,entry.id,self.from,entry.version])?!=1{
                    return Err(Fault::conflict("An entry changed. No ownership was reassigned."));
                }
                if let Some(path) = &entry.old_path {
                    permalink::remember(db, entry.id, path)?;
                }
            }
        }
        Ok(json!({
            "source":self.source,"destination":base,"from_id":self.from,"to_id":self.to,
            "target_role":target.role.as_str(),"target_slug":target.slug,
            "include_nonpublic":self.include_nonpublic,"dry_run":self.approval.is_none(),
            "eligible":eligible,"changed":if self.approval.is_some(){eligible}else{0},
            "skipped":records.len()-eligible,"records":records,"plan_sha256":digest,
        }))
    }
}

pub(super) fn command(db: &Connection, base: &str, args: &[String]) -> Result<()> {
    let result = match args {
        [sub, url] if sub == "imported-authors" => authors(db, source(db, url)?)?,
        [sub, url, from, to, flags @ ..] if sub == "reassign-import" => {
            let (include_nonpublic, flags) = match flags {
                [flag, rest @ ..] if flag == "--include-nonpublic" => (true, rest),
                _ => (false, flags),
            };
            let approval = match flags {
                [] => None,
                [one] if one == "--dry-run" => None,
                [op, hash]
                    if op == "--apply"
                        && hash.len() == 64
                        && hash.bytes().all(|c| c.is_ascii_hexdigit()) =>
                {
                    Some(hash.as_str())
                }
                _ => return Err(Fault::bad(HELP)),
            };
            let req = Request {
                source: source(db, url)?,
                from: positive(from)?,
                to: positive(to)?,
                include_nonpublic,
                approval,
            };
            let tx = Transaction::new_unchecked(
                db,
                if approval.is_none() {
                    TransactionBehavior::Deferred
                } else {
                    TransactionBehavior::Immediate
                },
            )?;
            let out = req.run(&tx, base)?;
            if approval.is_some() {
                tx.commit()?;
            } else {
                tx.rollback()?;
            }
            out
        }
        _ => return Err(Fault::bad(HELP)),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&result).map_err(Fault::internal)?
    );
    Ok(())
}
