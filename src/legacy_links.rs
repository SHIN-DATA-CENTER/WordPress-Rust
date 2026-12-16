//! Explicit, reviewed source-path redirects. No response ever trusts a URL
//! supplied by the source: only the current local canonical link can win.
pub(crate) mod audit;
use crate::{
    auth,
    clock::Clock,
    data::link,
    error::{Fault, Result},
    extensions::Registry,
    mysql, paths, permalink,
    posts::{self, Post},
    terms,
    web::Ctx,
    wxr,
};
use percent_encoding::percent_decode_str;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};
use url::Url;

pub(crate) struct Entry {
    pub external_id: i64,
    pub kind: String,
    pub link: String,
    pub public: bool,
    pub unverified: bool,
    pub slug: String,
    pub old_slugs: Vec<String>,
}
pub(crate) struct Input {
    pub source: String,
    pub items: Vec<Entry>,
}

#[derive(Default, Serialize)]
struct Skipped {
    nonpublic_or_unsupported: usize,
    outside_or_invalid: usize,
    reserved: usize,
    ambiguous: usize,
    unmapped: usize,
    unavailable: usize,
    already_served: usize,
    collision: usize,
    not_registered: usize,
    non_slug_link: usize,
    repeated_slug: usize,
    missing_history: usize,
}
#[derive(Serialize)]
struct Alias {
    source_id: i64,
    local_id: i64,
    kind: String,
    path: String,
    current_url: String,
    version: i64,
}
#[derive(Serialize)]
struct Plan<'a> {
    operation: &'static str,
    source: &'a str,
    site: &'a str,
    format: &'a str,
    input_sha256: String,
    old_slugs: bool,
    skipped: Skipped,
    paths: Vec<Alias>,
}
#[derive(Serialize)]
struct Report<'a> {
    dry_run: bool,
    plan_sha256: String,
    changed: usize,
    #[serde(flatten)]
    plan: Plan<'a>,
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
        [name],
        |r| r.get(0),
    )?)
}
fn path_under(source: &str, raw: &str) -> Option<String> {
    if raw.len() > 4096
        || raw.contains(['\\', '?', '#'])
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let raw = raw.strip_prefix(source)?.strip_prefix('/')?;
    let raw = raw.strip_suffix('/').unwrap_or(raw);
    let mut result = String::new();
    for (i, piece) in raw.split('/').enumerate() {
        if i >= 64 || piece.is_empty() || piece.len() > 768 {
            return None;
        }
        let part = percent_decode_str(piece).decode_utf8().ok()?;
        if !part
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        {
            return None;
        }
        if i > 0 {
            result.push('/');
        }
        result.push_str(&part);
    }
    Some(result)
}
fn reserved(c: &Ctx, path: &str, bases: &[String; 2]) -> bool {
    let mut parts = path.split('/');
    let root = parts.next().unwrap_or("").to_ascii_lowercase();
    if root.starts_with("wp-")
        || matches!(
            root.as_str(),
            "sites"
                | "assets"
                | "feed"
                | "rss"
                | "rss2"
                | "rdf"
                | "atom"
                | "comments"
                | "comment"
                | "page"
                | "author"
                | "category"
                | "tag"
                | "search"
                | "healthz"
                | "robots"
                | "sitemap"
        )
        || c.registry.types.contains_key(&root)
        || c.registry.taxonomies.contains_key(&root)
        || bases.contains(&root)
        || parts.any(|v| v.eq_ignore_ascii_case("feed"))
    {
        return true;
    }
    // Do not turn civil-year, month or day archives into redirects.
    root.len() == 4
        && path.split('/').count() <= 3
        && path
            .split('/')
            .all(|v| v.bytes().all(|n| n.is_ascii_digit()))
}
fn destination(c: &Ctx, p: &Post) -> Result<Option<String>> {
    if p.status != "publish" || p.protected || !matches!(p.kind.as_str(), "post" | "page") {
        return Ok(None);
    }
    let current = permalink::relative(c, p)?;
    if current != "/"
        && !current.starts_with("/?")
        && (reserved(
            c,
            current.trim_matches('/'),
            &terms::bases::reserved_roots(c.db)?,
        ) || !matches!(permalink::resolve(c,&current)?,Some((page,false)) if page.id==p.id))
    {
        return Ok(None);
    }
    Ok(Some(p.link(c)?))
}

