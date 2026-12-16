//! Resolve attachment inheritance only after the importer knows all ID mappings.
//! A partial source or a previously edited destination is not public proof.
use super::{Element, Fault, Import, Result, WP, children, field, integer};
use rusqlite::params;
use std::collections::{HashMap, HashSet};

pub(super) fn validate(item: Element) -> Result<()> {
    for key in [
        "post_id",
        "post_parent",
        "post_type",
        "post_password",
        "status",
    ] {
        if children(item, Some(WP), key).count() > 1 {
            return Err(Fault::bad("Ambiguous source item."));
        }
    }
    Ok(())
}

/// External IDs of attachments whose inherited visibility requires review.
/// Explicit zero parents are detached. Multiple children share one lookup.
pub(super) fn restricted(state: &Import<'_>, channel: Element) -> Result<HashSet<i64>> {
    let mut parents = HashMap::new();
    let mut children_by_parent: HashMap<i64, Vec<i64>> = HashMap::new();
    for item in children(channel, None, "item") {
        let kind = field(item, "post_type");
        if kind == "attachment" {
            let parent = integer(item, "post_parent")?;
            if parent != 0 && field(item, "status") == "inherit" {
                children_by_parent
                    .entry(parent)
                    .or_default()
                    .push(integer(item, "post_id")?);
            }
        } else if (matches!(kind.as_str(), "post" | "page") || state.registry.public(&kind))
            && field(item, "status") == "publish"
            && field(item, "post_password").is_empty()
        {
            parents.insert(integer(item, "post_id")?, kind);
        }
    }
    let mut hidden = HashSet::new();
    let mut check = state.db.prepare(
        "SELECT EXISTS(
           SELECT 1 FROM wxr_objects x JOIN wp_posts p ON p.ID=x.local_id
            WHERE x.source=? AND x.kind='post' AND x.external_id=?
              AND p.post_type=? AND p.post_status='publish'
              AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)
         )",
    )?;
    for (parent, attachments) in children_by_parent {
        let permitted = if let Some(kind) = parents.get(&parent) {
            check.query_row(params![state.source, parent.to_string(), kind], |row| {
                row.get::<_, bool>(0)
            })?
        } else {
            false
        };
        if !permitted {
            hidden.extend(attachments);
        }
    }
    Ok(hidden)
}
