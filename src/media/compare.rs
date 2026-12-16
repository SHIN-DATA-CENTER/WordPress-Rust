//! Compare against the same canonicalized bytes as a fresh native import, not
//! the original compressed file on disk. This code never stores an asset.
use super::{prepare, supported};
use crate::error::{Fault, Result};
use rusqlite::{Connection, params};

pub(crate) struct Check {
    pub full_match: bool,
    pub expected_sizes: usize,
    pub changed_sizes: usize,
    pub extra_sizes: usize,
}
pub(crate) fn compare(db: &Connection, id: i64, source: &[u8]) -> Result<Option<Check>> {
    let Some(mime) = supported(source) else {
        return Ok(None);
    };
    let asset = match prepare(db, source, mime, "comparison") {
        Ok(asset) => asset,
        Err(Fault(axum::http::StatusCode::BAD_REQUEST, _, _)) => return Ok(None),
        Err(e) => return Err(e),
    };
    let full_match=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM media JOIN wp_posts ON ID=attachment
        WHERE attachment=? AND post_type='attachment' AND post_mime_type=? AND width=? AND height=? AND bytes=?)",
        params![id,asset.mime,asset.full.width,asset.full.height,&asset.full.bytes],|r|r.get::<_,bool>(0))?;
    let mut labels = db.prepare("SELECT size FROM media_sizes WHERE attachment=? ORDER BY size")?;
    let mut existing = labels
        .query_map([id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<std::collections::BTreeSet<_>>>()?;
    let mut changed_sizes = 0;
    for v in &asset.variants {
        existing.remove(v.label);
        let same=db.query_row(
            "SELECT EXISTS(SELECT 1 FROM media_sizes WHERE attachment=? AND size=? AND width=? AND height=? AND bytes=?)",
            params![id,v.label,v.width,v.height,&v.bytes],|r|r.get::<_,bool>(0))?;
        changed_sizes += usize::from(!same);
    }
    Ok(Some(Check {
        full_match,
        expected_sizes: asset.variants.len(),
        changed_sizes,
        extra_sizes: existing.len(),
    }))
}