/// Consult only after canonical, historical and paginated post routes have
/// declined a path. The target's visibility is checked on every request.
pub(crate) fn resolve(c: &Ctx, path: &str) -> Result<Option<String>> {
    if !has_table(c.db, "migration_redirects")? {
        return Ok(None);
    }
    let id:Option<i64>=c.db.query_row(
        "SELECT p.ID FROM migration_redirects m JOIN wp_posts p ON p.ID=m.post_id AND p.post_type=m.kind WHERE m.path=? AND p.post_status='publish'",
        [path],|r|r.get(0)).optional()?;
    let Some(id) = id else {
        return Ok(None);
    };
    if reserved(c, path, &terms::bases::reserved_roots(c.db)?) {
        return Ok(None);
    }
    let p = posts::link_preview(c.db, id)?;
    if permalink::relative(c, &p)?.trim_matches('/') == path {
        return Ok(None);
    }
    destination(c, &p)
}

/// Historical slugs are untrusted source data, never free-form routes. The
/// source link must already terminate in this exact current post_name. A
/// historical post_name may replace only that one validated path component.
fn leaf(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > 768 {
        return None;
    }
    let part = percent_decode_str(raw).decode_utf8().ok()?;
    part.chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        .then(|| part.into_owned())
}
type Groups<'a> = BTreeMap<String, Vec<(&'a Entry, Option<&'a str>)>>;
fn historical<'a>(input: &'a Input, skipped: &mut Skipped) -> Result<Groups<'a>> {
    let mut groups = Groups::new();
    // Never steal a path that the same export assigns to another item,
    // including one withheld from the public redirects report.
    let claimed: std::collections::BTreeSet<_> = input
        .items
        .iter()
        .filter_map(|item| path_under(&input.source, &item.link))
        .collect();
    let mut total = 0usize;
    for entry in &input.items {
        let count = entry.old_slugs.len();
        if count == 0 {
            continue;
        }
        total += count;
        if count > 64 || total > 5000 {
            return Err(Fault::bad(
                "Review at most 64 old slugs per post, 5,000 per file.",
            ));
        }
        if !entry.public || entry.kind != "post" {
            skipped.nonpublic_or_unsupported += count;
            continue;
        }
        let Some(current) = path_under(&input.source, &entry.link) else {
            skipped.outside_or_invalid += count;
            continue;
        };
        let (prefix, name) = current.rsplit_once('/').unwrap_or(("", &current));
        if leaf(&entry.slug).as_deref() != Some(name) || name.chars().all(|c| c.is_ascii_digit()) {
            skipped.non_slug_link += count;
            continue;
        }
        let mut seen = std::collections::BTreeSet::new();
        for prior in &entry.old_slugs {
            let Some(old) = leaf(prior) else {
                skipped.outside_or_invalid += 1;
                continue;
            };
            if old == name || !seen.insert(old.clone()) {
                skipped.repeated_slug += 1;
                continue;
            }
            let path = if prefix.is_empty() {
                old
            } else {
                format!("{prefix}/{old}")
            };
            if path.len() > 4096 {
                skipped.outside_or_invalid += 1;
                continue;
            }
            if claimed.contains(&path) {
                skipped.collision += 1;
                continue;
            }
            groups.entry(path).or_default().push((entry, Some(prior)));
        }
    }
    Ok(groups)
}

