//! Check one export against the corresponding imported rows in a read-only
//! snapshot. No content, user data, attachment paths or source URLs in reports.
mod catalog;
use super::{
    CONTENT, DC, EXCERPT, Element, Import, MAX_XML, Report, WP, channel, children, document, field,
    integer, meta, metadata, normalized, read_dump, retained_key, source_name, stamp, value,
    values,
};
use crate::{
    clock::Zone,
    db,
    error::{Fault, Result},
    mysql, paths,
};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::json;
use std::{collections::HashSet, path::Path, time::Duration};

#[derive(Default, Serialize)]
struct Buckets {
    posts: usize,
    pages: usize,
    attachments: usize,
    synced_patterns: usize,
    navigation: usize,
    other: usize,
}
impl Buckets {
    fn count(&mut self, kind: &str) {
        let n = match kind {
            "post" => &mut self.posts,
            "page" => &mut self.pages,
            "attachment" => &mut self.attachments,
            "wp_block" => &mut self.synced_patterns,
            "wp_navigation" => &mut self.navigation,
            _ => &mut self.other,
        };
        *n += 1;
    }
}

#[derive(Default, Serialize)]
struct Checks {
    catalog: catalog::Counts,
    #[serde(skip_serializing_if = "Option::is_none")]
    public_paths: Option<crate::legacy_links::audit::Report>,
    source_by_kind: Buckets,
    matched_by_kind: Buckets,
    compare_uploads: bool,
    checked_originals: usize,
    expected_sizes: usize,
    #[serde(skip)]
    media_bytes: usize,
    source_items: usize,
    checked_items: usize,
    remapped_ids: usize,
    source_replies: usize,
    checked_replies: usize,
    modification_dates_omitted: usize,
    reply_dates_omitted: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    sql_history: Option<mysql::history::History>,
    rewritten_texts: usize,
    policy_private: usize,
    // These counters may overlap. No count is a percentage.
    differences: Differences,
}
#[derive(Default, Serialize, PartialEq)]
struct Differences {
    unpaired_sql_rows: usize,
    public_path_issues: usize,
    missing_items: usize,
    shared_targets: usize,
    type_changes: usize,
    status_changes: usize,
    now_public: usize,
    parent_changes: usize,
    page_attributes_changed: usize,
    discussion_policy_changed: usize,
    sticky_changes: usize,
    byline_changes: usize,
    slug_changes: usize,
    title_changes: usize,
    date_changes: usize,
    dates_unverifiable: usize,
    body_changes: usize,
    excerpt_changes: usize,
    metadata_changes: usize,
    #[serde(flatten)]
    catalog: catalog::Differences,
    missing_files: usize,
    missing_source_files: usize,
    unrecognized_source_files: usize,
    changed_originals: usize,
    missing_or_changed_sizes: usize,
    extra_sizes: usize,
    featured_image_changes: usize,
    missing_block_references: usize,
    unmatched_image_classes: usize,
    unmatched_caption_ids: usize,
    unresolved_media_links: usize,
    ambiguous_links: usize,
    missing_replies: usize,
    shared_reply_targets: usize,
    reply_relationship_changes: usize,
    reply_status_changes: usize,
    reply_body_changes: usize,
    reply_metadata_changes: usize,
    reply_identity_changes: usize,
    reply_type_changes: usize,
    reply_time_changes: usize,
    modification_changes: usize,
    #[serde(flatten)]
    history: mysql::history::Differences,
}

fn lookup(state: &Import<'_>, kind: &str, external: &str) -> Result<Option<i64>> {
    // Unlike the append-only importer, report a missing destination and
    // continue so that the remaining, independent records can be reviewed.
    match state.mapped(kind, external) {
        Err(e) if e.0 == axum::http::StatusCode::CONFLICT => Ok(None),
        answer => answer,
    }
}

fn expected_status<'a>(state: &Import<'_>, item: Element, kind: &str, status: &'a str) -> &'a str {
    if !field(item, "post_password").is_empty()
        || !(matches!(
            kind,
            "attachment" | "post" | "page" | "wp_block" | "wp_navigation"
        ) || state.registry.types.contains_key(kind))
    {
        return "private";
    }
    match status {
        "publish" | "draft" | "pending" | "future" | "private" | "trash" => status,
        "inherit" if kind == "attachment" => "inherit",
        _ => "private",
    }
}
fn retained(db: &Connection, table: &str, id: i64) -> Result<Vec<(String, String)>> {
    Ok(values(db, table, id)?
        .into_iter()
        .filter(|(k, _)| retained_key(k))
        .collect())
}
fn local(state: &Import<'_>, kind: &str, id: i64) -> Result<Option<i64>> {
    if id == 0 {
        Ok(Some(0))
    } else {
        lookup(state, kind, &id.to_string())
    }
}

