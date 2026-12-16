//! Scheduled publication and expiry, not an arbitrary hook runner.
//! Each site holds only its own lock. A pass is not one global transaction.
use super::{archived, print_json, site_url};
use crate::{
    db,
    error::{Fault, Result},
};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
struct Counts {
    due_posts: usize,
    expired_sessions: usize,
    expired_grants: usize,
    expired_login_limits: usize,
}

fn tick(db: &Connection, expected: Option<&str>, apply: bool) -> Result<Option<Counts>> {
    let mode = if apply {
        TransactionBehavior::Immediate
    } else {
        TransactionBehavior::Deferred
    };
    let tx = Transaction::new_unchecked(db, mode)?;
    if let Some(url) = expected
        && (db::opt(&tx, "siteurl", "")? != url || db::opt(&tx, "home", "")? != url)
    {
        return Err(Fault::conflict("Unexpected site URL for this scheduler."));
    }
    if archived(&tx)? {
        tx.rollback()?;
        return Ok(None);
    }
    // One UTC boundary per site, after acquiring the lock. Retrying can't
    // publish or increment a version twice for the same due row.
    let now: i64 = tx.query_row("SELECT unixepoch()", [], |r| r.get(0))?;
    let perform = |table: &str, predicate: &str, action: &str| -> Result<usize> {
        // All three inputs are fixed internal strings, never request values.
        if apply {
            Ok(tx.execute(&format!("{action} WHERE {predicate}"), [now])?)
        } else {
            Ok(tx.query_row(
                &format!("SELECT count(*) FROM {table} WHERE {predicate}"),
                [now],
                |r| r.get(0),
            )?)
        }
    };
    let counts = Counts {
        expired_sessions: perform("sessions", "expires<=?1", "DELETE FROM sessions")?,
        expired_grants: perform("post_grants", "expires<=?1", "DELETE FROM post_grants")?,
        expired_login_limits: perform("failed_logins", "until<=?1", "DELETE FROM failed_logins")?,
        due_posts: perform(
            "wp_posts",
            "post_status='future' AND post_date<=datetime(?1,'unixepoch')",
            "UPDATE wp_posts SET post_status='publish', version=version+1, post_modified=datetime(?1,'unixepoch')",
        )?,
    };
    if apply {
        tx.commit()?
    } else {
        tx.rollback()?
    }
    Ok(Some(counts))
}

pub(crate) fn local(db: &Connection) -> Result<usize> {
    Ok(tick(db, None, true)?.map_or(0, |n| n.due_posts))
}

#[derive(Serialize)]
struct Entry {
    slug: String,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    counts: Option<Counts>,
}
#[derive(Serialize)]
struct Pass {
    dry_run: bool,
    failures: usize,
    sites: Vec<Entry>,
}
impl Pass {
    fn outcome(&self) -> Result<()> {
        if self.failures == 0 {
            Ok(())
        } else {
            Err(Fault::conflict(
                "Scheduled jobs did not finish on every site. Check DB access, version and origin; safe to retry.",
            ))
        }
    }
}

fn sweep(root: &Path, origin: &str, apply: bool, require_main: bool) -> Result<Pass> {
    let sites = db::all_sites(root)?;
    if require_main && !sites.iter().any(|(slug, _)| slug.is_empty()) {
        return Err(Fault::conflict("No primary site in this network."));
    }
    let mut pass = Pass {
        dry_run: !apply,
        failures: 0,
        sites: vec![],
    };
    for (slug, path) in sites {
        let url = site_url(origin, &slug);
        let result = db::open(&path, false).and_then(|conn| tick(&conn, Some(&url), apply));
        // Keep SQL, paths, error text, login names and titles out of reports.
        let (state, counts) = match result {
            Ok(None) => ("archived", None),
            Ok(Some(c)) => (if apply { "processed" } else { "preview" }, Some(c)),
            Err(_) => {
                pass.failures += 1;
                ("unavailable", None)
            }
        };
        pass.sites.push(Entry {
            slug,
            state,
            counts,
        });
    }
    Ok(pass)
}

pub fn scheduled(root: &Path, origin: &str) -> Result<()> {
    sweep(root, origin, true, false)?.outcome()
}

pub(super) fn command(root: &Path, origin: &str, args: &[&str]) -> Result<()> {
    let apply = match args {
        [] | ["--dry-run"] => false,
        ["--run"] => true,
        _ => return Err(Fault::bad("Use network cron [--dry-run | --run].")),
    };
    let pass = sweep(root, origin, apply, true)?;
    print_json(&pass)?;
    pass.outcome()
}
