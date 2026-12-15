//! Reconcile missing originals after a WXR / MySQL import, without publishing them.
//!
//! Stop writers and back up first. Stage only the intended files under a private,
//! stable DIR/uploads/ tree, preserving the exact _wp_attached_file paths.
//! Limit each batch to 512 files, 10 MiB each and 64 MiB in total.
//! Run the following against the same destination WP_DATA_DIR and WP_SITE:
//!
//! ```text
//! wordpress-rust reconcile-attachments DIR --prepare https://old.example.test
//! wordpress-rust reconcile-attachments DIR --dry-run
//! wordpress-rust reconcile-attachments DIR --apply MANIFEST_SHA256
//! ```
//!
//! Review DIR/manifest.json (including the destination, mappings and file hashes)
//! and the dry run. Pass the reported digest, not a path, to apply. Hashes bind a
//! reviewed snapshot; they cannot authenticate the supplied media. Use trusted
//! local files only. Keep the directory immutable during each command.
//!
//! Old imports don't distinguish missing public originals from private or
//! password-protected ones. No status, links, featured IDs or content are
//! changed. To deliberately publish ONE reviewed original, an authorized editor
//! may use the existing authenticated POST /wp-json/wp/v2/media/{local_id}
//! with {"status":"inherit","version":CURRENT_VERSION}. This makes the file
//! public independently of its parent. Never do this for protected content.
use crate::{
    data, db,
    error::{Fault, Result},
    media, paths, wxr,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

const FORMAT: &str = "wordpress-rust/attachment-recovery-v1";
const INDEX: &str = "manifest.json";
const MAX_INDEX: u64 = 4 * 1024 * 1024;
const MAX_BATCH: usize = 64 * 1024 * 1024;
const USAGE: &str =
    "Use reconcile-attachments DIR [--prepare SOURCE_URL | --dry-run | --apply MANIFEST_SHA256].";

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    source: String,
    destination: String,
    files: Vec<Original>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Original {
    path: String,
    attachment: i64,
    local_id: i64,
    mime: String,
    bytes: usize,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    original_url: String,
    input_sha256: String,
    stored_sha256: String,
}

enum Mode<'a> {
    Prepare(&'a str),
    Dry,
    Apply(&'a str),
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn conflict() -> Fault {
    Fault::conflict("Expected one unambiguous private imported attachment per staged file.")
}

// Do not derive local paths from URLs or the manifest. Walk only the supplied
// tree, reject extra entries, and retain exactly the bytes that were checked.
fn read_uploads(root: &Path, preparing: bool) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut index = false;
    let mut uploads = false;
    for result in fs::read_dir(root)? {
        let item = result?;
        let meta = item.path().symlink_metadata()?;
        if paths::is_link(&meta) {
            return Err(Fault::bad("Linked staging paths are not supported."));
        }
        if item.file_name() == "uploads" && meta.is_dir() {
            uploads = true;
        } else if item.file_name() == INDEX && meta.is_file() && !preparing {
            index = true;
        } else {
            return Err(Fault::bad("Unexpected entry in recovery directory."));
        }
    }
    if !uploads || (!preparing && !index) {
        return Err(Fault::bad(
            "Stage files under uploads/ and run --prepare first.",
        ));
    }
    let base = paths::ordinary(&root.join("uploads"))?;
    let mut stack = vec![String::new()];
    let mut files = BTreeMap::new();
    let mut names = BTreeSet::new();
    let mut total = 0;
    while let Some(prefix) = stack.pop() {
        for result in fs::read_dir(base.join(&prefix))? {
            let item = result?;
            let name = item
                .file_name()
                .into_string()
                .map_err(|_| Fault::bad("Expected UTF-8 paths."))?;
            let path = format!("{prefix}{name}");
            let meta = item.path().symlink_metadata()?;
            if !paths::component(&name)
                || paths::is_link(&meta)
                || path.len() > 4096
                || path.split('/').count() > 32
                || !names.insert(path.to_lowercase())
                || names.len() > 4096
            {
                return Err(Fault::bad(
                    "Invalid, ambiguous or excessive recovery paths.",
                ));
            }
            let checked = paths::ordinary(&item.path())?;
            if !checked.starts_with(&base) {
                return Err(Fault::bad("File must be below the uploads directory."));
            }
            if meta.is_dir() {
                stack.push(format!("{path}/"));
            } else if meta.is_file() && files.len() < 512 {
                let limit = (MAX_BATCH - total).min(media::binary::LIMIT);
                let bytes = wxr::limited_read(&checked, limit as u64)?;
                total += bytes.len();
                files.insert(path, bytes);
            } else {
                return Err(Fault::bad(
                    "Stage at most 512 regular files per recovery batch.",
                ));
            }
        }
    }
    if files.is_empty() {
        return Err(Fault::bad("No original files were staged."));
    }
    Ok(files)
}

fn metadata(db: &Connection, id: i64, key: &str) -> Result<Option<String>> {
    let (count, value): (i64, Option<String>) = db.query_row(
        "SELECT COUNT(*),MIN(meta_value) FROM wp_postmeta WHERE post_id=? AND meta_key=?",
        params![id, key],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if count > 1 {
        return Err(conflict());
    }
    Ok(value)
}

// Attaching by a guessed numeric ID would overwrite an unrelated post when
// WordPress IDs collided at import. Check the inverse mapping across sources too.
fn inventory(db: &Connection, source: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<Manifest> {
    let source = data::link(source)?.trim_end_matches('/');
    if source.is_empty() || source.len() > 2048 || source.contains(['?', '#']) {
        return Err(Fault::bad("Expected the original site's base URL."));
    }
    if !db.table_exists(None, "wxr_objects")? {
        return Err(Fault::bad("Import the WXR or SQL records first."));
    }
    let mut mapping = BTreeMap::new();
    let mut stmt = db.prepare(
        "WITH objects AS (
           SELECT source,external_id,local_id,COUNT(*) OVER(PARTITION BY local_id) AS refs
           FROM wxr_objects WHERE kind='post'
         )
         SELECT o.external_id,o.local_id,o.refs,m.meta_value FROM objects o
         JOIN wp_postmeta m ON m.post_id=o.local_id AND m.meta_key='_wp_attached_file'
         WHERE o.source=? AND length(m.meta_value) <= 4096",
    )?;
    let mut rows = stmt.query([source])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(3)?;
        if !files.contains_key(&path) {
            continue;
        }
        let external: String = row.get(0)?;
        let old: i64 = external.parse().map_err(|_| conflict())?;
        let local: i64 = row.get(1)?;
        if old <= 0
            || old.to_string() != external
            || local <= 0
            || row.get::<_, i64>(2)? != 1
            || mapping.insert(path, (old, local)).is_some()
        {
            return Err(conflict());
        }
    }
    let mut originals = Vec::with_capacity(files.len());
    for (path, bytes) in files {
        let &(attachment, local_id) = mapping.get(path).ok_or_else(conflict)?;
        let mime =
            media::supported(bytes).ok_or_else(|| Fault::bad("Unsupported original file."))?;
        originals.push(Original {
            path: path.clone(),
            attachment,
            local_id,
            mime: mime.into(),
            bytes: bytes.len(),
            sha256: digest(bytes),
        });
    }
    let destination = db::opt(db, "home", "")?;
    if destination.is_empty() {
        return Err(Fault::conflict("The destination must have a home URL."));
    }
    Ok(Manifest {
        format: FORMAT.into(),
        source: source.into(),
        destination,
        files: originals,
    })
}

struct Pending {
    slug: String,
    alt: String,
    original_url: String,
}

fn existing_hash(db: &Connection, id: i64) -> Result<Option<String>> {
    let bytes: Option<Vec<u8>> = db
        .query_row("SELECT bytes FROM media WHERE attachment=?", [id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(bytes.map(|b| digest(&b)))
}

fn inspect(db: &Connection, item: &Original) -> Result<Option<Pending>> {
    let id = item.local_id;
    let (slug, mime): (String, String) = db
        .query_row(
            "SELECT post_name,post_mime_type FROM wp_posts
             WHERE ID=?1 AND post_type='attachment' AND post_status='private'
             AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=?1)",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(conflict)?;
    if metadata(db, id, "_wp_attached_file")?.as_deref() != Some(item.path.as_str()) {
        return Err(conflict());
    }
    let pending = metadata(db, id, "_wpr_pending_attachment")?;
    let receipt = metadata(db, id, "_wpr_recovered_attachment")?;
    match (pending, receipt, existing_hash(db, id)?) {
        (Some(original_url), None, None) if mime.is_empty() => {
            let alt = metadata(db, id, "_wp_attachment_image_alt")?.unwrap_or_default();
            if alt.len() > 4096 || !paths::component(&slug) {
                return Err(Fault::bad("Invalid attachment slug or alternative text."));
            }
            Ok(Some(Pending {
                slug,
                alt,
                original_url,
            }))
        }
        (None, Some(saved), Some(actual)) if mime == item.mime => {
            // Image re-encoding changes the digest. Check the original bytes and
            // the independently recorded stored-file digest before skipping.
            let r: Receipt = serde_json::from_str(&saved).map_err(|_| conflict())?;
            if r.input_sha256 != item.sha256 || r.stored_sha256 != actual {
                return Err(conflict());
            }
            Ok(None)
        }
        _ => Err(conflict()),
    }
}

fn restore(db: &Connection, item: &Original, pending: Pending, bytes: &[u8]) -> Result<()> {
    let id = item.local_id;
    media::import_file(db, id, &pending.slug, bytes, &pending.alt)?;
    let receipt = Receipt {
        original_url: pending.original_url,
        input_sha256: item.sha256.clone(),
        stored_sha256: existing_hash(db, id)?.ok_or_else(conflict)?,
    };
    let value = serde_json::to_string(&receipt).map_err(Fault::internal)?;
    if db.execute(
        "UPDATE wp_postmeta SET meta_key='_wpr_recovered_attachment',meta_value=?
         WHERE post_id=? AND meta_key='_wpr_pending_attachment'",
        params![value, id],
    )? != 1 || db.execute(
        "UPDATE wp_posts SET version=version+1 WHERE ID=? AND post_type='attachment' AND post_status='private'",
        [id],
    )? != 1 {
        return Err(conflict());
    }
    Ok(())
}

fn run(db: &Connection, directory: &Path, mode: Mode<'_>) -> Result<serde_json::Value> {
    #[cfg(windows)]
    if !matches!(
        std::path::absolute(directory)?.components().next(),
        Some(std::path::Component::Prefix(p))
            if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))
    ) {
        return Err(Fault::bad("Use a local staging directory."));
    }
    let root = paths::ordinary(directory)?;
    let preparing = matches!(mode, Mode::Prepare(_));
    let files = read_uploads(&root, preparing)?;
    let index = root.join(INDEX);
    let reviewed = if preparing {
        None
    } else {
        let raw = wxr::limited_read(&index, MAX_INDEX)?;
        let hash = digest(&raw);
        if let Mode::Apply(expected) = mode
            && expected != hash
        {
            return Err(Fault::conflict(
                "Manifest digest changed. Repeat the dry run.",
            ));
        }
        let saved: Manifest = serde_json::from_slice(&raw)
            .map_err(|_| Fault::bad("Malformed attachment manifest."))?;
        Some((saved, hash))
    };
    let source = match &mode {
        Mode::Prepare(source) => *source,
        _ => reviewed.as_ref().ok_or_else(conflict)?.0.source.as_str(),
    };
    let tx = Transaction::new_unchecked(
        db,
        if preparing {
            TransactionBehavior::Deferred
        } else {
            TransactionBehavior::Immediate
        },
    )?;
    let current = inventory(&tx, source, &files)?;
    if let Some((saved, _)) = &reviewed
        && saved != &current
    {
        return Err(Fault::conflict(
            "Destination, mappings or staged files changed.",
        ));
    }
    // Preflight every mapping before the first write. Decoder failures later
    // still roll the complete transaction back.
    let mut work = Vec::new();
    for item in &current.files {
        if let Some(pending) = inspect(&tx, item)? {
            work.push((item, pending));
        }
    }
    let count = work.len();
    let applied = matches!(mode, Mode::Apply(_));
    let hash = if let Some((_, hash)) = reviewed {
        for (item, pending) in work {
            restore(&tx, item, pending, &files[&item.path])?;
        }
        if applied {
            tx.commit()?;
        } else {
            tx.rollback()?;
        }
        hash
    } else {
        tx.rollback()?;
        let raw = serde_json::to_vec_pretty(&current).map_err(Fault::internal)?;
        if raw.len() as u64 > MAX_INDEX {
            return Err(Fault::bad("Prepare a smaller batch."));
        }
        paths::write_new(&index, &raw)?;
        digest(&raw)
    };
    Ok(serde_json::json!({
        "manifest_sha256": hash,
        "prepared": preparing,
        "dry_run": matches!(mode, Mode::Dry),
        "files": files.len(),
        "would_recover": if applied { 0 } else { count },
        "recovered_private": if applied { count } else { 0 },
        "already_recovered": files.len() - count,
        "published": 0
    }))
}

pub fn command(db: &Connection, args: &[String]) -> Result<()> {
    let (dir, flags) = args.split_first().ok_or_else(|| Fault::bad(USAGE))?;
    let mode = match flags {
        [] => Mode::Dry,
        [flag] if flag == "--dry-run" => Mode::Dry,
        [flag, source] if flag == "--prepare" => Mode::Prepare(source),
        [flag, hash] if flag == "--apply" => Mode::Apply(hash),
        _ => return Err(Fault::bad(USAGE)),
    };
    let report = run(db, Path::new(dir), mode)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(Fault::internal)?
    );
    Ok(())
}