fn checked_time(
    n: Element,
    gmt: &'static str,
    local: &'static str,
    zone: Zone,
    current: &str,
    omitted: &mut usize,
) -> Result<bool> {
    let mut probe = Report::default();
    let expected = stamp(n, gmt, local, zone, &mut probe)?;
    if probe.dates_defaulted != 0 {
        *omitted += 1;
        return Ok(false);
    }
    Ok(expected != current)
}

fn check_replies(
    state: &mut Import<'_>,
    node: Element,
    id: i64,
    out: &mut Checks,
    seen: &mut HashSet<i64>,
    targets: &mut HashSet<i64>,
) -> Result<()> {
    for n in children(node, Some(WP), "comment") {
        out.source_replies += 1;
        let old = integer(n, "comment_id")?;
        if old == 0 || !seen.insert(old) {
            return Err(Fault::bad("Invalid or duplicate comment ID."));
        }
        let Some(current) = local(state, "comment", old)? else {
            out.differences.missing_replies += 1;
            continue;
        };
        if !targets.insert(current) {
            out.differences.shared_reply_targets += 1;
            continue;
        }
        out.checked_replies += 1;
        let (post, parent, status, body, user, name, email, url, date, kind) = state.db.query_row(
            "SELECT comment_post_ID,comment_parent,comment_approved,comment_content,user_id,
            comment_author,comment_author_email,comment_author_url,comment_date,comment_type
            FROM wp_comments WHERE comment_ID=?",
            [current],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                ))
            },
        )?;
        let old_user = integer(n, "comment_user_id")?;
        let expected_user = state.by_author_id.get(&old_user).copied();
        out.differences.reply_identity_changes += usize::from(
            user != expected_user
                || old_user > 0 && expected_user.is_none()
                || name != field(n, "comment_author")
                || email != field(n, "comment_author_email")
                || url != field(n, "comment_author_url"),
        );
        let kind_in = field(n, "comment_type");
        out.differences.reply_type_changes += usize::from(
            kind != if kind_in.is_empty() {
                "comment"
            } else {
                &kind_in
            },
        );
        out.differences.reply_time_changes += usize::from(checked_time(
            n,
            "comment_date_gmt",
            "comment_date",
            state.source_zone,
            &date,
            &mut out.reply_dates_omitted,
        )?);
        let desired = match field(n, "comment_approved").as_str() {
            "1" | "approve" | "approved" => "approved",
            "spam" => "spam",
            "trash" => "trash",
            _ => "hold",
        };
        out.differences.reply_status_changes += usize::from(status != desired);
        let expected_parent = local(state, "comment", integer(n, "comment_parent")?)?;
        out.differences.reply_relationship_changes +=
            usize::from(post != id || expected_parent != Some(parent));
        let original = field(n, "comment_content");
        let expected = state.links.markup(&original, &mut state.report)?;
        out.rewritten_texts += usize::from(original != expected);
        out.differences.reply_body_changes += usize::from(body != expected);
        out.differences.reply_metadata_changes +=
            usize::from(retained(state.db, "commentmeta", current)? != meta(n, "commentmeta"));
    }
    Ok(())
}

