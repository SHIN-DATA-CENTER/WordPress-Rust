use crate::{
    auth,
    data::{Data, email, slug},
    error::{Fault, Result},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub fn site_path(root: &Path, key: &str) -> Result<PathBuf> {
    if key.is_empty() {
        return Ok(root.join("main.sqlite"));
    }
    if key.len() > 48
        || key.starts_with('-')
        || key.ends_with('-')
        || !key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        return Err(Fault::bad(
            "Use a lowercase site slug with letters, numbers or hyphens.",
        ));
    }
    Ok(root.join(format!("site-{key}.sqlite")))
}
pub const SCHEMA_VERSION: i64 = 4;
const MIGRATION_4: &str = include_str!("migrations/004-revision-footnotes.sql");
const MIGRATION_3: &str = include_str!("migrations/003-page-paths.sql");
const MIGRATION_2: &str = include_str!("migrations/002-post-access.sql");
pub fn open(path: &Path, create: bool) -> Result<Connection> {
    let db = connect(path, create)?;
    let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version == SCHEMA_VERSION || create && version == 0 {
        return Ok(db);
    }
    if matches!(version, 1..=3) {
        return Err(Fault::conflict(
            "Stop writers and use upgrade-db NEW_BACKUP_FILE before opening this site.",
        ));
    }
    Err(Fault::conflict(
        "Unsupported or uninitialized site database.",
    ))
}
fn connect(path: &Path, create: bool) -> Result<Connection> {
    if !create && !path.is_file() {
        return Err(Fault::not_found());
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = Connection::open_with_flags(
        path,
        if create {
            flags | OpenFlags::SQLITE_OPEN_CREATE
        } else {
            flags
        },
    )?;
    db.busy_timeout(Duration::from_secs(5))?;
    crate::query::register_search(&db)?;
    db.execute_batch("PRAGMA foreign_keys=ON;PRAGMA trusted_schema=OFF;")?;
    if create {
        db.pragma_update(None, "journal_mode", "WAL")?
    }
    Ok(db)
}
/// Caller must stop all writers. Never silently upgrade during an HTTP read,
/// an import dry run, or an ordinary consistency check.
pub fn upgrade(path: &Path, backup: &Path) -> Result<()> {
    let original = crate::paths::ordinary(path)?;
    let db = connect(&original, false)?;
    let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !matches!(version, 1..=3) {
        return Err(Fault::conflict(
            "Only version 1, 2 and 3 sites require this upgrade.",
        ));
    }
    // Refuse to discard schema customizations when rebuilding the constrained table.
    let schema = include_str!("schema.sql");
    if version < 3 {
        let expected = &schema[schema.find("CREATE TABLE wp_posts (").expect("base table")
            ..schema
                .find("CREATE INDEX post_search ")
                .expect("base indexes")];
        let expected = expected.trim_end().trim_end_matches(';');
        let actual: String = db.query_row(
            "SELECT sql FROM sqlite_schema WHERE type='table' AND name='wp_posts'",
            [],
            |r| r.get(0),
        )?;
        if actual.split_whitespace().ne(expected.split_whitespace()) ||
        db.prepare("SELECT 1 FROM sqlite_schema WHERE tbl_name='wp_posts' AND
            (type='trigger' OR (type='index' AND sql IS NOT NULL AND name NOT IN ('post_search','post_parents','post_authors')))")?.exists([])? {
        return Err(Fault::conflict("The posts schema is not a supported native version. Review customizations first."));
    }
    }
    let revision_schema = &schema[schema.find("CREATE TABLE revisions (").expect("revisions")
        ..schema
            .find("CREATE INDEX revisions_lookup ")
            .expect("revision index")];
    let actual: String = db.query_row(
        "SELECT sql FROM sqlite_schema WHERE type='table' AND name='revisions'",
        [],
        |r| r.get(0),
    )?;
    if actual.split_whitespace().ne(revision_schema
        .trim_end()
        .trim_end_matches(';')
        .split_whitespace())
    {
        return Err(Fault::conflict(
            "Unsupported revision schema. Review customizations before upgrading.",
        ));
    }
    let generation: i64 = db.pragma_query_value(None, "data_version", |r| r.get(0))?;
    let absolute = std::path::absolute(backup)?;
    let parent = crate::paths::ordinary(
        absolute
            .parent()
            .ok_or_else(|| Fault::bad("Missing backup parent."))?,
    )?;
    let filename = absolute
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| crate::paths::component(n))
        .ok_or_else(|| Fault::bad("Choose a new private backup file."))?;
    let backup = parent.join(filename);
    crate::paths::write_new(&backup, &[])?;
    db.backup(rusqlite::MAIN_DB, &backup, None)?;
    let saved = connect(&backup, false)?;
    if saved.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))? != "ok"
        || saved.prepare("PRAGMA foreign_key_check")?.exists([])?
        || saved.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? != version
    {
        return Err(Fault::conflict("Pre-upgrade backup verification failed."));
    }
    // SQLite's documented 12-step table rebuild procedure. Foreign key checks
    // must be disabled *before* the transaction to avoid DELETE cascades on DROP.
    // This dedicated connection is never returned to a request handler.
    if version < 3 {
        db.pragma_update(None, "foreign_keys", false)?;
    }
    let result = atomic(&db, || {
        if db.pragma_query_value(None, "data_version", |r| r.get::<_, i64>(0))? != generation
            || db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? != version
        {
            return Err(Fault::conflict(
                "Database changed while backing up. Stop writers before upgrading.",
            ));
        }
        if version == 1 {
            db.execute_batch(MIGRATION_2)?;
        }
        if version < 3 {
            db.execute_batch(MIGRATION_3)?;
        }
        db.execute_batch(MIGRATION_4)?;
        if db.prepare("PRAGMA foreign_key_check")?.exists([])?
            || db.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))? != "ok"
            || db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?
                != SCHEMA_VERSION
        {
            return Err(Fault::conflict("Post-upgrade check failed."));
        }
        Ok(())
    });
    db.pragma_update(None, "foreign_keys", true)?;
    result
}
pub fn opt(db: &Connection, k: &str, default: &str) -> Result<String> {
    Ok(db
        .query_row(
            "SELECT option_value FROM wp_options WHERE option_name=?",
            [k],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_else(|| default.to_owned()))
}
pub fn set(db: &Connection, k: &str, v: &str) -> Result<()> {
    db.execute("INSERT INTO wp_options(option_name,option_value) VALUES(?,?) ON CONFLICT(option_name) DO UPDATE SET option_value=excluded.option_value",params![k,v])?;
    Ok(())
}
pub fn atomic<T>(db: &Connection, op: impl FnOnce() -> Result<T>) -> Result<T> {
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)?;
    let value = op()?;
    tx.commit()?;
    Ok(value)
}
pub(crate) fn create_schema(db: &Connection) -> Result<()> {
    db.execute_batch(include_str!("schema.sql"))?;
    db.execute_batch(MIGRATION_2)?;
    db.execute_batch(MIGRATION_3)?;
    db.execute_batch(MIGRATION_4)?;

    Ok(())
}

