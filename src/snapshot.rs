//! Offline native single-site snapshot verification and guarded restoration.
//! Only trusted, standalone backup files of the current schema are accepted.
//! No runtime settings, connection strings or user data in the printed plan.
use crate::{
    db,
    error::{Fault, Result},
    paths,
};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use url::Url;

const VERSION: &str = "wordpress-rust/single-site-restore-v1";

#[derive(Serialize, PartialEq, Eq)]
struct Catalog {
    users: u64,
    posts: u64,
    comments: u64,
    revisions: u64,
    files: u64,
    terms: u64,
    assignments: u64,
    postmeta: u64,
}

#[derive(Serialize, Default, PartialEq, Eq)]
struct Expire {
    sessions: u64,
    application_passwords: u64,
    post_grants: u64,
    reset_markers: u64,
    network_roles: u64,
    network_memberships: u64,
}

#[derive(Serialize)]
pub(crate) struct Snapshot {
    pub(crate) sha256: String,
    pub(crate) bytes: u64,
    schema: i64,
    catalog: Catalog,
    expire_on_restore: Expire,
    pub(crate) archived: bool,
    pub(crate) root_site: bool,
}
fn stale() -> Fault {
    Fault::conflict("Backup bytes or standalone file status changed; inspect the source again.")
}
fn wrong() -> Fault {
    Fault::bad("Expected an intact, standalone native backup matching this runtime's schema.")
}
// Reject UNC and device namespaces before querying the filesystem on Windows.
// Operators must still choose a trusted local disk, not a mapped network drive.
pub(crate) fn local(name: &str) -> Result<&Path> {
    let path = Path::new(name);
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if let Some(Component::Prefix(prefix)) = path.components().next()
            && !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        {
            return Err(Fault::bad("Use a local drive path for snapshots."));
        }
    }
    if path
        .file_name()
        .and_then(|v| v.to_str())
        .is_none_or(|v| !paths::component(v))
    {
        return Err(Fault::bad("Choose a direct local snapshot path."));
    }
    Ok(path)
}

fn standalone(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if paths::is_link(&meta) || !meta.is_file() || meta.len() < 512 {
        return Err(wrong());
    }
    no_sidecars(path)
}
fn no_sidecars(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut neighbor = path.as_os_str().to_owned();
        neighbor.push(suffix);
        match fs::symlink_metadata(neighbor) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => {
                return Err(Fault::bad(
                    "Use a closed standalone backup, not an active database or a file with sidecars.",
                ));
            }
        }
    }
    Ok(())
}

fn transfer(path: &Path, mut target: Option<&mut fs::File>) -> Result<(String, u64)> {
    standalone(path)?;
    let mut source = fs::File::open(path)?;
    let bytes = source.metadata()?.len();
    let mut reader = (&mut source).take(bytes);
    let mut digest = Sha256::new();
    let mut buf = [0_u8; 65536];
    let mut count = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(file) = &mut target {
            file.write_all(&buf[..n])?
        }
        digest.update(&buf[..n]);
        count += n as u64;
    }
    if count != bytes || source.metadata()?.len() != bytes {
        return Err(stale());
    }
    standalone(path)?;
    Ok((hex::encode(digest.finalize()), bytes))
}

fn read_snapshot(path: &Path) -> Result<Connection> {
    // An immutable URI is appropriate ONLY for operator-provided closed
    // snapshots. Do not use this connection mode on an installed site.
    standalone(path)?;
    let mut url = Url::from_file_path(path).map_err(|_| wrong())?;
    if url.has_host() {
        return Err(wrong());
    }
    url.set_query(Some("mode=ro&immutable=1"));
    let db = Connection::open_with_flags(
        url.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    Ok(db)
}

// Use the *same* schema builder as installation. The optional import maps,
// redirect and audit tables can coexist with the mandatory native objects.
// DDL is read as text, never copied into or executed on the reference.
fn required_schema(source: &Connection) -> Result<()> {
    let reference = Connection::open_in_memory()?;
    db::create_schema(&reference)?;
    let mut definitions=reference.prepare(
        "SELECT type,name,sql FROM sqlite_schema WHERE sql IS NOT NULL AND name NOT GLOB 'sqlite_*' ORDER BY type,name"
    )?;
    let mut existing = source.prepare("SELECT sql FROM sqlite_schema WHERE type=? AND name=?")?;
    let mut rows = definitions.query([])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let name: String = row.get(1)?;
        let expected: String = row.get(2)?;
        let found: String = existing.query_row([kind, name], |r| r.get(0))?;
        if expected.split_whitespace().ne(found.split_whitespace()) {
            return Err(wrong());
        }
    }
    Ok(())
}

