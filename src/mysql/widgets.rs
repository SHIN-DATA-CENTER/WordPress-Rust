//! Explicit offline migration into review-only synced pattern drafts.
//! Never run against the source server. Only a reviewed digest can write,
//! and the normal MySQL content importer does not consume these settings.
mod convert;
pub(super) mod data;
use self::data::Field;
use super::sql::{self, Fields};
use crate::{
    auth::{Actor, Role},
    data::{Data, positive},
    db,
    error::{Fault, Result},
    paths, posts, users,
    web::Ctx,
    wxr,
};
use rusqlite::Connection;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

const TYPES: &[&str] = &[
    "calendar",
    "archives",
    "search",
    "categories",
    "recent-posts",
    "recent-comments",
    "tag_cloud",
    "pages",
    "text",
    "block",
];

pub(super) fn option(name: &str) -> bool {
    name == "sidebars_widgets"
        || name
            .strip_prefix("widget_")
            .is_some_and(|kind| TYPES.contains(&kind))
}

#[derive(Serialize, Default)]
struct Area {
    sidebar: String,
    supported: usize,
    skipped: usize,
    reasons: BTreeMap<&'static str, usize>,
    widgets: BTreeMap<&'static str, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draft_id: Option<i64>,
    #[serde(skip)]
    body: String,
}
#[derive(Default, Serialize)]
struct Report {
    plan_sha256: String,
    dry_run: bool,
    supported: usize,
    skipped: usize,
    inactive: usize,
    staged: usize,
    existing: usize,
    areas: Vec<Area>,
}

fn record(
    name: &str,
    options: &BTreeMap<&str, Option<Field>>,
) -> std::result::Result<(&'static str, String), &'static str> {
    let (kind, number) = name.rsplit_once('-').ok_or("invalid-reference")?;
    let kind = TYPES
        .iter()
        .find(|&&known| known == kind)
        .copied()
        .ok_or("unsupported-widget")?;
    if number.is_empty() || number.len() > 12 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid-reference");
    }
    let option = options
        .get(kind)
        .ok_or("missing-option")?
        .as_ref()
        .ok_or("unsupported-option-format")?;
    let instance = option.get(number).ok_or("missing-instance")?;
    Ok((kind, convert::instance(kind, instance)?))
}

fn plan(input: &str, prefix: &str) -> Result<Report> {
    let dump = sql::read_widgets(input, prefix)?;
    let mut options = BTreeMap::new();
    let mut bytes = 0;
    for row in dump.rows("options") {
        let key = row.text("option_name");
        let kind = key.strip_prefix("widget_").unwrap_or(key);
        let raw = row.text("option_value");
        bytes += raw.len();
        if bytes > 8 * 1024 * 1024 || options.insert(kind, data::parse(raw)).is_some() {
            return Err(Fault::bad("Oversized or duplicate widget options."));
        }
    }
    let sidebars = options
        .get("sidebars_widgets")
        .and_then(Option::as_ref)
        .and_then(Field::fields)
        .ok_or_else(|| Fault::bad("Expected a supported sidebars_widgets option."))?;
    if sidebars.len() > 64 {
        return Err(Fault::bad("Too many widget areas."));
    }
    let mut report = Report::default();
    for (&name, rows) in sidebars {
        if name == "array_version" {
            continue;
        }
        let entries = rows
            .fields()
            .ok_or_else(|| Fault::bad("Expected widget area list."))?;
        if name == "wp_inactive_widgets" || name.starts_with("orphaned_widgets_") {
            report.inactive += entries.len();
            continue;
        }
        if entries.is_empty() {
            continue;
        }
        if name.is_empty()
            || name.len() > 80
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        {
            return Err(Fault::bad("Expected short ASCII sidebar keys."));
        }
        let mut ordered = Vec::new();
        for (&key, value) in entries {
            let index = key
                .parse::<usize>()
                .ok()
                .filter(|n| n.to_string() == key)
                .ok_or_else(|| Fault::bad("Expected numbered widget slots."))?;
            ordered.push((index, value));
        }
        ordered.sort_by_key(|row| row.0);
        let mut area = Area {
            sidebar: name.to_owned(),
            ..Area::default()
        };
        for (_, item) in ordered {
            match item
                .text()
                .ok_or("invalid-reference")
                .and_then(|value| record(value, &options))
            {
                Ok((kind, html)) => {
                    area.body.push_str(&html);
                    area.body.push('\n');
                    *area.widgets.entry(kind).or_default() += 1;
                    area.supported += 1;
                    report.supported += 1;
                }
                Err(reason) => {
                    *area.reasons.entry(reason).or_default() += 1;
                    area.skipped += 1;
                    report.skipped += 1;
                }
            }
            if area.body.len() > 256 * 1024
                || area.supported + area.skipped > 64
                || report.supported + report.skipped > 256
            {
                return Err(Fault::bad("Widget migration limits exceeded."));
            }
        }
        report.areas.push(area);
    }
    Ok(report)
}