fn check_item(
    state: &mut Import<'_>,
    out: &mut Checks,
    item: Element,
    id: i64,
    inherited_private: bool,
) -> Result<()> {
    let kind = field(item, "post_type");
    let source_status = field(item, "status");
    let status = if inherited_private {
        "private"
    } else {
        expected_status(state, item, &kind, &source_status)
    };
    let post = crate::posts::by_id(state.db, id)?;
    let d = &mut out.differences;
    out.checked_items += 1;
    out.matched_by_kind.count(&post.kind);
    out.policy_private += usize::from(status == "private" && source_status != "private");
    d.type_changes += usize::from(post.kind != kind);
    d.status_changes += usize::from(post.status != status);
    d.now_public += usize::from(
        (post.status == "publish" || post.status == "inherit" && post.kind == "attachment")
            && !matches!(status, "publish" | "inherit"),
    );
    let source_parent = integer(item, "post_parent")?;
    d.parent_changes += usize::from(local(state, "post", source_parent)? != Some(post.parent));
    let open = |field_name| {
        if field(item, field_name) == "open" {
            "open"
        } else {
            "closed"
        }
    };
    d.discussion_policy_changed +=
        usize::from(post.comments != open("comment_status") || post.pings != open("ping_status"));
    d.sticky_changes += usize::from(post.sticky != (integer(item, "is_sticky")? != 0));
    let login = value(item, Some(DC), "creator");
    let login = if login.is_empty() {
        "wpr-unattributed"
    } else {
        login.as_str()
    };
    d.byline_changes += usize::from(lookup(state, "author", login)? != Some(post.author));
    let raw_slug = normalized(&field(item, "post_name"));
    d.slug_changes += usize::from(!raw_slug.is_empty() && post.slug != raw_slug);
    d.title_changes += usize::from(post.title != value(item, None, "title"));
    let mut dates = Report::default();
    let published = stamp(
        item,
        "post_date_gmt",
        "post_date",
        state.source_zone,
        &mut dates,
    )?;
    if dates.dates_defaulted == 0 {
        d.date_changes += usize::from(post.date != published);
    } else {
        d.dates_unverifiable += 1;
    }
    d.modification_changes += usize::from(checked_time(
        item,
        "post_modified_gmt",
        "post_modified",
        state.source_zone,
        &post.modified,
        &mut out.modification_dates_omitted,
    )?);
    let raw = value(item, Some(CONTENT), "encoded");
    let (remapped, _, missing) = crate::blocks::remap(&raw, |kind, old| {
        if kind == "user" {
            Ok(state.by_author_id.get(&old).copied())
        } else {
            local(state, kind, old)
        }
    })?;
    d.missing_block_references += missing;
    let expected = state.links.markup(&remapped, &mut state.report)?;
    out.rewritten_texts += usize::from(raw != expected);
    d.body_changes += usize::from(post.content != expected);
    let summary = value(item, Some(EXCERPT), "encoded");
    let expected = state.links.markup(&summary, &mut state.report)?;
    out.rewritten_texts += usize::from(summary != expected);
    d.excerpt_changes += usize::from(post.excerpt != expected);
    let mut expected_meta = meta(item, "postmeta");
    d.page_attributes_changed += usize::from(
        post.menu_order != field(item, "menu_order").parse::<i64>().unwrap_or(0)
            || post.template != metadata(&expected_meta, "_wp_page_template"),
    );
    if kind == "attachment" {
        let has_file = state.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM media WHERE attachment=? AND length(bytes)>0)",
            [id],
            |r| r.get::<_, bool>(0),
        )?;
        d.missing_files += usize::from(!has_file);
        if let Some(folder) = state.uploads {
            if out.source_by_kind.attachments > 512 {
                return Err(Fault::bad("Compare at most 512 attachments per export."));
            }
            if let Some(raw) =
                super::local_file(folder, &metadata(&expected_meta, "_wp_attached_file"))?
            {
                out.media_bytes += raw.len();
                if out.media_bytes > 64 * 1024 * 1024 {
                    return Err(Fault::bad("Compare at most 64 MiB of media per export."));
                }
                if let Some(result) = crate::media::compare::compare(state.db, id, &raw)? {
                    out.checked_originals += 1;
                    out.expected_sizes += result.expected_sizes;
                    d.changed_originals += usize::from(has_file && !result.full_match);
                    d.missing_or_changed_sizes += result.changed_sizes;
                    d.extra_sizes += result.extra_sizes;
                } else {
                    d.unrecognized_source_files += 1;
                }
            } else {
                d.missing_source_files += 1;
            }
        }
    }
    let thumb = metadata(&expected_meta, "_thumbnail_id");
    if !thumb.is_empty() {
        let mapped = lookup(state, "post", &thumb)?;
        if let Some(image) = mapped.filter(|image| *image > 0 && *image == post.featured) {
            for (key, value) in &mut expected_meta {
                if key == "_thumbnail_id" {
                    *value = image.to_string();
                }
            }
        } else {
            d.featured_image_changes += 1;
        }
    } else if post.featured != 0 {
        d.featured_image_changes += 1;
    }
    d.metadata_changes += usize::from(retained(state.db, "postmeta", id)? != expected_meta);
    catalog::relationships(state, out, item, id, &kind, &post.format)?;
    Ok(())
}