fn root_site(db: &Connection) -> Result<bool> {
    let home = db::opt(db, "home", "")?;
    if home != db::opt(db, "siteurl", "")? {
        return Ok(false);
    }
    Ok(crate::web::App::new(PathBuf::new(), &home, None).is_ok_and(|app| app.origin == home))
}

fn counts(db: &Connection) -> Result<(Catalog, Expire)> {
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, u64>(0));
    if db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != db::SCHEMA_VERSION
        || count("SELECT COUNT(*) FROM sqlite_schema WHERE type IN ('trigger','view')")? > 0
        || count("SELECT COUNT(*) FROM pragma_table_list WHERE type IN ('virtual','shadow')")? > 0
        || db.query_row("PRAGMA integrity_check(1)", [], |r| r.get::<_, String>(0))? != "ok"
        || db.prepare("PRAGMA foreign_key_check")?.exists([])?
        || count("SELECT COUNT(*) FROM wp_options WHERE option_name IN ('home','siteurl')")? != 2
        || count("SELECT COUNT(*) FROM wp_users WHERE role='administrator'")? == 0
    {
        return Err(wrong());
    }
    required_schema(db)?;
    let catalog = Catalog {
        users: count("SELECT COUNT(*) FROM wp_users")?,
        posts: count("SELECT COUNT(*) FROM wp_posts")?,
        comments: count("SELECT COUNT(*) FROM wp_comments")?,
        revisions: count("SELECT COUNT(*) FROM revisions")?,
        files: count("SELECT COUNT(*) FROM media")?,
        terms: count("SELECT COUNT(*) FROM wp_terms")?,
        assignments: count("SELECT COUNT(*) FROM wp_term_relationships")?,
        postmeta: count("SELECT COUNT(*) FROM wp_postmeta")?,
    };
    let expire = Expire {
        sessions: count("SELECT COUNT(*) FROM sessions")?,
        application_passwords: count("SELECT COUNT(*) FROM app_passwords")?,
        post_grants: count("SELECT COUNT(*) FROM post_grants")?,
        reset_markers: count(
            "SELECT COUNT(*) FROM wp_usermeta WHERE meta_key IN ('_wpr_reset_hash','_wpr_reset_until')",
        )?,
        network_memberships: count(
            "SELECT COUNT(*) FROM wp_users WHERE user_pass='!network-member-v1'",
        )?,
        network_roles: count(
            "SELECT COUNT(*) FROM wp_usermeta WHERE meta_key='_wpr_network_operator'",
        )?,
    };
    Ok((catalog, expire))
}

fn inspect(path: &Path) -> Result<Snapshot> {
    inspect_for(path, None)
}

pub(crate) fn inspect_for(path: &Path, expected_site: Option<&str>) -> Result<Snapshot> {
    let (sha256, bytes) = transfer(path, None)?;
    let db = read_snapshot(path)?;
    let (catalog, expire_on_restore) = counts(&db)?;
    let archived = crate::network::archived(&db)?;
    let root_site = root_site(&db)?;
    if let Some(site) = expected_site
        && (db::opt(&db, "siteurl", "")? != site || db::opt(&db, "home", "")? != site)
    {
        return Err(Fault::conflict(
            "The backup does not match the configured origin and site paths.",
        ));
    }
    drop(db);
    let after = transfer(path, None)?;
    if after.0 != sha256 || after.1 != bytes {
        return Err(stale());
    }
    Ok(Snapshot {
        sha256,
        bytes,
        schema: db::SCHEMA_VERSION,
        catalog,
        expire_on_restore,
        archived,
        root_site,
    })
}

