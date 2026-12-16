//! The theme package contains local names and digests, never a URL, payload
//! or SQL. The operator must review a second, site-specific plan before any
//! image becomes an ordinary public attachment.
use super::{
    Active, BTreeMap, Connection, Fault, Result, Value, auth, db, json, load, starters::Starter,
};
use crate::{extensions, media, paths, posts, web::Ctx};
use rusqlite::{Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

pub(crate) const LIMIT: usize = 10 * 1024 * 1024;
pub(crate) const BUDGET: usize = 32 * 1024 * 1024;
pub(crate) const COUNT: usize = 32;

pub(crate) fn mime(name: &str) -> Option<&'static str> {
    let part = name.strip_prefix("assets/images/")?;
    if part.len() > 160
        || !paths::component(part)
        || part.starts_with('.')
        || !part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return None;
    }
    match part.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}
fn key(slug: &str, sha: &str) -> String {
    format!("wpr_starter_image:{slug}:{sha}")
}
enum Binding {
    Unapproved,
    Public(i64, String),
    Retired,
}
fn binding(db: &Connection, slug: &str, sha: &str) -> Result<Binding> {
    let value = db::opt(db, &key(slug, sha), "")?;
    if value.is_empty() {
        return Ok(Binding::Unapproved);
    }
    let Ok((id, filename)) = serde_json::from_str::<(i64, String)>(&value) else {
        return Ok(Binding::Retired);
    };
    if media::public_file(db, id)?.is_some_and(|image| image.filename == filename) {
        Ok(Binding::Public(id, filename))
    } else {
        Ok(Binding::Retired)
    }
}
impl Active {
    /// Hide a whole pattern until every referenced file has been approved.
    /// Never leak a private filename, even to an editor in an elevated context.
    pub(crate) fn ready_starters<'a>(&'a self, c: &Ctx) -> Result<Vec<(&'a Starter, String)>> {
        let mut output = Vec::new();
        let mut images = BTreeMap::new();
        let mut seen = std::collections::HashSet::new();
        for starter in self.starters() {
            for (_, sha, _) in starter.images() {
                if !seen.insert(sha) {
                    continue;
                }
                // An unavailable receipt is local to the affected patterns.
                if let Binding::Public(id, file) = binding(c.db, &self.slug, sha)? {
                    images.insert(
                        sha.to_owned(),
                        (id, format!("{}/wp-content/uploads/{}", c.base, file)),
                    );
                }
            }
            if starter.images().all(|(_, sha, _)| images.contains_key(sha)) {
                output.push((starter, starter.render(&images)));
            }
        }
        Ok(output)
    }
}

