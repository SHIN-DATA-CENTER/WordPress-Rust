//! Limited, operator-reviewed comment identity removal. This is not account
//! deletion, email matching, plugin erasure, or a general data purge.
use super::{MAX_ITEMS, eligible, get, hash};
use crate::{
    accounts,
    auth::Role,
    data::positive,
    db,
    error::{Fault, Result},
    network,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

const USAGE: &str = "Use privacy anonymize-comments USER_ID --operator ADMIN_ID [--request REQUEST_ID] [--dry-run | --apply PLAN_SHA256].";
const VERSION: &str = "wpr-comment-identity-v1";

pub(super) fn record(digest: &mut Sha256, value: impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(&value).map_err(Fault::internal)?;
    digest.update((bytes.len() as u64).to_be_bytes());
    digest.update(bytes);
    Ok(())
}

struct Plan {
    digest: String,
    label: &'static str,
    targets: Vec<i64>,
    withheld: usize,
    metadata: usize,
}
fn review(db: &Connection, binding: &str, subject: i64, email: &str) -> Result<Plan> {
    let label = anonymous_name(db)?;
    let mut digest = Sha256::new();
    record(&mut digest, (VERSION, binding, label))?;
    let mut targets = Vec::new();
    let mut withheld = 0;
    let mut q = db.prepare(
        "SELECT comment_ID,comment_post_ID,comment_parent,comment_author,comment_author_email,
              comment_author_url,comment_date,comment_content,comment_approved,comment_type
            FROM wp_comments WHERE user_id=? ORDER BY comment_ID",
    )?;
    let mut rows = q.query([subject])?;
    while let Some(row) = rows.next()? {
        if targets.len() + withheld >= MAX_ITEMS {
            return Err(Fault::bad(
                "Too many linked comments for one private review.",
            ));
        }
        let id = row.get::<_, i64>(0)?;
        let values = (3..10)
            .map(|i| row.get::<_, String>(i))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let ok = eligible(&values[5], &values[6], &values[1], email);
        record(
            &mut digest,
            (
                id,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                &values,
                ok,
            ),
        )?;
        if ok {
            targets.push(id)
        } else {
            withheld += 1;
        }
    }
    let mut q=db.prepare("SELECT m.meta_id,m.comment_id,m.meta_key,m.meta_value FROM wp_commentmeta m
                JOIN wp_comments c ON c.comment_ID=m.comment_id WHERE c.user_id=? ORDER BY m.meta_id")?;
    let mut rows = q.query([subject])?;
    let mut metadata = 0;
    while let Some(row) = rows.next()? {
        if metadata >= MAX_ITEMS {
            return Err(Fault::bad(
                "Too many comment annotations for one private review.",
            ));
        }
        metadata += 1;
        record(
            &mut digest,
            (
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ),
        )?;
    }
    Ok(Plan {
        digest: hex::encode(digest.finalize()),
        label,
        targets,
        withheld,
        metadata,
    })
}

pub(super) fn receipt(db: &Connection, proof: &str, binding: &str) -> Result<Option<i64>> {
    if !db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='wpr_comment_privacy_receipts')",[],|r|r.get::<_,bool>(0))?{
        return Ok(None)
    }
    Ok(db
        .query_row(
            "SELECT changed FROM wpr_comment_privacy_receipts WHERE plan_sha256=? AND binding=?",
            params![proof, binding],
            |r| r.get(0),
        )
        .optional()?)
}

pub(super) fn save_receipt(
    tx: &Connection,
    proof: &str,
    binding: &str,
    operator: i64,
    changed: i64,
) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS wpr_comment_privacy_receipts(
               plan_sha256 TEXT PRIMARY KEY,binding TEXT NOT NULL,operator_id INTEGER NOT NULL,
               changed INTEGER NOT NULL,completed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)",
    )?;
    tx.execute("INSERT INTO wpr_comment_privacy_receipts(plan_sha256,binding,operator_id,changed) VALUES(?,?,?,?)",
                params![proof,binding,operator,changed])?;

    Ok(())
}

