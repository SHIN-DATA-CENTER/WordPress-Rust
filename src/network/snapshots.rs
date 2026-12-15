//! Per-site online SQLite snapshots, not a distributed point-in-time transaction.
use crate::{
    db,
    error::{Fault, Result},
};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

const MANIFEST: &str = "network-backup.json";
const FORMAT: &str = "wordpress-rust/site-set-v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    slug: String,
    sha256: String,
    bytes: u64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    sites: Vec<Item>,
}

fn check(db: &Connection) -> Result<()> {
    let answer: String = db.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if answer != "ok" || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(Fault::conflict("Database consistency check failed."));
    }
    Ok(())
}

pub(super) fn check_all(root: &Path) -> Result<()> {
    let all = db::all_sites(root)?;
    if all.is_empty() {
        return Err(Fault::bad("There are no sites to verify."));
    }
    for (key, path) in &all {
        let db = db::open(path, false)?;
        check(&db)?;
        println!("{}: OK", if key.is_empty() { "/" } else { key });
    }
    Ok(())
}

fn checksum(path: &Path) -> Result<Item> {
    if !path.symlink_metadata()?.is_file() {
        return Err(Fault::bad("A backup entry must be a regular file."));
    }
    let mut digest = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut bytes = 0;
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        digest.update(&chunk[..n]);
    }
    Ok(Item {
        slug: String::new(),
        sha256: hex::encode(digest.finalize()),
        bytes,
    })
}

fn create_private(target: &Path) -> Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    Ok(opts.open(target)?)
}

pub(super) fn backup(root: &Path, out: &Path) -> Result<()> {
    let all = db::all_sites(root)?;
    if all.is_empty() {
        return Err(Fault::bad("There are no sites to back up."));
    }
    let dir = fs::DirBuilder::new();
    #[cfg(unix)]
    let dir = {
        use std::os::unix::fs::DirBuilderExt;
        let mut private = dir;
        private.mode(0o700);
        private
    };
    dir.create(out).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            Fault::conflict("Choose a new backup directory.")
        } else {
            e.into()
        }
    })?;
    let mut sites = Vec::with_capacity(all.len());
    for (slug, path) in &all {
        let source = db::open(path, false)?;
        let target = db::site_path(out, slug)?;
        drop(create_private(&target)?);
        source.backup(rusqlite::MAIN_DB, &target, None)?;
        {
            // A single database file is the entire transferable snapshot.
            let copy = db::open(&target, false)?;
            copy.pragma_update(None, "journal_mode", "DELETE")?;
            check(&copy)?;
        }
        let mut item = checksum(&target)?;
        item.slug = slug.clone();
        sites.push(item);
    }
    if db::all_sites(root)? != all {
        return Err(Fault::conflict(
            "The network changed during backup. Use a new directory and retry.",
        ));
    }
    let manifest = Manifest {
        format: FORMAT.into(),
        sites,
    };
    let mut file = create_private(&out.join(MANIFEST))?;
    file.write_all(&serde_json::to_vec_pretty(&manifest).map_err(Fault::internal)?)?;
    file.sync_all()?;
    drop(file);
    verify(out)
}

pub(super) fn verify(root: &Path) -> Result<()> {
    let path = root.join(MANIFEST);
    if !root.symlink_metadata()?.is_dir()
        || !path.symlink_metadata()?.is_file()
        || path.metadata()?.len() > 8 * 1024 * 1024
    {
        return Err(Fault::bad("Expected a backup directory and manifest."));
    }
    let manifest: Manifest = serde_json::from_slice(&fs::read(&path)?)
        .map_err(|_| Fault::bad("Invalid network backup manifest."))?;
    let sites = db::all_sites(root)?;
    if manifest.format != FORMAT
        || sites.is_empty()
        || sites.len() != manifest.sites.len()
        || fs::read_dir(root)?.count() != sites.len() + 1
    {
        return Err(Fault::conflict("Unexpected network backup file set."));
    }
    for (item, (slug, path)) in manifest.sites.iter().zip(sites.iter()) {
        let computed = checksum(path)?;
        if item.slug != *slug || item.sha256 != computed.sha256 || item.bytes != computed.bytes {
            return Err(Fault::conflict(
                "Network backup checksum or site list mismatch.",
            ));
        }
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.pragma_update(None, "trusted_schema", false)?;
        check(&db)?;
    }
    println!("Verified {} network database(s).", sites.len());
    Ok(())
}
