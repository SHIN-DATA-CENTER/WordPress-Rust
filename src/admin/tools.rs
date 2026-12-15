//! Browser WXR is deliberately narrower than the offline migration CLI.
//! Only an interactive administrator can preview content, approve an import,
//! or download the site's private export. No paths, uploads or URLs are opened.
use crate::{
    auth::{self, Actor, Role},
    error::{Fault, Result},
    web::{Ctx, Http, content, ok},
    wxr,
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

const IMPORT_LIMIT: usize = 1024 * 1024;
const REVIEW_TTL: Duration = Duration::from_secs(600);
const MAX_REVIEWS: usize = 128;

// Store only a random handle and digests in process memory. A restart,
// another preview in this session or eviction requires a fresh review.
struct Review {
    handle: String,
    scope: String,
    digest: String,
    counts: String,
    issued: Instant,
}
static REVIEWS: Mutex<VecDeque<Review>> = Mutex::new(VecDeque::new());

fn stale() -> Fault {
    Fault::conflict("The preview is no longer current. Preview the file again.")
}

fn issue(scope: String, digest: String, counts: String) -> Result<String> {
    let mut reviews = REVIEWS.lock().map_err(|_| Fault::busy())?;
    reviews.retain(|r| r.issued.elapsed() < REVIEW_TTL && r.scope != scope);
    if reviews.len() >= MAX_REVIEWS {
        reviews.pop_front();
    }
    let handle = auth::random();
    reviews.push_back(Review {
        handle: handle.clone(),
        scope,
        digest,
        counts,
        issued: Instant::now(),
    });
    Ok(handle)
}

fn take(scope: &str, digest: &str, handle: &str) -> Result<String> {
    let mut reviews = REVIEWS.lock().map_err(|_| Fault::busy())?;
    let i = reviews
        .iter()
        .position(|r| r.scope == scope && auth::matches(handle, &r.handle))
        .ok_or_else(stale)?;
    let review = reviews.remove(i).ok_or_else(stale)?;
    if review.issued.elapsed() >= REVIEW_TTL || !auth::matches(digest, &review.digest) {
        return Err(stale());
    }
    Ok(review.counts)
}

fn validate(c: &Ctx, a: &Actor, r: &Http, confirm: bool) -> Result<()> {
    // Recheck the session AND role in the same database snapshot as the work.
    let encoded: String =
        c.db.query_row(
            "SELECT u.user_pass FROM wp_users u JOIN sessions s ON s.user_id=u.ID
        WHERE s.token_hash=? AND u.ID=? AND u.role='administrator' AND s.expires>unixepoch()",
            (&a.hash, a.id),
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(Fault::denied)?;
    if confirm
        && (r.body.0.get("acknowledge").and_then(Value::as_bool) != Some(true)
            || !auth::verify(r.body.text("current_password", ""), &encoded))
    {
        return Err(Fault::denied());
    }
    Ok(())
}

fn export(c: &Ctx, a: &Actor, r: &Http) -> Result<Response> {
    let tx = c.db.unchecked_transaction()?;
    validate(c, a, r, true)?;
    let xml = wxr::export_body(c.db, &c.base)?;
    tx.commit()?;
    let mut response = content("application/xml; charset=utf-8", xml);
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"wordpress-export.xml\""),
    );
    Ok(response)
}

fn import(c: &Ctx, a: &Actor, r: &Http, apply: bool) -> Result<Response> {
    let xml = r
        .body
        .0
        .get("xml")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if xml.is_empty() || xml.len() > IMPORT_LIMIT {
        return Err(Fault::bad(
            "Choose a UTF-8 WXR file of at most 1 MiB, or use the offline importer.",
        ));
    }
    let digest = auth::digest(xml);
    let scope = auth::digest(&format!("{}\0{}\0{}", c.base, a.id, a.hash));
    let tx = Transaction::new_unchecked(c.db, TransactionBehavior::Immediate)?;
    validate(c, a, r, apply)?;
    let expected = if apply {
        Some(take(&scope, &digest, r.body.text("receipt", ""))?)
    } else {
        None
    };
    let report = wxr::import_in_transaction(
        c.db,
        &c.base,
        xml,
        None,
        !apply,
        crate::clock::Zone::load(c.db)?,
        None,
    )
    .map_err(|e| {
        // Never echo anything from the uploaded document.
        if e.0.is_client_error() {
            Fault::bad("Could not read this WXR. No records were changed.")
        } else {
            e
        }
    })?;
    let mut counts = serde_json::to_value(&report).map_err(Fault::internal)?;
    counts
        .as_object_mut()
        .ok_or_else(|| Fault::internal("invalid WXR report"))?
        .remove("dry_run");
    let fingerprint = auth::digest(&counts.to_string());
    if let Some(expected) = expected {
        // A different result since review must roll back, not silently commit.
        if expected != fingerprint {
            return Err(stale());
        }
        tx.commit()?;
        Ok(ok(json!({"applied":true,"sha256":digest,"counts":counts})))
    } else {
        tx.rollback()?;
        let receipt = issue(scope, digest.clone(), fingerprint)?;
        Ok(ok(json!({"applied":false,"sha256":digest,"counts":counts,
            "receipt":receipt, "expires_in":REVIEW_TTL.as_secs()})))
    }
}

pub(super) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    let a = c.require(Role::Administrator)?;
    if a.application
        || !auth::matches(r.header("x-wp-nonce"), &a.nonce)
        || !r.q.0.is_empty()
        || r.method != Method::POST
        || r.header("content-type").split(';').next().map(str::trim) != Some("application/json")
    {
        return Err(Fault::denied());
    }
    match (r.path.as_str(), r.body.text("intent", "")) {
        ("/wp-admin/export.php", "download") => export(c, a, r),
        ("/wp-admin/import.php", "review") => import(c, a, r, false),
        ("/wp-admin/import.php", "apply") => import(c, a, r, true),
        _ => Err(Fault::bad("Choose review, apply or download.")),
    }
}