/// Revalidate source bytes, invalidate external grants and check the resulting
/// catalog. Callers must stage at a private, fresh non-runtime filename.
pub(crate) fn stage(source: &Path, temp: &Path, expected: &Snapshot) -> Result<Snapshot> {
    let mut file = paths::create_private(temp)?;
    let (digest, bytes) = transfer(source, Some(&mut file))?;
    file.sync_all()?;
    drop(file);
    if digest != expected.sha256 || bytes != expected.bytes || transfer(temp, None)?.0 != digest {
        return Err(stale());
    }
    {
        let copy = db::open(temp, false)?;
        copy.pragma_update(None, "journal_mode", "WAL")?;
        copy.pragma_update(None, "secure_delete", true)?;
        db::atomic(&copy, || {
            copy.execute_batch(
                "UPDATE wp_users SET user_pass='!network-revoked-v1',role='subscriber' WHERE user_pass='!network-member-v1';
                 DELETE FROM sessions;
                 DELETE FROM app_passwords;
                 DELETE FROM post_grants;
                 DELETE FROM wp_usermeta WHERE meta_key IN ('_wpr_reset_hash','_wpr_reset_until','_wpr_network_operator');")?;
            Ok(())
        })?;
        copy.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        copy.close().map_err(|(_, e)| Fault::internal(e))?;
    }
    let current = inspect(temp)?;
    if current.catalog != expected.catalog
        || current.expire_on_restore != Expire::default()
        || current.archived != expected.archived
        || current.root_site != expected.root_site
    {
        return Err(Fault::conflict(
            "Restored copy did not match the approved content summary.",
        ));
    }

    Ok(current)
}

fn restored(source: &Path, target: &Path, expected: &Snapshot) -> Result<Snapshot> {
    let dir = paths::output_dir(target)?;
    let temp = dir.join("pending.snapshot");
    let current = stage(source, &temp, expected)?;
    // Only a *new*, private operator-controlled directory can reach here.
    // Publish a verified database; never put an original credential-bearing
    // snapshot at the runtime's main.sqlite path, even while processing.
    let final_name = dir.join("main.sqlite");
    no_sidecars(&final_name)?;
    if !matches!(fs::symlink_metadata(&final_name),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        || paths::ordinary(&dir)? != dir
    {
        return Err(stale());
    }
    fs::rename(&temp, final_name)?;
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(current)
}

fn plan(target: &Path, snapshot: &Snapshot) -> Result<String> {
    let raw = serde_json::to_vec(&(VERSION, target, snapshot)).map_err(Fault::internal)?;
    Ok(hex::encode(Sha256::digest(raw)))
}

pub(crate) fn unused(path: &Path) -> Result<PathBuf> {
    let path = paths::output_path(path)?;
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(path),
        _ => Err(Fault::conflict(
            "Choose a new output under a private local folder.",
        )),
    }
}

pub fn backup(source: &Path, args: &[String]) -> Result<()> {
    let [target] = args else {
        return Err(Fault::bad("Use backup NEW_FILE."));
    };
    let db = db::open(source, false)?;
    let target = unused(local(target)?)?;
    no_sidecars(&target)?;
    drop(paths::create_private(&target)?);
    db.backup(rusqlite::MAIN_DB, &target, None)?;
    fs::File::options().write(true).open(&target)?.sync_all()?;
    let checked = inspect(&target).map_err(|_| wrong())?;
    println!("Backup saved. SHA-256: {}", checked.sha256);
    Ok(())
}

pub fn offline(command: &str, args: &[String]) -> Result<()> {
    let usage = "Use verify-backup FILE [--expect SHA256] | restore-backup FILE NEW_DATA_DIR [--dry-run | --apply PLAN_SHA256].";
    let [file, rest @ ..] = args else {
        return Err(Fault::bad(usage));
    };
    let source = paths::ordinary(local(file)?)?;
    if command == "verify-backup" {
        let expected = match rest {
            [] => None,
            [opt, hash] if opt == "--expect" => Some(hash),
            _ => return Err(Fault::bad(usage)),
        };
        let snapshot = inspect(&source).map_err(|_| wrong())?;
        if expected.is_some_and(|hash| !hash.eq_ignore_ascii_case(&snapshot.sha256)) {
            return Err(Fault::conflict(
                "Backup does not match the supplied SHA-256.",
            ));
        }
        println!(
            "{}",
            json!({"format":VERSION,"read_only":true,"snapshot":snapshot})
        );
        return Ok(());
    }
    if command != "restore-backup" {
        return Err(Fault::bad(usage));
    }
    let (output, approved) = match rest {
        [target] => (target, None),
        [target, flag] if flag == "--dry-run" => (target, None),
        [target, flag, hash] if flag == "--apply" => (target, Some(hash)),
        _ => return Err(Fault::bad(usage)),
    };
    let target = unused(local(output)?)?;
    let snapshot = inspect(&source).map_err(|_| wrong())?;
    if snapshot.archived || !snapshot.root_site {
        return Err(Fault::bad(
            "Only an active standalone root with matching origins can be restored here. Use a verified complete network backup for subsites.",
        ));
    }
    let plan_sha256 = plan(&target, &snapshot)?;
    let result = match approved {
        Some(hash) if hash == &plan_sha256 => Some(restored(&source, &target, &snapshot)?),
        Some(_) => {
            return Err(Fault::conflict(
                "Source or destination differs from the reviewed restore plan.",
            ));
        }
        None => None,
    };
    println!(
        "{}",
        json!({"format":VERSION,"dry_run":result.is_none(),"plan_sha256":plan_sha256,"source":snapshot,"restored":result})
    );
    Ok(())
}