fn inspect(
    db: &Connection,
    base: &str,
    xml: &str,
    zone: Zone,
    uploads: Option<&Path>,
    scope: Option<&mysql::AuditInput>,
) -> Result<Checks> {
    let doc = document(xml)?;
    if children(doc.root_element(), None, "channel").count() != 1 {
        return Err(Fault::bad("Expected a single source."));
    }
    let root = channel(doc.root_element())?;
    if children(root, Some(WP), "base_blog_url").count() > 1
        || children(root, Some(WP), "wxr_version").count() != 1
        || children(root, None, "link").count() > 1
    {
        return Err(Fault::bad("Ambiguous source."));
    }
    let source = source_name(root)?;
    // Do not call Import::begin: even a previously unseen source must never
    // cause table creation, account allocation or metadata writes here.
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='wxr_objects')",
        [],
        |r| r.get::<_, bool>(0),
    )? || !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM wxr_objects WHERE source=? AND kind='post')",
        [&source],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Fault::bad("No previous post import for this source."));
    }
    let mut state = Import::from_source(db, base, source, zone)?;
    state.uploads = uploads;
    let mut records = vec![];
    let mut seen = HashSet::new();
    let mut targets = HashSet::new();
    let mut out = Checks {
        compare_uploads: uploads.is_some(),
        ..Checks::default()
    };
    catalog::definitions(&mut state, root, &mut out)?;
    for item in children(root, None, "item") {
        super::visibility::validate(item)?;
        for key in ["post_name", "post_date", "post_date_gmt"] {
            if children(item, Some(WP), key).count() > 1 {
                return Err(Fault::bad("Ambiguous source item."));
            }
        }
        let old = integer(item, "post_id")?;
        if old == 0 || old > i64::MAX / 2 || !seen.insert(old) {
            return Err(Fault::bad("Invalid or repeated post ID."));
        }
        out.source_items += 1;
        out.source_by_kind.count(&field(item, "post_type"));
        let Some(id) = local(&state, "post", old)? else {
            out.differences.missing_items += 1;
            let n = children(item, Some(WP), "comment").count();
            out.source_replies += n;
            out.differences.missing_replies += n;
            continue;
        };
        if !targets.insert(id) {
            out.differences.shared_targets += 1;
        }
        out.remapped_ids += usize::from(id != old);
        state.track_links(item, old)?;
        records.push((item, id));
    }
    if out.source_items == 0 {
        return Err(Fault::bad("No posts to compare."));
    }
    let mut replies = HashSet::new();
    let mut reply_targets = HashSet::new();
    let restricted = super::visibility::restricted(&state, root)?;
    for (item, id) in records {
        let inherited_private = restricted.contains(&integer(item, "post_id")?);
        check_item(&mut state, &mut out, item, id, inherited_private)?;
        check_replies(
            &mut state,
            item,
            id,
            &mut out,
            &mut replies,
            &mut reply_targets,
        )?;
    }
    if let Some(input) = scope {
        out.sql_history = Some(input.compare(
            db,
            &state.source,
            zone,
            &state.links,
            &mut state.report,
            &mut out.differences.history,
        )?);
    }
    out.differences.unmatched_image_classes = state.report.unmatched_image_classes;
    out.differences.unmatched_caption_ids = state.report.unmatched_caption_ids;
    out.differences.unresolved_media_links = state.report.unresolved_media_urls;
    out.differences.ambiguous_links = state.report.ambiguous_urls;
    Ok(out)
}