fn plan<'a>(
    c: &'a Ctx,
    input: &'a Input,
    format: &'a str,
    input_sha256: String,
    remove: bool,
    old_slugs: bool,
) -> Result<Plan<'a>> {
    if !has_table(c.db, "wxr_objects")?
        || !c.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM wxr_objects WHERE source=? AND kind='post')",
            [&input.source],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err(Fault::bad(
            "Import content from this source before reviewing redirects.",
        ));
    }
    let mut plan = Plan {
        operation: if remove { "remove" } else { "add" },
        source: &input.source,
        site: &c.base,
        format,
        input_sha256,
        old_slugs,
        skipped: Skipped::default(),
        paths: vec![],
    };
    let bases = terms::bases::reserved_roots(c.db)?;
    let known = has_table(c.db, "migration_redirects")?;
    let groups = if old_slugs {
        historical(input, &mut plan.skipped)?
    } else {
        let mut groups = Groups::new();
        for entry in &input.items {
            match path_under(&input.source, &entry.link) {
                Some(path) => groups.entry(path).or_default().push((entry, None)),
                None if !entry.public => plan.skipped.nonpublic_or_unsupported += 1,
                None => plan.skipped.outside_or_invalid += 1,
            }
        }
        groups
    };
    let mut mapping = c.db.prepare(
        "SELECT local_id FROM wxr_objects WHERE source=? AND kind='post' AND external_id=?",
    )?;
    for (path, group) in groups {
        if group.len() != 1 {
            plan.skipped.ambiguous += group.len();
            continue;
        }
        let (entry, history) = group[0];
        if !entry.public {
            plan.skipped.nonpublic_or_unsupported += 1;
            continue;
        }
        if !remove && reserved(c, &path, &bases) {
            plan.skipped.reserved += 1;
            continue;
        }
        let Some(local_id) = mapping
            .query_row(params![input.source, entry.external_id.to_string()], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?
        else {
            plan.skipped.unmapped += 1;
            continue;
        };
        let registered = if known {
            c.db.query_row("SELECT source=?1 AND external_id=?2 AND post_id=?3 AND kind=?4 FROM migration_redirects WHERE path=?5",params![input.source,entry.external_id,local_id,entry.kind,path],|r|r.get::<_,bool>(0)).optional()?
        } else {
            None
        };
        if registered == Some(false) {
            plan.skipped.collision += 1;
            continue;
        }
        if remove && registered.is_none() {
            plan.skipped.not_registered += 1;
            continue;
        }
        if !remove && registered == Some(true) {
            plan.skipped.already_served += 1;
            continue;
        }
        if !c.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM wp_posts WHERE ID=? AND post_type=?)",
            params![local_id, entry.kind],
            |r| r.get::<_, bool>(0),
        )? {
            plan.skipped.unavailable += 1;
            continue;
        }
        if !remove && let Some(old)=history && !c.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM wp_postmeta WHERE post_id=? AND meta_key='_wp_old_slug' AND meta_value=?)",
            params![local_id,old],|r|r.get::<_,bool>(0))?{
            plan.skipped.missing_history+=1;
            continue
        }
        let post = posts::link_preview(c.db, local_id)?;
        let current_url = if remove {
            // Removing a previously public path remains possible after the
            // target is made private. Never print its current private URL.
            String::new()
        } else {
            let Some(url) = destination(c, &post)? else {
                plan.skipped.unavailable += 1;
                continue;
            };
            if let Some((old, _)) = permalink::resolve(c, &path)? {
                if old.id == local_id {
                    plan.skipped.already_served += 1;
                } else {
                    plan.skipped.collision += 1;
                }
                continue;
            }
            if posts::sections::suffix(c,&path)?.is_some() ||
                c.db.query_row("SELECT EXISTS(SELECT 1 FROM wp_postmeta WHERE meta_key='_wpr_old_path' AND meta_value=?)",[&path],|r|r.get::<_,bool>(0))?{
                plan.skipped.collision+=1;continue;
            }
            url
        };
        plan.paths.push(Alias {
            source_id: entry.external_id,
            local_id,
            kind: entry.kind.clone(),
            path,
            current_url,
            version: post.version,
        });
    }
    Ok(plan)
}
fn apply(c: &Ctx, plan: &Plan, remove: bool) -> Result<usize> {
    if plan.paths.is_empty() {
        return Ok(0);
    }
    if !remove {
        c.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS migration_redirects (
           path TEXT PRIMARY KEY NOT NULL,
           source TEXT NOT NULL, external_id INTEGER NOT NULL,
           post_id INTEGER NOT NULL REFERENCES wp_posts(ID) ON DELETE CASCADE,
           kind TEXT NOT NULL CHECK(kind IN ('page','post'))
        )",
        )?;
    }
    let mut count = 0;
    for path in &plan.paths {
        let args = params![
            path.path,
            plan.source,
            path.source_id,
            path.local_id,
            path.kind
        ];
        let changed = if remove {
            c.db.execute("DELETE FROM migration_redirects WHERE path=? AND source=? AND external_id=? AND post_id=? AND kind=?",args)?
        } else {
            c.db.execute("INSERT INTO migration_redirects(path,source,external_id,post_id,kind) VALUES(?,?,?,?,?)",args)?
        };
        if changed != 1 || !remove && resolve(c, &path.path)?.as_ref() != Some(&path.current_url) {
            return Err(Fault::conflict(
                "Redirect verification failed. No changes saved.",
            ));
        }
        count += 1;
    }
    Ok(count)
}

