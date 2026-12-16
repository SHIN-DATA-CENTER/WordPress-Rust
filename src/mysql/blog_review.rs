//! Network import is always an explicit two-stage CLI operation. Its digest
//! controls selection and writes; it isn't an authenticity proof of the dump.
use super::{Options, Report};
use crate::{
    auth, db,
    error::{Fault, Result},
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

pub(super) fn plan(
    db: &Connection,
    base: &str,
    source: &str,
    sql: &str,
    blog: u32,
    options: &Options,
    report: &Report,
) -> Result<String> {
    let file: String = db.query_row("PRAGMA database_list", [], |row| row.get(2))?;
    if file.is_empty() || db::opt(db, "siteurl", "")? != base || db::opt(db, "home", "")? != base {
        return Err(Fault::conflict(
            "Network imports require a persistent local site matching the configured origin and path.",
        ));
    }
    let mut counts = serde_json::to_value(report).map_err(Fault::internal)?;
    counts["content"]["dry_run"] = serde_json::json!(true);
    let context = (
        "wordpress-rust/network-blog-selection-v1",
        blog,
        options.prefix.unwrap_or("wp_"),
        options.settings,
        options.source_permalinks,
        options.uploads,
        file,
        base,
        source,
        auth::digest(sql),
        counts,
    );
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&context).map_err(Fault::internal)?);
    let mut stmt=db.prepare("SELECT w.kind,w.external_id,w.local_id,p.post_type,p.post_status,p.post_name,p.post_author,
        p.post_parent,p.version,m.bytes FROM wxr_objects w
        LEFT JOIN wp_posts p ON w.kind='post' AND p.ID=w.local_id LEFT JOIN media m ON m.attachment=p.ID
        WHERE w.source=?1 ORDER BY w.kind,w.external_id")?;
    let mut rows = stmt.query([source])?;
    let mut seen = 0;
    while let Some(row) = rows.next()? {
        let kind = row.get::<_, String>(0)?;
        if kind == "post" {
            seen += 1
        }
        let media = row.get_ref(9)?;
        let digest = match media {
            rusqlite::types::ValueRef::Blob(bytes) => Some(hex::encode(Sha256::digest(bytes))),
            rusqlite::types::ValueRef::Null => None,
            _ => return Err(Fault::conflict("Unexpected stored media.")),
        };
        hash.update(
            serde_json::to_vec(&(
                kind,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, Option<i64>>(8)?,
                digest,
            ))
            .map_err(Fault::internal)?,
        );
    }
    if seen == 0 {
        return Err(Fault::conflict("No mapped network posts found."));
    }
    Ok(hex::encode(hash.finalize()))
}