pub fn install(path: &Path, site_url: &str, d: &Data, password: &str) -> Result<()> {
    install_inner(path, site_url, d, password, false)
}
/// A remote provisioning request may never initialize an existing file,
/// even an empty one. Validate all parameters before reserving a filename.
pub(crate) fn provision(path: &Path, site_url: &str, d: &Data, password: &str) -> Result<()> {
    install_inner(path, site_url, d, password, true)
}
fn install_inner(
    path: &Path,
    site_url: &str,
    d: &Data,
    password: &str,
    exclusive: bool,
) -> Result<()> {
    let language = if d.has("language") {
        d.text("language", "")
    } else {
        "en_US"
    };
    if !matches!(language, "en_US" | "ja") {
        return Err(Fault::bad("Expected site language en_US or ja."));
    }
    let empty = d.flag("empty", false)?;
    let title = d.required("title", 250)?;
    let login = d.required("user", 60)?;
    let mail = d.required("email", 254)?;
    if !email(mail) || !auth::valid_login(login) {
        return Err(Fault::bad("Check administrator email and username."));
    }
    let hashed = auth::hash_password(password)?;
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?
    }
    if exclusive {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        drop(opts.open(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Fault::conflict("That site path already exists.")
            } else {
                Fault::from(e)
            }
        })?);
    }
    let db = open(path, true)?;
    atomic(&db, || {
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != 0
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table')",
                [],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(Fault::conflict(
                "Installation refused: this database is not empty.",
            ));
        }
        create_schema(&db)?;
        for (name, value) in [
            ("blogname", title),
            ("blogdescription", ""),
            ("home", site_url),
            ("siteurl", site_url),
            ("admin_email", mail),
            ("timezone_string", "UTC"),
            ("date_format", "F j, Y"),
            ("time_format", "g:i a"),
            ("start_of_week", "1"),
            ("posts_per_page", "10"),
            ("posts_per_rss", "10"),
            ("rss_use_excerpt", "0"),
            ("default_category", "1"),
            ("default_comment_status", "open"),
            ("comment_page_mode", "threads"),
            ("default_comments_page", "newest"),
            ("comment_order", "asc"),
            ("default_ping_status", "closed"),
            ("comment_moderation", "1"),
            ("show_on_front", "posts"),
            ("page_on_front", "0"),
            ("page_for_posts", "0"),
            ("blog_public", "1"),
            ("stylesheet", "paper"),
            ("permalink_structure", "/%postname%/"),
            ("WPLANG", language),
            ("blog_charset", "UTF-8"),
            ("users_can_register", "0"),
        ] {
            set(&db, name, value)?
        }
        db.execute("INSERT INTO wp_users(user_login,user_pass,user_nicename,user_email,display_name,role) VALUES(?,?,?,?,?,'administrator')",params![login,hashed,slug(login),mail,login])?;
        db.execute_batch(
            "INSERT INTO wp_terms(name,slug) VALUES('Uncategorized','uncategorized');
            INSERT INTO wp_term_taxonomy(term_id,taxonomy) VALUES(1,'category');",
        )?;
        if !empty {
            db.execute("INSERT INTO wp_posts(post_type,post_author,post_status,post_name,post_title,post_content,guid) VALUES('post',1,'publish','hello-world','Hello world!','<p>Welcome to WordPress. This is your first post. Edit or delete it, then start writing!</p>',?)",[format!("{site_url}/?p=1")])?;
            db.execute(
                "INSERT INTO wp_term_relationships(object_id,term_taxonomy_id) VALUES(1,1)",
                [],
            )?;
            db.execute("INSERT INTO wp_posts(post_type,post_author,post_status,post_name,post_title,post_content,guid,comment_status) VALUES('page',1,'publish','sample-page','Sample Page','<p>This is an example page. Make it your own in the page editor.</p>',?,'closed')",[format!("{site_url}/?page_id=2")])?;
        }
        Ok(())
    })
}
pub fn cron(db: &Connection) -> Result<usize> {
    atomic(db, || {
        if crate::network::archived(db)? {
            return Ok(0);
        }
        db.execute("DELETE FROM sessions WHERE expires<=unixepoch()", [])?;
        db.execute("DELETE FROM post_grants WHERE expires<=unixepoch()", [])?;
        db.execute("DELETE FROM failed_logins WHERE until<=unixepoch()", [])?;
        Ok(db.execute("UPDATE wp_posts SET post_status='publish', version=version+1, post_modified=CURRENT_TIMESTAMP WHERE post_status='future' AND post_date<=CURRENT_TIMESTAMP",[])?)
    })
}
pub fn all_sites(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut sites = vec![];
    if !root.is_dir() {
        return Ok(sites);
    }
    for e in std::fs::read_dir(root)? {
        let entry = e?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let filename = entry.file_name();
        let Some(name) = filename.to_str() else {
            continue;
        };
        if name == "main.sqlite" {
            sites.push((String::new(), entry.path()))
        } else if let Some(id) = name
            .strip_prefix("site-")
            .and_then(|n| n.strip_suffix(".sqlite"))
            && !id.is_empty()
            && site_path(root, id).is_ok()
        {
            sites.push((id.to_owned(), entry.path()))
        }
    }
    sites.sort();
    Ok(sites)
}
