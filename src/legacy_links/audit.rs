//! Compare anonymous resolution to the exact mapped post, not merely to the
//! presence of an alias in SQLite. No network requests and no path output.
use super::{
    Clock, Connection, Ctx, Fault, Groups, Input, OptionalExtension, Path, Registry, Result,
    Serialize, Skipped, Url, destination, historical, params, path_under, permalink, posts,
    reserved, resolve, terms,
};

#[derive(Default, Serialize)]
pub(crate) struct Report {
    published_paths: usize,
    excluded_items: usize,
    missing_password_evidence: usize,
    #[serde(flatten)]
    current: Check,
    #[serde(skip_serializing_if = "Option::is_none")]
    historical: Option<Check>,
}

#[derive(Default, Serialize)]
struct Check {
    direct: usize,
    canonical_redirects: usize,
    migration_redirects: usize,
    outside_or_invalid: usize,
    ambiguous: usize,
    reserved: usize,
    unavailable: usize,
    collisions: usize,
    not_found: usize,
    missing_history: usize,
    repeated_history: usize,
}

impl Check {
    fn differences(&self) -> usize {
        self.outside_or_invalid
            + self.ambiguous
            + self.reserved
            + self.unavailable
            + self.collisions
            + self.not_found
            + self.missing_history
            + self.repeated_history
    }
}

impl Report {
    pub(crate) fn differences(&self) -> usize {
        self.missing_password_evidence
            + self.current.differences()
            + self.historical.as_ref().map_or(0, Check::differences)
    }
}

pub(crate) fn compare(
    db: &Connection,
    root: &Path,
    base: &str,
    input: Input,
    old_slugs: bool,
) -> Result<Report> {
    let c = Ctx {
        db,
        root,
        base: base.to_owned(),
        prefix: Url::parse(base)
            .map_err(|_| Fault::bad("Invalid site origin."))?
            .path()
            .trim_end_matches('/')
            .into(),
        user: None,
        post_access: None,
        cookie: String::new(),
        registry: Registry::load(db)?,
        clock: Clock::load(db)?,
    };
    let mut report = Report::default();
    let mut current = Groups::new();
    for entry in &input.items {
        if entry.public {
            report.published_paths += 1
        } else if entry.unverified {
            report.missing_password_evidence += 1
        } else {
            report.excluded_items += 1
        }
        if let Some(path) = path_under(&input.source, &entry.link) {
            // A non-public item with the same URL still makes it ambiguous.
            current.entry(path).or_default().push((entry, None));
        } else if entry.public {
            report.current.outside_or_invalid += 1
        }
    }
    inspect(&c, &input.source, current, &mut report.current)?;
    if old_slugs {
        let mut skipped = Skipped::default();
        let groups = historical(&input, &mut skipped)?;
        let mut old = Check {
            outside_or_invalid: skipped.outside_or_invalid + skipped.non_slug_link,
            repeated_history: skipped.repeated_slug,
            collisions: skipped.collision,
            ..Check::default()
        };
        inspect(&c, &input.source, groups, &mut old)?;
        report.historical = Some(old);
    }
    Ok(report)
}

fn inspect(c: &Ctx, source: &str, groups: Groups<'_>, out: &mut Check) -> Result<()> {
    let bases = terms::bases::reserved_roots(c.db)?;
    let mut mapping = c.db.prepare(
        "SELECT p.ID FROM wxr_objects w JOIN wp_posts p ON w.local_id=p.ID
         WHERE w.source=? AND w.kind='post' AND w.external_id=? AND p.post_type=?",
    )?;
    for (path, group) in groups {
        if group.len() != 1 {
            out.ambiguous += group.iter().filter(|(entry, _)| entry.public).count();
            continue;
        }
        let (entry, history) = group[0];
        if !entry.public {
            continue;
        }
        if reserved(c, &path, &bases) {
            out.reserved += 1;
            continue;
        }
        let Some(id) = mapping
            .query_row(
                params![source, entry.external_id.to_string(), entry.kind],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
        else {
            out.unavailable += 1;
            continue;
        };
        if let Some(old)=history && !c.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM wp_postmeta WHERE post_id=? AND meta_key='_wp_old_slug' AND meta_value=?)",
            params![id,old],|r|r.get::<_,bool>(0))?{
            out.missing_history+=1;
            continue
        }
        let post = posts::link_preview(c.db, id)?;
        let Some(target) = destination(c, &post)? else {
            out.unavailable += 1;
            continue;
        };
        // Use the same precedence as the public router. A renamed post may
        // still own a registered alias that is shadowed by a *different* page.
        if let Some((resolved, redirect)) = permalink::resolve(c, &path)? {
            if resolved.id != id {
                out.collisions += 1
            } else if redirect {
                out.canonical_redirects += 1
            } else {
                out.direct += 1
            }
            continue;
        }
        if posts::sections::suffix(c, &path)?.is_some() {
            out.collisions += 1;
            continue;
        }
        let Some(location) = resolve(c, &path)? else {
            out.not_found += 1;
            continue;
        };
        let matches=c.db.query_row(
            "SELECT source=? AND external_id=? AND post_id=? AND kind=? FROM migration_redirects WHERE path=?",
            params![source,entry.external_id,id,entry.kind,path],|r|r.get::<_,bool>(0))?;
        if matches && location == target {
            out.migration_redirects += 1
        } else {
            out.collisions += 1
        }
    }
    Ok(())
}
