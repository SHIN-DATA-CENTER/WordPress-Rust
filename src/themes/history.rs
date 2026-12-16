//! Inspect and recover a previously installed, trusted package. No download,
//! extraction, source evaluation or cross-site reads are involved.
use super::{Fault, KEY, Package, Result, Value, auth, builtin, db, json, review, valid_slug};
use rusqlite::Connection;

fn identify(slug: &str) -> Result<()> {
    if !valid_slug(slug) || builtin(slug) {
        return Err(Fault::bad("Invalid custom theme slug."));
    }
    Ok(())
}
fn describe(slug: &str, raw: &str) -> Result<Value> {
    if raw.is_empty() {
        return Err(Fault::not_found());
    }
    let package = Package::parse(raw)?;
    if package.slug != slug {
        return Err(Fault::bad("Theme identity mismatch."));
    }
    let inventory = package.review()?;
    let placeholder_count = inventory["patterns"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["placeholders"].as_u64())
        .sum::<u64>();
    // Compare the bytes actually used to address the current assets. A package
    // installed by an older build may normalize differently under this one.
    Ok(json!({"name":package.name,"version":package.version,
        "revision":auth::digest(raw),"normalized_revision":inventory["revision"],
        "browser_script":inventory["browser_script"],"stylesheet":inventory["stylesheet"],
        "templates":package.templates.len(),"parts":package.parts.len(),"assets":package.assets.len(),
        "patterns":package.patterns.len(),"placeholders":placeholder_count}))
}
pub(crate) fn history(db: &Connection, slug: &str) -> Result<Value> {
    identify(slug)?;
    // Read both packages and the activation pointer from one SQLite snapshot.
    let (raw,previous,selected):(String,String,String)=db.query_row(
        "SELECT COALESCE((SELECT option_value FROM wp_options WHERE option_name=?1),''),
                COALESCE((SELECT option_value FROM wp_options WHERE option_name=?2),''),
                COALESCE((SELECT option_value FROM wp_options WHERE option_name='stylesheet'),'paper')",
        [format!("{KEY}{slug}"),format!("wpr_theme_backup:{slug}")],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?;
    let current = describe(slug, &raw)?;
    let (restore, invalid) = if previous.is_empty() || raw == previous {
        (Value::Null, false)
    } else {
        match describe(slug, &previous) {
            Ok(v) => (v, false),
            Err(_) => (Value::Null, true),
        }
    };
    Ok(
        json!({"stylesheet":slug,"active":slug==selected,"current":current,"previous":restore,
        "invalid_previous":invalid}),
    )
}

pub(super) struct Check<'a> {
    pub current: &'a str,
    pub restore: &'a str,
    pub active: Option<bool>,
}
pub(super) fn swap(db: &Connection, slug: &str, guard: Option<Check<'_>>) -> Result<()> {
    identify(slug)?;
    db::atomic(db, || {
        let backup = format!("wpr_theme_backup:{slug}");
        let old = db::opt(db, &backup, "")?;
        if old.is_empty() || Package::parse(&old)?.slug != slug {
            return Err(Fault::not_found());
        }
        let key = format!("{KEY}{slug}");
        let now = db::opt(db, &key, "")?;
        if let Some(expected) = guard {
            if now.is_empty() || Package::parse(&now)?.slug != slug {
                return Err(Fault::not_found());
            }
            review::check(Some(expected.current), &auth::digest(&now))?;
            review::check(Some(expected.restore), &auth::digest(&old))?;
            if now == old {
                return Err(Fault::conflict("There is no distinct earlier package."));
            }
            if let Some(active) = expected.active
                && (db::opt(db, "stylesheet", "paper")? == slug) != active
            {
                return Err(Fault::conflict(
                    "The active theme changed. Review the packages again.",
                ));
            }
        }
        db::set(db, &key, &old)?;
        db::set(db, &backup, &now)
    })
}
pub(crate) fn checked_rollback(
    db: &Connection,
    slug: &str,
    current: &str,
    restore: &str,
    active: bool,
) -> Result<()> {
    swap(
        db,
        slug,
        Some(Check {
            current,
            restore,
            active: Some(active),
        }),
    )
}