pub(super) fn anonymous_name(db: &Connection) -> Result<&'static str> {
    let label = if db::opt(db, "WPLANG", "en_US")? == "ja" {
        "匿名"
    } else {
        "Anonymous"
    };

    Ok(label)
}

pub(super) fn command(mut conn: Connection, base: &str, args: &[&str]) -> Result<()> {
    let [subject, "--operator", operator, rest @ ..] = args else {
        return Err(Fault::bad(USAGE));
    };
    let subject = positive(subject)?;
    let operator = positive(operator)?;
    let (request, rest) = super::requests::split(rest);
    let approval = match rest {
        [] | ["--dry-run"] => None,
        ["--apply", proof] if proof.len() == 64 && proof.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Some(proof.to_ascii_lowercase())
        }
        _ => return Err(Fault::bad(USAGE)),
    };
    let mode = if approval.is_some() {
        TransactionBehavior::Immediate
    } else {
        conn.pragma_update(None, "query_only", true)?;
        TransactionBehavior::Deferred
    };
    let tx = conn.transaction_with_behavior(mode)?;
    network::guard(&tx)?;
    let actor = get(&tx, operator)?;
    if actor.role != Role::Administrator || accounts::imported_byline(&tx, operator)? {
        return Err(Fault::denied());
    }
    let account = get(&tx, subject)?;
    if accounts::imported_byline(&tx, subject)? {
        return Err(Fault::conflict(
            "An imported byline is not a verified local account.",
        ));
    }
    let binding = hash(
        &serde_json::to_vec(&(
            VERSION,
            base,
            db::opt(&tx, "siteurl", "")?,
            operator,
            actor.login,
            actor.registered,
            subject,
            account.login,
            account.registered,
            &account.email,
        ))
        .map_err(Fault::internal)?,
    );
    let claim = super::requests::Claim {
        id: request,
        owner: subject,
        operator,
        action: "anonymize-comments",
    };
    let already = if request.is_some() {
        claim.review(&tx, base, approval.as_deref())?
    } else if let Some(proof) = approval.as_deref() {
        receipt(&tx, proof, &binding)?
    } else {
        None
    };
    if let (Some(proof), Some(previous)) = (approval.as_deref(), already) {
        // A retry never applies the old consent to comments added since then.
        tx.rollback()?;
        println!(
            "{}",
            json!({"action":"anonymize-comments","plan_sha256":proof,"already_applied":true,
          "previously_changed":previous,"changed":0,"dry_run":false})
        );
        return Ok(());
    }
    let mut plan = review(&tx, &binding, subject, &account.email)?;
    plan.digest = claim.digest(plan.digest);
    let mut changed = 0;
    if let Some(proof) = approval.as_deref() {
        if proof != plan.digest {
            return Err(Fault::conflict(
                "Review changed. No comment identities were removed; run a fresh dry run.",
            ));
        }
        if !plan.targets.is_empty() {
            {
                let mut update=tx.prepare("UPDATE wp_comments SET user_id=NULL,comment_author=?,comment_author_email='',comment_author_url=''
                    WHERE comment_ID=? AND user_id=?")?;
                for id in &plan.targets {
                    if update.execute(params![plan.label, id, subject])? != 1 {
                        return Err(Fault::conflict("The reviewed comment set changed."));
                    }
                    changed += 1;
                }
            }
            save_receipt(&tx, proof, &binding, operator, changed)?;
        }
        claim.complete(&tx, proof, changed)?;
        tx.commit()?;
    } else {
        tx.rollback()?;
    }
    println!(
        "{}",
        json!({"action":"anonymize-comments","plan_sha256":plan.digest,"account_id":subject,
        "dry_run":approval.is_none(),"already_applied":false,"eligible":plan.targets.len(),"withheld":plan.withheld,
        "retained_commentmeta":plan.metadata,"retains_comment_text":true,"changed":changed})
    );
    Ok(())
}