struct SourceImage<'a> {
    name: &'a str,
    alt: &'a str,
    sha: &'a str,
    mime: &'static str,
    bytes: Vec<u8>,
    reuse: Option<i64>,
}
fn inventory<'a>(db: &Connection, theme: &'a Active, root: &Path) -> Result<Vec<SourceImage<'a>>> {
    let mut files = BTreeMap::new();
    let mut budget = BUDGET;
    for (name, sha, alt) in theme.starters().iter().flat_map(Starter::images) {
        if files.contains_key(name) {
            continue;
        }
        let mime = mime(name).ok_or_else(|| Fault::bad("Invalid local image path."))?;
        let source = paths::ordinary(&root.join(name))?;
        if !source.starts_with(root) || !source.is_file() {
            return Err(Fault::bad("Expected a local regular image."));
        }
        let mut bytes = vec![];
        File::open(source)?
            .take((LIMIT.min(budget) + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > LIMIT || bytes.len() > budget || files.len() >= COUNT {
            return Err(Fault::bad(
                "At most 32 source images, 10 MiB each and 32 MiB combined.",
            ));
        }
        budget -= bytes.len();
        if media::supported(&bytes) != Some(mime) || hex::encode(Sha256::digest(&bytes)) != sha {
            return Err(Fault::conflict(
                "The local image does not match its reviewed path, type and SHA-256.",
            ));
        }
        let reuse = match binding(db, &theme.slug, sha)? {
            Binding::Unapproved => None,
            Binding::Public(id, _) => Some(id),
            Binding::Retired => {
                return Err(Fault::conflict(
                    "A previously approved image was changed, hidden or deleted. Review it in Media; no file was republished.",
                ));
            }
        };
        files.insert(
            name,
            SourceImage {
                name,
                sha,
                alt,
                mime,
                bytes,
                reuse,
            },
        );
    }
    if files.is_empty() {
        return Err(Fault::bad("This theme declares no local starter images."));
    }
    Ok(files.into_values().collect())
}
fn publish(
    db: &Connection,
    admin: i64,
    site: &str,
    slug: &str,
    images: &[SourceImage<'_>],
) -> Result<Vec<i64>> {
    let registry = extensions::Registry::load(db)?;
    let mut used = std::collections::HashSet::new();
    let mut created = vec![];
    for image in images {
        if image.reuse.is_some() || !used.insert(image.sha) {
            continue;
        }
        let stem = image
            .name
            .rsplit('/')
            .next()
            .and_then(|s| s.rsplit_once('.'))
            .map(|(stem, _)| stem)
            .unwrap_or("image");
        let name = posts::unique_slug_registered(db, &registry, "attachment", 0, stem, 0)?;
        db.execute("INSERT INTO wp_posts(post_type,post_author,post_title,post_name,post_status,comment_status) VALUES('attachment',?,?,?,'inherit','closed')",params![admin,stem,name])?;
        let id = db.last_insert_rowid();
        let (filename, is_image) = media::import_file(db, id, &name, &image.bytes, image.alt)?;
        if !is_image {
            return Err(Fault::bad("Expected a source image."));
        }
        db.execute(
            "UPDATE wp_posts SET guid=? WHERE ID=?",
            params![format!("{site}/wp-content/uploads/{filename}"), id],
        )?;
        db::set(
            db,
            &key(slug, image.sha),
            &json!([id, filename]).to_string(),
        )?;
        created.push(id);
    }
    Ok(created)
}
pub(super) fn command(db: &Connection, slug: &str, root: &str, args: &[String]) -> Result<Value> {
    let usage = "theme images SLUG SOURCE --author ADMIN_ID [--dry-run | --apply PLAN_SHA256]";
    let [opt, admin, flags @ ..] = args else {
        return Err(Fault::bad(usage));
    };
    let admin = admin.parse::<i64>().map_err(|_| Fault::bad(usage))?;
    if opt != "--author" || admin <= 0 {
        return Err(Fault::bad(usage));
    }
    let approve = match flags {
        [] => None,
        [dry] if dry == "--dry-run" => None,
        [apply, sha] if apply == "--apply" => Some(sha),
        _ => return Err(Fault::bad(usage)),
    };
    let source = paths::ordinary(Path::new(root))?;
    if !source.is_dir() {
        return Err(Fault::bad("Expected the local theme root."));
    }
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM wp_users WHERE ID=? AND role='administrator')",
        [admin],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Fault::bad(
            "Choose an existing administrator for the public attachments.",
        ));
    }
    let theme = load(db, slug)?;
    let site = db::opt(db, "siteurl", "")?;
    let files = inventory(db, &theme, &source)?;
    let items: Vec<_> = files
        .iter()
        .map(|im| {
            json!({"file":im.name,"mime":im.mime,"sha256":im.sha,
        "bytes":im.bytes.len(),"reuse_id":im.reuse})
        })
        .collect();
    let mut plan = json!({"version":1,"operation":"publish-starter-images","site":site,
       "theme":slug,"revision":theme.revision,"author":admin,"visibility":"public","images":items});
    let digest = auth::digest(&plan.to_string());
    if approve.is_some_and(|s| !s.eq_ignore_ascii_case(&digest)) {
        return Err(Fault::conflict(
            "The image plan changed. Review it again before publishing.",
        ));
    }
    // Both paths run the real decoder, metadata generation and thumbnail writes.
    let created = publish(db, admin, &site, slug, &files)?;
    plan["plan_sha256"] = json!(digest);
    plan["new_attachments"] = json!(created.len());
    plan["applied"] = json!(approve.is_some());
    if approve.is_some() {
        plan["created_ids"] = json!(created);
        tx.commit()?;
    } else {
        tx.rollback()?;
    }
    Ok(plan)
}