fn hash(parts: &[&[u8]]) -> String {
    let mut digest = Sha256::new();
    digest.update(b"wordpress-rust:widget-drafts:v1");
    for chunk in parts {
        digest.update((chunk.len() as u64).to_be_bytes());
        digest.update(chunk);
    }
    hex::encode(digest.finalize())
}

fn stage(c: &Ctx, report: &mut Report) -> Result<()> {
    for area in &mut report.areas {
        if area.supported == 0 {
            continue;
        }
        let fingerprint = hash(&[area.sidebar.as_bytes(), area.body.as_bytes()]);
        let key = format!("wpr_widget_draft:{fingerprint}");
        let receipt = db::opt(c.db, &key, "")?;
        if !receipt.is_empty() {
            area.draft_id = Some(positive(&receipt)?);
            report.existing += 1;
            continue;
        }
        if report.dry_run {
            continue;
        }
        let mut d = Data::default();
        d.set("status", "draft");
        d.set("title", format!("Widgets: {}", area.sidebar));
        d.set("content", area.body.clone());
        let draft = posts::save(c, "wp_block", None, &d)?;
        if draft.status != "draft" || draft.content != area.body {
            return Err(Fault::conflict("Widget draft verification failed."));
        }
        db::set(c.db, &key, &draft.id.to_string())?;
        area.draft_id = Some(draft.id);
        report.staged += 1;
    }
    Ok(())
}

pub fn command(db: &Connection, base: &str, root: &Path, params: &[String]) -> Result<()> {
    let (input, flags) = params
        .split_first()
        .ok_or_else(|| Fault::bad("Provide a local SQL dump."))?;
    let mut prefix = None;
    let mut author = None;
    let mut approval = None;
    let mut dry = false;
    let mut partial = false;
    let mut args = flags.iter();
    while let Some(flag) = args.next() {
        let mut next = || {
            args.next()
                .map(String::as_str)
                .ok_or_else(|| Fault::bad("Missing option value."))
        };
        match flag.as_str() {
            "--prefix" if prefix.is_none() => prefix = Some(next()?),
            "--author" if author.is_none() => author = Some(positive(next()?)?),
            "--dry-run" if !dry && approval.is_none() => dry = true,
            "--apply" if !dry && approval.is_none() => approval = Some(next()?),
            "--allow-partial" if !partial => partial = true,
            _ => {
                return Err(Fault::bad(
                    "Unknown, duplicate or conflicting widget flags.",
                ));
            }
        }
    }
    if partial && approval.is_none() {
        return Err(Fault::bad("Partial approval requires --apply."));
    }
    let id = author.ok_or_else(|| Fault::bad("Select an administrator with --author ID."))?;
    let prefix = prefix.unwrap_or("wp_");
    let path = paths::ordinary(Path::new(input))?;
    if !path.is_file() {
        return Err(Fault::bad("Expected a regular local file."));
    }
    let data = wxr::read_dump(&path, sql::FILE_LIMIT)?;
    let mut report = plan(
        std::str::from_utf8(&data).map_err(|_| Fault::bad("Expected a UTF-8 dump."))?,
        prefix,
    )?;
    report.plan_sha256 = hash(&[base.as_bytes(), &id.to_be_bytes(), prefix.as_bytes(), &data]);
    report.dry_run = approval.is_none();
    if let Some(proof) = approval {
        if proof != report.plan_sha256 {
            return Err(Fault::conflict(
                "Run a fresh preview and review its digest.",
            ));
        }
        if report.skipped > 0 && !partial {
            return Err(Fault::conflict(
                "Review unsupported widgets before choosing --allow-partial.",
            ));
        }
        if report.supported == 0 {
            return Err(Fault::conflict("No supported widget drafts."));
        }
    }
    db::atomic(db, || {
        if crate::network::archived(db)? {
            return Err(Fault::conflict("Site is archived."));
        }
        let account = users::get(db, id)?;
        if account.role != Role::Administrator {
            return Err(Fault::denied());
        }
        let ctx = Ctx {
            db,
            root,
            base: base.to_owned(),
            prefix: String::new(),
            cookie: String::new(),
            post_access: None,
            registry: crate::extensions::Registry::load(db)?,
            clock: crate::clock::Clock::load(db)?,
            user: Some(Actor {
                id,
                name: account.name,
                role: account.role,
                nonce: String::new(),
                hash: String::new(),
                application: false,
            }),
        };
        stage(&ctx, &mut report)
    })?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(Fault::internal)?
    );
    Ok(())
}
