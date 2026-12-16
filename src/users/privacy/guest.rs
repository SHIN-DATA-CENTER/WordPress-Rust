//! Reviewed, local guest-comment requests. An address supplied by an
//! unauthenticated visitor does not establish ownership. The trusted operator
//! must verify the person and *each* named row before applying a request.
use super::{
    Files, Format, MAX_ITEMS, Report,
    anonymize::{anonymous_name, receipt, record, save_receipt},
    destination, eligible, field, get, hash,
};
use crate::{
    accounts,
    auth::Role,
    data::{email, positive},
    db,
    error::{Fault, Result},
    network,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::{self, IsTerminal, Read},
    path::Path,
};

const VERSION: &str = "wpr-private-guest-comments-v1";
const USAGE: &str = "Use privacy export-guest --operator ADMIN_ID NEW_DIRECTORY [--zip] or privacy anonymize-guest --operator ADMIN_ID, followed by [--dry-run | --verified --apply PLAN_SHA256], with private guest JSON on stdin.";
const MAX_INPUT: u64 = 8192;
const MAX_ROWS: usize = 256;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    email: String,
    comment_ids: Vec<i64>,
}

fn invalid() -> Fault {
    Fault::bad(
        "Expected private JSON with one valid address and 1–256 distinct positive comment IDs.",
    )
}
fn ambiguous() -> Fault {
    Fault::conflict(
        "Unable to establish the entire reviewed guest selection. Check site, owner and scope privately.",
    )
}

fn read_request() -> Result<Request> {
    let input = io::stdin();
    if input.is_terminal() {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    input.lock().take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err(invalid());
    }
    let mut request: Request = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if !request.email.is_ascii()
        || !email(&request.email)
        || request.comment_ids.is_empty()
        || request.comment_ids.len() > MAX_ROWS
    {
        return Err(invalid());
    }
    request.email.make_ascii_lowercase();
    request.comment_ids.sort_unstable();
    if request.comment_ids[0] <= 0 || request.comment_ids.windows(2).any(|w| w[0] == w[1]) {
        return Err(invalid());
    }
    Ok(request)
}

struct Review {
    plan: String,
    files: Option<Files>,
    annotations: usize,
}
fn review(
    db: &Connection,
    req: &Request,
    binding: &str,
    base: &str,
    label: &str,
    export: Option<Format>,
) -> Result<Review> {
    // User-linked records require the account workflow. Do not silently
    // fold a guest row into that workflow, even if its email happens to match.
    if db
        .prepare("SELECT 1 FROM wp_users WHERE user_email=? COLLATE NOCASE")?
        .exists([&req.email])?
    {
        return Err(ambiguous());
    }
    let mut digest = Sha256::new();
    record(&mut digest, (VERSION, binding, label))?;
    let mut report = Report::default();
    if export.is_some() {
        report.add("about","About","Single-site guest comment report.","about-1".into(),vec![
            field("Website URL",base),
            field("Website name",db::opt(db,"blogname","")?),
            field("Scope","Only explicitly reviewed guest comments. No profile, other comments or thread context."),
        ])?;
    }
    let mut query=db.prepare(
        "SELECT comment_post_ID,comment_parent,comment_author,comment_author_email,
           comment_author_url,comment_date,comment_content,comment_approved,comment_type
         FROM wp_comments WHERE comment_ID=? AND user_id IS NULL AND comment_author_email=? COLLATE NOCASE"
    )?;
    let mut meta=db.prepare(
        "SELECT meta_id,meta_key,meta_value FROM wp_commentmeta WHERE comment_id=? ORDER BY meta_id"
    )?;
    let mut annotations = 0;
    for id in &req.comment_ids {
        let (post, parent, values) = query
            .query_row(params![id, req.email], |r| {
                let fields = (2..9)
                    .map(|i| r.get::<_, String>(i))
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, fields))
            })
            .optional()?
            .ok_or_else(ambiguous)?;
        if values[1].is_empty() || !eligible(&values[5], &values[6], &values[1], &req.email) {
            return Err(ambiguous());
        }
        record(&mut digest, (id, post, parent, &values))?;
        if export.is_some() {
            report.add(
                "comments",
                "Comments",
                "Guest contributions reviewed by ID.",
                format!("comment-{id}"),
                vec![
                    field("Comment Author", &values[0]),
                    field("Comment Author Email", &values[1]),
                    field("Comment Author URL", &values[2]),
                    field("Comment Date", &values[3]),
                    field("Comment Content", &values[4]),
                ],
            )?;
        }
        let mut notes = meta.query([id])?;
        while let Some(row) = notes.next()? {
            annotations += 1;
            if annotations > MAX_ITEMS {
                return Err(Fault::bad("Too many annotations for one review."));
            }
            record(
                &mut digest,
                (
                    id,
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ),
            )?;
        }
    }
    let files = if let Some(format) = export {
        let files = report.files(format)?;
        record(&mut digest, &files.checks)?;
        Some(files)
    } else {
        None
    };
    Ok(Review {
        plan: hex::encode(digest.finalize()),
        files,
        annotations,
    })
}