pub fn command(db: &Connection, base: &str, root: &Path, args: &[String]) -> Result<()> {
    let usage = "Use import-redirects wxr|mysql FILE [--prefix wp_] [--source-url URL | --blog-id N] [--old-slugs] [--remove] [--dry-run | --apply PLAN_SHA256].";
    let [format, input_file, flags @ ..] = args else {
        return Err(Fault::bad(usage));
    };
    let mut iter = flags.iter().map(String::as_str);
    let (mut prefix, mut source_url, mut approved) = (None, None, None);
    let mut blog = None;
    let (mut remove, mut dry, mut old_slugs) = (false, false, false);
    while let Some(flag) = iter.next() {
        match flag {
            "--blog-id" if format == "mysql" && blog.is_none() => {
                blog = Some(mysql::blog_id(
                    iter.next().ok_or_else(|| Fault::bad(usage))?,
                )?)
            }
            "--prefix" if format == "mysql" && prefix.is_none() => {
                prefix = Some(iter.next().ok_or_else(|| Fault::bad(usage))?)
            }
            "--source-url" if format == "mysql" && source_url.is_none() => {
                source_url = Some(iter.next().ok_or_else(|| Fault::bad(usage))?)
            }
            "--apply" if !dry && approved.is_none() => {
                approved = Some(iter.next().ok_or_else(|| Fault::bad(usage))?)
            }
            "--dry-run" if !dry && approved.is_none() => dry = true,
            "--remove" if !remove => remove = true,
            "--old-slugs" if !old_slugs => old_slugs = true,
            _ => return Err(Fault::bad(usage)),
        }
    }
    if !matches!(format.as_str(), "wxr" | "mysql") {
        return Err(Fault::bad(usage));
    }
    let bytes = wxr::read_dump(&paths::ordinary(Path::new(input_file))?, 64 * 1024 * 1024)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| Fault::bad("Expected UTF-8 input."))?;
    let input = if format == "mysql" {
        mysql::redirect_input(text, prefix.unwrap_or("wp_"), source_url, blog)?
    } else {
        wxr::redirect_input(text)?
    };
    if input.source.contains(['#', '?', '\\'])
        || input
            .source
            .chars()
            .any(|v| v.is_whitespace() || v.is_control())
        || input.source.len() > 2048
        || !matches!(input.source.split_once("://"), Some(("http" | "https", _)))
        || link(&input.source).is_err()
    {
        return Err(Fault::bad(
            "Use an explicit HTTP(S) source without a query or credentials.",
        ));
    }
    let input_sha256 = auth::digest(text);
    let tx = Transaction::new_unchecked(
        db,
        if approved.is_some() {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        },
    )?;
    let c = Ctx {
        db: &tx,
        root,
        prefix: Url::parse(base)
            .map_err(|_| Fault::bad("Invalid site origin."))?
            .path()
            .trim_end_matches('/')
            .into(),
        base: base.into(),
        cookie: String::new(),
        post_access: None,
        user: None,
        registry: Registry::load(&tx)?,
        clock: Clock::load(&tx)?,
    };
    let plan = plan(&c, &input, format, input_sha256, remove, old_slugs)?;
    let plan_sha256 = if let Some(id) = blog {
        auth::digest(
            &serde_json::to_string(&("network-blog-v1", prefix, id, &plan))
                .map_err(Fault::internal)?,
        )
    } else {
        auth::digest(&serde_json::to_string(&plan).map_err(Fault::internal)?)
    };
    let changed = match approved {
        Some(approval) if approval == plan_sha256 => apply(&c, &plan, remove)?,
        Some(_) => {
            return Err(Fault::conflict(
                "Redirect plan differs. Review another dry run; no changes saved.",
            ));
        }
        None => 0,
    };
    let output = serde_json::to_string_pretty(&Report {
        plan_sha256,
        plan,
        changed,
        dry_run: approved.is_none(),
    })
    .map_err(Fault::internal)?;
    if approved.is_some() {
        tx.commit()?;
    } else {
        tx.rollback()?;
    }
    println!("{output}");
    Ok(())
}
