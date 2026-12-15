//! Read-only, site-local operational checks. Do not serialize rows, paths,
//! plugin names, error messages, URLs, user identifiers or configuration.
use crate::{
    db,
    error::{Fault, Result},
    extensions, media, network, themes,
};
use rusqlite::Connection;
use serde::Serialize;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    Good,
    Recommended,
    Critical,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Test {
    SiteUrl,
    FrontPages,
    ScheduledEvents,
    ThemeFallback,
    PublicOriginals,
    PendingImports,
    ImageSizes,
    FeaturedImages,
}

#[derive(Serialize)]
pub(crate) struct Finding {
    pub test: Test,
    pub status: Status,
    pub affected: i64,
}

#[derive(Serialize)]
pub(crate) struct Info {
    pub version: &'static str,
    pub schema: i64,
    pub upload_bytes: usize,
    pub posts: i64,
    pub pages: i64,
    pub attachments: i64,
    pub users: i64,
    pub active_plugins: usize,
    pub installed_plugins: usize,
}

#[derive(Serialize)]
pub(crate) struct Report {
    pub status: Status,
    pub tests: Vec<Finding>,
    pub info: Info,
}

fn count(db: &Connection, sql: &str) -> Result<i64> {
    Ok(db.query_row(sql, [], |r| r.get(0))?)
}
fn front_pages(db: &Connection) -> Result<i64> {
    match db::opt(db, "show_on_front", "posts")?.as_str() {
        "posts" => return Ok(0),
        "page" => {}
        _ => return Ok(1),
    }
    let valid = |id: i64| -> Result<bool> {
        Ok(id>0&&db.query_row("SELECT EXISTS(SELECT 1 FROM wp_posts WHERE post_type='page' AND post_status='publish' AND ID=?)",[id],|row|row.get(0))?)
    };
    let front = db::opt(db, "page_on_front", "0")?
        .parse::<i64>()
        .unwrap_or(-1);
    let posts = db::opt(db, "page_for_posts", "0")?
        .parse::<i64>()
        .unwrap_or(-1);
    Ok(i64::from(!valid(front)?) + i64::from(posts != 0 && (posts == front || !valid(posts)?)))
}
pub(crate) fn inspect(db: &Connection, site_url: &str) -> Result<Report> {
    use Status::{Critical, Good, Recommended};
    use Test::*;
    // One deferred SQLite snapshot, no writes, no outbound requests or jobs.
    let tx = db.unchecked_transaction()?;
    network::guard(&tx)?;
    let mut tests = Vec::new();
    let mut add = |test, level, affected| {
        tests.push(Finding {
            test,
            status: if affected == 0 { Good } else { level },
            affected,
        })
    };
    let mut mismatches = 0;
    for name in ["home", "siteurl"] {
        mismatches += i64::from(db::opt(&tx, name, "")?.trim_end_matches('/') != site_url);
    }
    add(SiteUrl, Critical, mismatches);
    add(FrontPages, Critical, front_pages(&tx)?);
    add(
        ScheduledEvents,
        Critical,
        count(
            &tx,
            "SELECT COUNT(*) FROM wp_posts WHERE post_status='future' AND post_date < datetime('now','-5 minutes')",
        )?,
    );
    add(
        ThemeFallback,
        Recommended,
        i64::from(themes::active(&tx)?.slug != db::opt(&tx, "stylesheet", "paper")?),
    );
    add(
        PublicOriginals,
        Critical,
        count(
            &tx,
            "SELECT COUNT(*) FROM wp_posts p WHERE post_type='attachment' AND post_status='inherit'
             AND NOT EXISTS(SELECT 1 FROM media m WHERE m.attachment=p.ID AND length(m.bytes)>0)",
        )?,
    );
    add(PendingImports,Recommended,count(&tx,"SELECT COUNT(*) FROM wp_posts p WHERE post_type='attachment' AND post_status='private'
             AND EXISTS(SELECT 1 FROM wp_postmeta x WHERE x.post_id=p.ID AND x.meta_key='_wpr_pending_attachment')
             AND NOT EXISTS(SELECT 1 FROM media m WHERE m.attachment=p.ID AND length(m.bytes)>0)")?);
    add(
        ImageSizes,
        Recommended,
        media::subsizes::missing_count(&tx)?,
    );
    add(FeaturedImages,Recommended,count(&tx,"SELECT COUNT(*) FROM wp_posts p WHERE p.post_status='publish' AND p.featured_media<>0
             AND NOT EXISTS(SELECT 1 FROM wp_posts f JOIN media m ON m.attachment=f.ID WHERE f.ID=p.featured_media
                AND f.post_type='attachment' AND f.post_status='inherit' AND m.width>0 AND m.height>0 AND length(m.bytes)>0
                AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=f.ID))")?);
    let (active_plugins, installed_plugins) = extensions::health_counts(&tx)?;
    let info = Info {
        version: env!("CARGO_PKG_VERSION"),
        schema: db::SCHEMA_VERSION,
        upload_bytes: media::binary::LIMIT,
        posts: count(
            &tx,
            "SELECT COUNT(*) FROM wp_posts WHERE post_type='post' AND post_status='publish'",
        )?,
        pages: count(
            &tx,
            "SELECT COUNT(*) FROM wp_posts WHERE post_type='page' AND post_status='publish'",
        )?,
        attachments: count(
            &tx,
            "SELECT COUNT(*) FROM wp_posts WHERE post_type='attachment'",
        )?,
        users: count(&tx, "SELECT COUNT(*) FROM wp_users")?,
        active_plugins,
        installed_plugins,
    };
    let status = tests.iter().map(|item| item.status).max().unwrap_or(Good);
    tx.commit()?;
    Ok(Report {
        status,
        tests,
        info,
    })
}

/// Stable aggregate JSON for local monitoring. A failed inspection never
/// emits a partial report. Strict mode additionally fails on critical results.
pub fn command(db: Connection, url: &str, args: &[String]) -> Result<()> {
    let strict = match args {
        [] => false,
        [flag] if flag == "--strict" => true,
        _ => return Err(Fault::bad("Use site-health [--strict].")),
    };
    db.pragma_update(None, "query_only", true)?;
    let report = inspect(&db, url)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(Fault::internal)?
    );
    if strict && report.status == Status::Critical {
        return Err(Fault::conflict("Site Health reported critical issues."));
    }
    Ok(())
}