pub(super) fn command(mut db: Connection, base: &str, root: &Path, args: &[&str]) -> Result<()> {
    let (operator, target, rest) = match args {
        ["export-guest", "--operator", operator, path, rest @ ..] => {
            (positive(operator)?, Some(destination(root, path)?), rest)
        }
        ["anonymize-guest", "--operator", operator, rest @ ..] => (positive(operator)?, None, rest),
        _ => return Err(Fault::bad(USAGE)),
    };
    let (export, rest) = if target.is_some() {
        let (format, rest) = Format::parse(rest);
        (Some(format), rest)
    } else {
        (None, rest)
    };
    let approved = match rest {
        [] | ["--dry-run"] => None,
        ["--verified", "--apply", digest]
            if digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Some(digest.to_ascii_lowercase())
        }
        _ => return Err(Fault::bad(USAGE)),
    };
    let request = read_request()?;
    let mode = if target.is_none() && approved.is_some() {
        TransactionBehavior::Immediate
    } else {
        db.pragma_update(None, "query_only", true)?;
        TransactionBehavior::Deferred
    };
    let tx = db.transaction_with_behavior(mode)?;
    network::guard(&tx)?;
    let actor = get(&tx, operator)?;
    if actor.role != Role::Administrator || accounts::imported_byline(&tx, operator)? {
        return Err(Fault::denied());
    }
    if db::opt(&tx, "siteurl", "")? != base || db::opt(&tx, "home", "")? != base {
        return Err(ambiguous());
    }
    let binding = hash(
        &serde_json::to_vec(&(
            VERSION,
            args[0],
            base,
            operator,
            actor.login,
            actor.registered,
            &request.email,
            &request.comment_ids,
            &target,
        ))
        .map_err(Fault::internal)?,
    );
    if target.is_none()
        && let Some(proof) = approved.as_deref()
        && let Some(previous) = receipt(&tx, proof, &binding)?
    {
        tx.rollback()?;
        println!(
            "{}",
            json!({"action":args[0],"plan_sha256":proof,"already_applied":true,
            "previously_changed":previous,"changed":0,"dry_run":false,"files_written":0})
        );
        return Ok(());
    }
    let label = anonymous_name(&tx)?;
    let preview = review(&tx, &request, &binding, base, label, export)?;
    let mut changed = 0_i64;
    let mut files_written = 0;
    if let Some(proof) = approved.as_deref() {
        if proof != preview.plan {
            return Err(Fault::conflict(
                "The reviewed guest plan changed. No action was applied.",
            ));
        }
        if let (Some(files), Some(target)) = (&preview.files, &target) {
            tx.rollback()?;
            files_written = files.write(target)?;
        } else if target.is_none() && preview.files.is_none() {
            {
                let mut update=tx.prepare("UPDATE wp_comments SET comment_author=?,comment_author_email='',comment_author_url=''
                    WHERE comment_ID=? AND user_id IS NULL AND comment_author_email=? COLLATE NOCASE")?;
                for id in &request.comment_ids {
                    if update.execute(params![label, id, request.email])? != 1 {
                        return Err(ambiguous());
                    }
                    changed += 1;
                }
            }
            save_receipt(&tx, proof, &binding, operator, changed)?;
            tx.commit()?;
        } else {
            return Err(ambiguous());
        }
    } else {
        tx.rollback()?
    }
    println!(
        "{}",
        json!({"action":args[0],"dry_run":approved.is_none(),"plan_sha256":preview.plan,
        "already_applied":false,"eligible":request.comment_ids.len(),"retained_commentmeta":preview.annotations,
        "retains_comment_text":true,"changed":changed,"files_written":files_written})
    );
    Ok(())
}