fn audit(
    path: &Path,
    base: &str,
    xml: &str,
    zone: Option<Zone>,
    uploads: Option<&Path>,
    scope: Option<&mysql::AuditInput>,
    public_paths: Option<bool>,
) -> Result<Checks> {
    let db = Connection::open_with_flags(
        paths::ordinary(path)?,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    let tx = db.unchecked_transaction()?;
    if tx.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? != db::SCHEMA_VERSION {
        return Err(Fault::conflict(
            "Current database schema required; audit never upgrades sites.",
        ));
    }
    let zone = match zone {
        Some(zone) => zone,
        None => Zone::load(&tx)?,
    };
    let mut report = inspect(&tx, base, xml, zone, uploads, scope)?;
    if let Some(old) = public_paths {
        let root = path
            .parent()
            .ok_or_else(|| Fault::bad("Expected a database directory."))?;
        let checked =
            crate::legacy_links::audit::compare(&tx, root, base, super::redirect_input(xml)?, old)?;
        report.differences.public_path_issues = checked.differences();
        report.public_paths = Some(checked);
    }
    tx.rollback()?;
    Ok(report)
}

pub fn command(path: &Path, base: &str, args: &[String]) -> Result<()> {
    let [format, input, flags @ ..] = args else {
        return Err(Fault::bad("Expected wxr or mysql and one export file."));
    };
    let sql = match format.as_str() {
        "mysql" => true,
        "wxr" => false,
        _ => return Err(Fault::bad("Expected wxr or mysql.")),
    };
    let mut prefix = None;
    let mut blog = None;
    let mut source = None;
    let mut permalinks = false;
    let mut strict = false;
    let mut settings = false;
    let mut public_paths = false;
    let mut old_slugs = false;
    let mut uploads = None;
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        let mut value = || {
            flags
                .next()
                .map(String::as_str)
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .ok_or_else(|| Fault::bad("Missing option value."))
        };
        match flag.as_str() {
            "--prefix" if sql && prefix.is_none() => prefix = Some(value()?),
            "--blog-id" if sql && blog.is_none() => blog = Some(mysql::blog_id(value()?)?),
            "--source-url" if sql && source.is_none() => source = Some(value()?),
            "--source-permalinks" if sql && !permalinks => permalinks = true,
            "--uploads" if uploads.is_none() => {
                uploads = Some(paths::ordinary(Path::new(value()?))?)
            }
            "--settings" if sql && !settings => settings = true,
            "--public-paths" if !public_paths => public_paths = true,
            "--old-slugs" if !old_slugs => old_slugs = true,
            "--strict" if !strict => strict = true,
            _ => {
                return Err(Fault::bad(
                    "Unknown, repeated or inapplicable audit option.",
                ));
            }
        }
    }
    if old_slugs && !public_paths || public_paths && sql && !permalinks {
        return Err(Fault::bad(
            "Use --old-slugs with --public-paths; SQL path checks require --source-permalinks.",
        ));
    }
    if uploads.as_ref().is_some_and(|folder| !folder.is_dir()) {
        return Err(Fault::bad("Expected an uploads directory."));
    }
    let input = paths::ordinary(Path::new(input))?;
    if !input.is_file() {
        return Err(Fault::bad("A regular export file is required."));
    }
    let raw = read_dump(&input, MAX_XML)?;
    let text = std::str::from_utf8(&raw).map_err(|_| Fault::bad("Expected a UTF-8 export."))?;
    let scope = if sql {
        Some(
            mysql::audit_source(
                text,
                prefix.unwrap_or("wp_"),
                source,
                permalinks,
                settings,
                blog,
            )
            .map_err(|_| Fault::bad("Cannot normalize this dump with the supplied options."))?,
        )
    } else {
        None
    };
    let (xml, zone) = scope
        .as_ref()
        .map_or((text, None), |input| (input.xml.as_str(), input.zone));
    let mut report=audit(path,base,xml,zone,uploads.as_deref(),scope.as_ref(),public_paths.then_some(old_slugs))
    .map_err(|_|Fault::bad("Unable to compare. Check the site, schema, export format and previously imported source."))?;
    if let Some(sql) = &scope {
        report.differences.unpaired_sql_rows = sql.unpaired_comments
            + sql.unpaired_postmeta
            + sql.unpaired_relationships
            + sql.missing_taxonomy_rows
            + sql.unpaired_commentmeta
            + sql.unpaired_termmeta
            + sql.unclassified_terms
            + sql.orphan_term_parents
            + sql.unresolved_sql_authors;
    }
    let needs_review = report.differences != Differences::default();
    println!(
        "{}",
        json!({"format":"wordpress-rust/import-audit-v1","input":format,"read_only":true,"mysql":scope,"needs_review":needs_review,"checks":report})
    );
    if strict && needs_review {
        return Err(Fault::conflict("Review migration differences."));
    }
    Ok(())
}
