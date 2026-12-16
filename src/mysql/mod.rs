//! Offline, single-site WordPress database import from MySQL/MariaDB data dumps.
//! Accept only inert literal rows; share WordPress object remapping and transaction
//! semantics with WXR. The source database and its users are never contacted.
mod blog_review;
pub(crate) mod history;
mod source_links;
mod sql;
pub use sql::capture_query;
pub mod widgets;
use self::sql::{Dump, Fields, Row};
use crate::{
    data::{date, link},
    db,
    error::{Fault, Result},
    permalink,
    wxr::{self, pairs, tag, wp, xml},
};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write as _,
    path::Path,
};

#[derive(Debug, Default, Serialize)]
pub struct Report {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network_referenced_users: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blog_plan_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site_logo_source: Option<&'static str>,
    pub content: wxr::Report,
    pub core_rows: usize,
    pub ignored_inserts: usize,
    pub ignored_control_or_schema_statements: usize,
    pub discarded_options: usize,
    pub ignored_transient_posts: usize,
    pub revisions: usize,
    pub skipped_existing_revisions: usize,
    pub orphan_revisions: usize,
    pub source_permalinks_indexed: usize,
    pub source_permalinks_unavailable: usize,
    pub source_front_pages_skipped: usize,
    pub missing_relationships: usize,
    pub applied_settings: Vec<String>,
    pub unsupported_settings: Vec<String>,
}
#[derive(Default)]
pub struct Options<'a> {
    pub prefix: Option<&'a str>,
    pub source_url: Option<&'a str>,
    pub source_permalinks: bool,
    pub uploads: Option<&'a Path>,
    pub dry_run: bool,
    pub settings: bool,
}
fn keyed<'a>(list: &'a [Row], key: &str) -> Result<BTreeMap<i64, &'a Row>> {
    let mut index = BTreeMap::new();
    for item in list {
        if index.insert(item.id(key)?, item).is_some() {
            return Err(Fault::bad(format!("Duplicated {key} in dump.")));
        }
    }
    Ok(index)
}
fn groups<'a>(list: &'a [Row], key: &str) -> Result<HashMap<i64, Vec<&'a Row>>> {
    let mut index = HashMap::<_, Vec<_>>::new();
    for item in list {
        index.entry(item.id(key)?).or_default().push(item);
    }
    Ok(index)
}
fn fields(out: &mut String, group: Option<&Vec<&Row>>, name: &str) {
    for pair in group.into_iter().flatten() {
        pairs(out, name, pair.text("meta_key"), pair.text("meta_value"));
    }
}
// Only WordPress's numbered list of sticky post IDs; never hydrate PHP objects.
fn sticky(raw: &str) -> Result<HashSet<i64>> {
    if raw.is_empty() {
        return Ok(HashSet::new());
    }
    let shape = Regex::new(r#"^a:(\d+):\{(?:i:\d+;(?:i:\d+;|s:\d+:"\d+";))*\}$"#).unwrap();
    let Some(all) = shape.captures(raw) else {
        return Err(Fault::bad("Unsupported sticky_posts format."));
    };
    let pair = Regex::new(r#"i:\d+;(?:i:(\d+);|s:\d+:"(\d+)";)"#).unwrap();
    let mut list = HashSet::new();
    for entry in pair.captures_iter(raw) {
        let id = entry
            .get(1)
            .or(entry.get(2))
            .and_then(|s| s.as_str().parse::<i64>().ok())
            .filter(|x| *x > 0)
            .ok_or_else(|| Fault::bad("Invalid sticky post ID."))?;
        list.insert(id);
    }
    if all[1].parse::<usize>().ok() != Some(list.len()) {
        return Err(Fault::bad("Inconsistent sticky post count."));
    }
    Ok(list)
}
type OptionsMap<'a> = HashMap<&'a str, &'a str>;
fn transient(row: &Row) -> bool {
    row.text("post_status") == "auto-draft"
        || matches!(
            row.text("post_type"),
            "customize_changeset"
                | "oembed_cache"
                | "user_request"
                | "wp_font_face"
                | "wp_font_family"
        )
}
pub(crate) fn inventory(
    input: &str,
    prefix: &str,
    registry: Option<&crate::extensions::Registry>,
) -> Result<crate::plugin_inventory::Inventory> {
    let mut info = crate::plugin_inventory::Mysql {
        read_blocks: registry.is_some(),
        ..Default::default()
    };
    let dump = sql::read_mode(input, prefix, Some(&mut info))?;
    info.ignored_inserts = dump.ignored_inserts;
    info.excluded_options = dump.discarded_options;
    let mut report = crate::plugin_inventory::Inventory::new("mysql", registry.is_some());
    let posts = keyed(dump.rows("posts"), "id")?;
    for post in posts.values() {
        let kind = post.text("post_type");
        report.post(kind);
        if let (Some(audit), Some(registry)) = (&mut report.blocks, registry) {
            audit.inspect(registry, kind, post.text("post_content"));
        }
    }
    for (id, group) in groups(dump.rows("postmeta"), "post_id")? {
        let kind = match posts.get(&id) {
            Some(post) if post.text("post_type") != "revision" && !transient(post) => {
                post.text("post_type")
            }
            _ => {
                info.postmeta_without_importable_owner += group.len();
                ""
            }
        };
        report.postmeta.owner(
            kind,
            group
                .iter()
                .map(|row| (row.text("meta_key"), row.text("meta_value"))),
        );
    }
    for (meta, table, key) in [
        (&mut report.termmeta, "termmeta", "term_id"),
        (&mut report.commentmeta, "commentmeta", "comment_id"),
    ] {
        for group in groups(dump.rows(table), key)?.values() {
            meta.owner(
                "",
                group
                    .iter()
                    .map(|row| (row.text("meta_key"), row.text("meta_value"))),
            );
        }
    }
    report.mysql = Some(info);
    Ok(report)
}
fn to_wxr(
    dump: &Dump,
    source: &str,
    opts: &OptionsMap,
    report: &mut Report,
    source_permalinks: bool,
) -> Result<String> {
    let mut out = wxr::header();
    tag(&mut out, "link", source);
    wp(&mut out, "wxr_version", "1.2");
    wp(&mut out, "base_blog_url", source);
    let authors = keyed(dump.rows("users"), "id")?;
    let terms = keyed(dump.rows("terms"), "term_id")?;
    let taxonomy = keyed(dump.rows("term_taxonomy"), "term_taxonomy_id")?;
    let mut relationships = groups(dump.rows("term_relationships"), "object_id")?;
    // Preserve the source's relative within-taxonomy ordering. Equal ranks
    // keep their dump order; the native table stores dense 0-based ranks.
    for entries in relationships.values_mut() {
        let mut ordered = Vec::with_capacity(entries.len());
        for row in entries.iter() {
            let raw = row.text("term_order");
            let order = if raw.is_empty() {
                0
            } else {
                raw.parse::<i64>()
                    .map_err(|_| Fault::bad("Invalid relationship order."))?
            };
            ordered.push((order, *row));
        }
        ordered.sort_by_key(|(order, _)| *order);
        *entries = ordered.into_iter().map(|(_, row)| row).collect();
    }
    let termmeta = groups(dump.rows("termmeta"), "term_id")?;
    let postmeta = groups(dump.rows("postmeta"), "post_id")?;
    let comments = groups(dump.rows("comments"), "comment_post_id")?;
    let commentmeta = groups(dump.rows("commentmeta"), "comment_id")?;
    let starred = sticky(opts.get("sticky_posts").copied().unwrap_or(""))?;
    let mut upload_root = opts
        .get("upload_url_path")
        .copied()
        .filter(|s| !s.is_empty() && link(s).is_ok())
        .map(|s| s.trim_end_matches('/').to_owned())
        .unwrap_or_else(|| format!("{source}/wp-content/uploads"));
    if let Some(blog) = dump.network_blog.filter(|id| *id > 1) {
        write!(upload_root, "/sites/{blog}").unwrap();
    }
    for (&id, user) in &authors {
        if user.text("user_login").is_empty() {
            return Err(Fault::bad("Author is missing a login name."));
        }
        out.push_str("<wp:author>\n");
        wp(&mut out, "author_id", id);
        wp(&mut out, "author_login", user.text("user_login"));
        wp(&mut out, "author_email", user.text("user_email"));
        wp(&mut out, "author_display_name", user.text("display_name"));
        out.push_str("</wp:author>\n");
    }
    for row in taxonomy.values() {
        let id = row.id("term_id")?;
        let term = terms
            .get(&id)
            .ok_or_else(|| Fault::bad("Term taxonomy refers to a missing term."))?;
        out.push_str("<wp:term>\n");
        wp(&mut out, "term_id", id);
        wp(&mut out, "term_taxonomy", row.text("taxonomy"));
        wp(&mut out, "term_slug", term.text("slug"));
        wp(&mut out, "term_name", term.text("name"));
        wp(&mut out, "term_description", row.text("description"));
        if let Some(parent) = terms.get(&row.optional_id("parent")?) {
            wp(&mut out, "term_parent", parent.text("slug"));
        }
        fields(&mut out, termmeta.get(&id), "termmeta");
        out.push_str("</wp:term>\n");
        if out.len() as u64 > sql::FILE_LIMIT {
            return Err(Fault::bad("Expanded post data too large."));
        }
    }
    let posts = keyed(dump.rows("posts"), "id")?;
    let links = if source_permalinks {
        source_links::Source {
            posts: &posts,
            authors: &authors,
            terms: &terms,
            tax: &taxonomy,
            relationships: &relationships,
            options: opts,
        }
        .index(source, report)?
    } else {
        BTreeMap::new()
    };
    for (&id, row) in &posts {
        if row.text("post_type") == "revision" {
            continue;
        }
        if transient(row) {
            report.ignored_transient_posts += 1;
            continue;
        }
        if row.text("post_status").is_empty()
            || row.text("post_type").is_empty()
            || !row.contains_key("post_password")
        {
            return Err(Fault::bad(
                "Posts must include post_type, post_status and post_password to determine privacy.",
            ));
        }
        out.push_str("<item>\n");
        let user = row.optional_id("post_author")?;
        let login = authors
            .get(&user)
            .map(|u| u.text("user_login"))
            .unwrap_or("");
        tag(&mut out, "title", row.text("post_title"));
        if let Some(link) = links.get(&id) {
            tag(&mut out, "link", link);
        }
        tag(&mut out, "dc:creator", login);
        tag(&mut out, "guid", row.text("guid"));
        tag(&mut out, "content:encoded", row.text("post_content"));
        tag(&mut out, "excerpt:encoded", row.text("post_excerpt"));
        wp(&mut out, "post_id", id);
        wp(&mut out, "status", row.text("post_status"));
        wp(&mut out, "is_sticky", i32::from(starred.contains(&id)));
        for key in [
            "post_name",
            "post_type",
            "post_date",
            "post_date_gmt",
            "post_modified",
            "post_modified_gmt",
            "post_password",
            "post_parent",
            "menu_order",
            "comment_status",
            "ping_status",
        ] {
            wp(&mut out, key, row.text(key));
        }
        if row.text("post_type") == "attachment" {
            let path = postmeta
                .get(&id)
                .into_iter()
                .flatten()
                .find(|item| item.text("meta_key") == "_wp_attached_file")
                .map(|item| item.text("meta_value"))
                .unwrap_or_default();
            let old = if path.is_empty() {
                row.text("guid").to_owned()
            } else {
                format!("{upload_root}/{path}")
            };
            wp(&mut out, "attachment_url", old);
        }
        fields(&mut out, postmeta.get(&id), "postmeta");
        for assoc in relationships.get(&id).into_iter().flatten() {
            let Some(tax) = taxonomy.get(&assoc.id("term_taxonomy_id")?) else {
                report.missing_relationships += 1;
                continue;
            };
            let term = terms
                .get(&tax.id("term_id")?)
                .ok_or_else(|| Fault::bad("Unknown term."))?;
            writeln!(
                out,
                r#"<category domain="{}" nicename="{}">{}</category>"#,
                xml(tax.text("taxonomy")),
                xml(term.text("slug")),
                xml(term.text("name"))
            )
            .unwrap();
            if out.len() as u64 > sql::FILE_LIMIT {
                return Err(Fault::bad("Expanded term data too large."));
            }
        }
        for comment in comments.get(&id).into_iter().flatten() {
            let cid = comment.id("comment_id")?;
            out.push_str("<wp:comment>\n");
            wp(&mut out, "comment_id", cid);
            wp(&mut out, "comment_user_id", comment.optional_id("user_id")?);
            for key in [
                "comment_author",
                "comment_author_email",
                "comment_author_url",
                "comment_date",
                "comment_date_gmt",
                "comment_content",
                "comment_approved",
                "comment_type",
                "comment_parent",
            ] {
                wp(&mut out, key, comment.text(key));
            }
            fields(&mut out, commentmeta.get(&cid), "commentmeta");
            out.push_str("</wp:comment>\n");
        }
        out.push_str("</item>\n");
        if out.len() as u64 > sql::FILE_LIMIT {
            return Err(Fault::bad("Expanded post data too large."));
        }
    }
    out.push_str("</channel></rss>\n");
    Ok(out)
}
fn mapped(db: &Connection, source: &str, kind: &str, external: &str) -> Result<Option<i64>> {
    Ok(db
        .query_row(
            "SELECT local_id FROM wxr_objects WHERE source=? AND kind=? AND external_id=?",
            params![source, kind, external],
            |r| r.get(0),
        )
        .optional()?)
}
fn revisions(
    db: &Connection,
    dump: &Dump,
    source: &str,
    report: &mut Report,
    zone: crate::clock::Zone,
    links: &wxr::ImportedLinks,
) -> Result<()> {
    let users = keyed(dump.rows("users"), "id")?;
    let fields = groups(dump.rows("postmeta"), "post_id")?;
    let registry = crate::extensions::Registry::load(db)?;
    for (&id, row) in &keyed(dump.rows("posts"), "id")? {
        if row.text("post_type") != "revision" {
            continue;
        }
        if mapped(db, source, "revision", &id.to_string())?.is_some() {
            report.skipped_existing_revisions += 1;
            continue;
        }
        let Some(parent) = mapped(db, source, "post", row.text("post_parent"))? else {
            report.orphan_revisions += 1;
            continue;
        };
        let post = crate::posts::by_id(db, parent)?;
        let lookup = |id| -> Result<Option<i64>> {
            if let Some(a) = users.get(&id) {
                mapped(db, source, "author", a.text("user_login"))
            } else {
                Ok(None)
            }
        };
        let author = lookup(row.optional_id("post_author")?)?.unwrap_or(post.author);
        let mut timestamp = post.modified.clone();
        for (gmt, local) in [
            ("post_modified_gmt", "post_modified"),
            ("post_date_gmt", "post_date"),
        ] {
            if let Ok(stamp) = date(row.text(gmt)) {
                timestamp = stamp;
                break;
            }
            if date(row.text(local)).is_ok() {
                timestamp = zone.to_utc(row.text(local))?;
                report.content.local_dates_converted += 1;
                break;
            }
        }
        let (body, changed, missing) =
            crate::blocks::remap(row.text("post_content"), |kind, old| {
                if kind == "user" {
                    lookup(old)
                } else {
                    mapped(db, source, kind, &old.to_string())
                }
            })?;
        report.content.remapped_block_ids += changed;
        report.content.missing_block_ids += missing;
        let body = links.markup(&body, &mut report.content)?;
        let excerpt = links.markup(row.text("post_excerpt"), &mut report.content)?;
        // Preserve autosave history as independent reviews, never replace an author's active draft.
        let mut candidates = fields
            .get(&id)
            .into_iter()
            .flatten()
            .filter(|item| item.text("meta_key") == "footnotes");
        let notes = candidates
            .next()
            .map(|item| item.text("meta_value"))
            .filter(|raw| {
                registry.core_notes(&post.kind)
                    && candidates.next().is_none()
                    && crate::footnotes::valid(raw)
            });
        db.execute("INSERT INTO revisions(post_id,author,date,title,content,excerpt,autosave,footnotes) VALUES(?,?,?,?,?,?,0,?)",params![parent,author,timestamp,row.text("post_title"),body,excerpt,notes])?;
        let local = db.last_insert_rowid();
        db.execute(
            "INSERT INTO wxr_objects(source,kind,external_id,local_id) VALUES(?,'revision',?,?)",
            params![source, id.to_string(), local],
        )?;
        report.revisions += 1;
    }
    Ok(())
}
fn settings_values<'a>(
    db: &Connection,
    source: &str,
    options: &OptionsMap<'a>,
    report: &mut Report,
    branding: fn(&Connection, &str, i64) -> Result<bool>,
) -> Result<BTreeMap<&'a str, String>> {
    let mut values = BTreeMap::<&str, String>::new();
    if let Some(zone) = source_zone(options)? {
        values.insert("timezone_string", zone.name());
    }
    for (&name, &val) in options {
        let mapped_value = match name {
            "timezone_string" | "gmt_offset" => continue,
            "date_format" | "time_format"
                if !val.trim().is_empty()
                    && val.len() <= 80
                    && !val.chars().any(char::is_control) =>
            {
                Some(val.into())
            }
            "WPLANG" if matches!(val, "en_US" | "ja") => Some(val.into()),
            "blogname" if !val.trim().is_empty() && val.len() <= 250 => Some(val.into()),
            "blogdescription" if val.len() <= 4096 => Some(val.into()),
            "permalink_structure" if permalink::validate(val).is_ok() => Some(val.into()),
            "category_base" | "tag_base" => crate::terms::bases::normalize(name, val).ok(),
            "default_comment_status" if matches!(val, "open" | "closed") => Some(val.into()),
            "close_comments_days_old"
                if val
                    .parse::<i64>()
                    .is_ok_and(|n| (0..=crate::comments::MAX_DAYS).contains(&n)) =>
            {
                Some(val.into())
            }
            "thread_comments"
            | "page_comments"
            | "comment_registration"
            | "close_comments_for_old_posts"
                if matches!(val, "0" | "1" | "") =>
            {
                Some(if val == "1" { "1".into() } else { "0".into() })
            }
            "default_comments_page" if matches!(val, "oldest" | "newest") => Some(val.into()),
            "comment_order" if matches!(val, "asc" | "desc") => Some(val.into()),
            "thread_comments_depth"
                if val.parse::<usize>().is_ok_and(|i| (2..=10).contains(&i)) =>
            {
                Some(val.into())
            }
            "posts_per_page" | "posts_per_rss" | "comments_per_page"
                if val.parse::<usize>().is_ok_and(|i| (1..=100).contains(&i)) =>
            {
                Some(val.into())
            }
            "start_of_week" if val.parse::<usize>().is_ok_and(|i| i <= 6) => Some(val.into()),
            key if crate::media::policy::dimension(key) || key == "thumbnail_crop" => {
                crate::media::policy::imported(key, val)
            }
            "blog_public" | "rss_use_excerpt" | "use_smilies" if matches!(val, "0" | "1") => {
                Some(val.into())
            }
            "default_post_format" if matches!(val, "0" | "standard") => Some("0".into()),
            "default_post_format" if crate::posts::FORMATS.contains(&val) => Some(val.into()),
            "site_logo" | "site_icon" if val.is_empty() => None,
            "site_logo" | "site_icon" if val == "0" => Some(val.into()),
            "site_logo" | "site_icon" => {
                if let Some(id) = mapped(db, source, "post", val)?
                    && branding(db, name, id)?
                {
                    Some(id.to_string())
                } else {
                    None
                }
            }
            "default_category" => {
                if let Some(id) = mapped(db, source, "term", val)?
                    && crate::terms::get(db, "category", id).is_ok()
                {
                    Some(id.to_string())
                } else {
                    None
                }
            }
            "wp_page_for_privacy_policy" if val == "0" => Some(val.into()),
            "wp_page_for_privacy_policy" => {
                if let Some(id) = mapped(db, source, "post", val)?
                    && crate::posts::get(db, "page", id).is_ok_and(|p| p.status != "trash")
                {
                    Some(id.to_string())
                } else {
                    None
                }
            }
            "page_on_front" | "page_for_posts" if val == "0" => Some(val.into()),
            "page_on_front" | "page_for_posts" => {
                if let Some(id) = mapped(db, source, "post", val)?
                    && crate::posts::get(db, "page", id).is_ok_and(|p| p.status == "publish")
                {
                    Some(id.to_string())
                } else {
                    None
                }
            }
            "show_on_front" if matches!(val, "page" | "posts") => Some(val.into()),
            "home" | "siteurl" | "sticky_posts" | "upload_url_path" => continue,
            _ => None,
        };
        if let Some(value) = mapped_value {
            values.insert(name, value);
        } else {
            report.unsupported_settings.push(name.to_owned());
        }
    }
    // An explicitly malformed cutoff must not silently become the native
    // fourteen-day default under an apparently migrated "enabled" flag.
    if values
        .get("close_comments_for_old_posts")
        .is_some_and(|s| s == "1")
        && options.contains_key("close_comments_days_old")
        && !values.contains_key("close_comments_days_old")
    {
        values.remove("close_comments_for_old_posts");
        report
            .unsupported_settings
            .push("close_comments_for_old_posts".into());
    }
    if values.get("show_on_front").is_some_and(|s| s == "page")
        && !values.get("page_on_front").is_some_and(|s| s != "0")
    {
        values.remove("show_on_front");
        report.unsupported_settings.push("show_on_front".to_owned());
    }
    if values.contains_key("category_base")
        || values.contains_key("tag_base")
        || values.contains_key("permalink_structure")
    {
        let registry = crate::extensions::Registry::load(db)?;
        let check = |values: &BTreeMap<&str, String>| {
            crate::terms::bases::validate(
                db,
                &registry,
                values.get("category_base").map(String::as_str),
                values.get("tag_base").map(String::as_str),
                values.get("permalink_structure").map(String::as_str),
            )
        };
        // Prefix collisions are a review item, not permission to hijack a
        // migrated page or silently discard an existing archive.
        if let Err(error) = check(&values) {
            if error.0 != axum::http::StatusCode::CONFLICT {
                return Err(error);
            }
            for key in crate::terms::bases::KEYS {
                if values.remove(key).is_some() {
                    report.unsupported_settings.push(key.into());
                }
            }
            if let Err(error) = check(&values) {
                if error.0 != axum::http::StatusCode::CONFLICT
                    || values.remove("permalink_structure").is_none()
                {
                    return Err(error);
                }
                report
                    .unsupported_settings
                    .push("permalink_structure".into());
            }
        }
    }
    Ok(values)
}
fn settings(
    db: &Connection,
    source: &str,
    options: &OptionsMap,
    report: &mut Report,
) -> Result<()> {
    let values = settings_values(db, source, options, report, crate::media::branding::prepare)?;
    for (k, value) in values {
        db::set(db, k, &value)?;
        report.applied_settings.push(k.to_owned());
    }
    report.unsupported_settings.sort();
    Ok(())
}
fn source_zone(options: &OptionsMap) -> Result<Option<crate::clock::Zone>> {
    if !options.contains_key("timezone_string") && !options.contains_key("gmt_offset") {
        return Ok(None);
    }
    crate::clock::Zone::from_options(
        options.get("timezone_string").copied().unwrap_or(""),
        options.get("gmt_offset").copied().unwrap_or("0"),
    )
    .map(Some)
}
fn source_options<'a>(
    dump: &'a Dump,
    source_url: Option<&'a str>,
) -> Result<(OptionsMap<'a>, &'a str)> {
    let mut opts = OptionsMap::new();
    for row in dump.rows("options") {
        if opts
            .insert(row.text("option_name"), row.text("option_value"))
            .is_some()
        {
            return Err(Fault::bad(
                "Repeated option: expected a single source site.",
            ));
        }
    }
    if let Some(id) = dump.legacy_logo.as_deref() {
        opts.entry("site_logo").or_insert(id);
    }
    let source = source_url
        .or_else(|| opts.get("home").copied())
        .or_else(|| opts.get("siteurl").copied())
        .unwrap_or_default()
        .trim_end_matches('/');
    if source.is_empty()
        || source.len() > 2048
        || source.contains(['#', '?'])
        || link(source).is_err()
    {
        return Err(Fault::bad(
            "Specify a valid --source-url or include the home option in the dump.",
        ));
    }
    Ok((opts, source))
}
pub(crate) fn blog_id(raw: &str) -> Result<u32> {
    raw.parse::<u32>()
        .ok()
        .filter(|id| *id > 0 && id.to_string() == raw)
        .ok_or_else(|| Fault::bad("Use a positive decimal blog ID without leading zeros."))
}
fn selected(
    sql: &str,
    prefix: &str,
    source_url: Option<&str>,
    links: bool,
    blog: Option<u32>,
    settings: bool,
) -> Result<Dump> {
    if let Some(id) = blog {
        if source_url.is_some() {
            return Err(Fault::bad(
                "Do not override an explicitly selected network site's source URL.",
            ));
        }
        sql::network::select(sql, prefix, id, links, settings)
    } else if settings {
        sql::read_for_settings(sql, prefix, links)
    } else if links {
        sql::read_for_links(sql, prefix)
    } else {
        sql::read(sql, prefix)
    }
}
pub(crate) fn discussion_input(
    sql: &str,
    prefix: &str,
    source_url: Option<&str>,
    blog: Option<u32>,
) -> Result<(String, Option<crate::clock::Zone>)> {
    let dump = selected(sql, prefix, source_url, false, blog, false)?;
    let (opts, source) = source_options(&dump, source_url)?;
    let posts = keyed(dump.rows("posts"), "id")?;
    for row in dump.rows("comments") {
        let post = posts
            .get(&row.id("comment_post_id")?)
            .filter(|p| p.text("post_type") != "revision" && !transient(p));
        if post.is_none() {
            return Err(Fault::bad(
                "Include matching non-transient source posts for every SQL comment.",
            ));
        }
    }
    let xml = to_wxr(&dump, source, &opts, &mut Report::default(), false)?;
    Ok((xml, source_zone(&opts)?))
}
#[derive(Default, Serialize)]
pub(crate) struct AuditInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    network_referenced_users: Option<usize>,
    #[serde(skip)]
    dump: Dump,
    check_settings: bool,
    #[serde(skip)]
    pub xml: String,
    #[serde(skip)]
    pub zone: Option<crate::clock::Zone>,
    skipped_transient_posts: usize,
    excluded_revisions: usize,
    ignored_inserts: usize,
    excluded_options: usize,
    pub unpaired_postmeta: usize,
    pub unpaired_comments: usize,
    pub unpaired_relationships: usize,
    pub missing_taxonomy_rows: usize,
    pub unpaired_commentmeta: usize,
    pub unpaired_termmeta: usize,
    pub unclassified_terms: usize,
    pub orphan_term_parents: usize,
    pub unresolved_sql_authors: usize,
}
pub(crate) fn audit_source(
    sql: &str,
    prefix: &str,
    source_url: Option<&str>,
    permalinks: bool,
    check_settings: bool,
    blog: Option<u32>,
) -> Result<AuditInput> {
    let dump = selected(sql, prefix, source_url, permalinks, blog, check_settings)?;
    let (opts, source) = source_options(&dump, source_url)?;
    let mut report = Report::default();
    let xml = to_wxr(&dump, source, &opts, &mut report, permalinks)?;
    let posts = keyed(dump.rows("posts"), "id")?;
    let mut input = AuditInput {
        network_referenced_users: blog.map(|_| dump.rows("users").len()),
        zone: source_zone(&opts)?,
        xml,
        check_settings,
        skipped_transient_posts: report.ignored_transient_posts,
        excluded_revisions: posts
            .values()
            .filter(|p| p.text("post_type") == "revision")
            .count(),
        ignored_inserts: dump.ignored_inserts,
        excluded_options: dump.discarded_options,
        missing_taxonomy_rows: report.missing_relationships,
        ..Default::default()
    };
    // Include relationships that have no owner in this dump separately.
    // Revisions and transient objects deliberately have no WXR item here.
    for (table, column, counter) in [
        ("postmeta", "post_id", &mut input.unpaired_postmeta),
        ("comments", "comment_post_id", &mut input.unpaired_comments),
        (
            "term_relationships",
            "object_id",
            &mut input.unpaired_relationships,
        ),
    ] {
        for row in dump.rows(table) {
            if !posts.contains_key(&row.id(column)?) {
                *counter += 1;
            }
        }
    }
    let comments = keyed(dump.rows("comments"), "comment_id")?;
    for row in dump.rows("commentmeta") {
        input.unpaired_commentmeta += usize::from(!comments.contains_key(&row.id("comment_id")?));
    }
    // A term can exist in wp_terms but be absent from the WXR intermediary
    // when there is no matching taxonomy. Count those omissions separately.
    let mut classified = HashSet::new();
    let mut taxonomy = HashSet::new();
    for row in dump.rows("term_taxonomy") {
        let id = row.id("term_id")?;
        classified.insert(id);
        taxonomy.insert((row.text("taxonomy"), id));
    }
    for row in dump.rows("terms") {
        input.unclassified_terms += usize::from(!classified.contains(&row.id("term_id")?));
    }
    for row in dump.rows("termmeta") {
        input.unpaired_termmeta += usize::from(!classified.contains(&row.id("term_id")?));
    }
    for row in dump.rows("term_taxonomy") {
        let old = row.optional_id("parent")?;
        input.orphan_term_parents +=
            usize::from(old != 0 && !taxonomy.contains(&(row.text("taxonomy"), old)));
    }
    let authors = keyed(dump.rows("users"), "id")?;
    for (table, key) in [("posts", "post_author"), ("comments", "user_id")] {
        for row in dump.rows(table) {
            let id = row.optional_id(key)?;
            input.unresolved_sql_authors += usize::from(id != 0 && !authors.contains_key(&id));
        }
    }
    input.dump = dump;
    Ok(input)
}

pub(crate) fn redirect_input(
    sql: &str,
    prefix: &str,
    source_url: Option<&str>,
    blog: Option<u32>,
) -> Result<crate::legacy_links::Input> {
    let dump = selected(sql, prefix, source_url, true, blog, false)?;
    let (opts, source) = source_options(&dump, source_url)?;
    let xml = to_wxr(&dump, source, &opts, &mut Report::default(), true)?;
    wxr::redirect_input(&xml)
}
pub fn import(db: &Connection, base: &str, sql: &str, options: &Options) -> Result<Report> {
    import_selected(db, base, sql, options, None, None)
}
fn import_selected(
    db: &Connection,
    base: &str,
    sql: &str,
    options: &Options,
    blog: Option<u32>,
    approval: Option<&str>,
) -> Result<Report> {
    let prefix = options.prefix.unwrap_or("wp_");
    let dump = selected(
        sql,
        prefix,
        options.source_url,
        options.source_permalinks,
        blog,
        options.settings,
    )?;
    let mut report = Report {
        site_logo_source: dump.legacy_logo.as_ref().map(|_| "theme_mods"),
        network_referenced_users: blog.map(|_| dump.rows("users").len()),
        core_rows: dump.rows,
        ignored_inserts: dump.ignored_inserts,
        ignored_control_or_schema_statements: dump.ignored_statements,
        discarded_options: dump.discarded_options,
        ..Default::default()
    };
    let (opts, source) = source_options(&dump, options.source_url)?;
    let xml = to_wxr(&dump, source, &opts, &mut report, options.source_permalinks)?;
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)?;
    if options.settings
        && db.query_row("SELECT EXISTS(SELECT 1 FROM wp_posts)", [], |r| {
            r.get::<_, bool>(0)
        })?
    {
        return Err(Fault::conflict(
            "Settings import requires a freshly initialized empty site.",
        ));
    }
    let zone = source_zone(&opts)?.unwrap_or(crate::clock::Zone::load(db)?);
    if options.settings {
        crate::media::policy::early(db, &opts)?;
    }
    let (content, links) =
        wxr::import_with_links(db, base, &xml, options.uploads, options.dry_run, zone, None)?;
    report.content = content;
    if report.content.created + report.content.skipped_existing == 0 {
        return Err(Fault::bad("No importable posts were found."));
    }
    revisions(db, &dump, source, &mut report, zone, &links)?;
    if options.settings {
        settings(db, source, &opts, &mut report)?;
    }
    if let Some(id) = blog {
        let proof = blog_review::plan(db, base, source, sql, id, options, &report)?;
        if !options.dry_run && approval != Some(proof.as_str()) {
            return Err(Fault::conflict(
                "Selected blog or import results changed. Review a new dry run.",
            ));
        }
        report.blog_plan_sha256 = Some(proof);
    }
    if options.dry_run {
        tx.rollback()?;
    } else {
        tx.commit()?;
    }
    Ok(report)
}
pub fn command(db: &Connection, base: &str, args: &[String]) -> Result<()> {
    let (input, params) = args
        .split_first()
        .ok_or_else(|| Fault::bad("Expected a local dump filename."))?;
    let mut options = Options::default();
    let (mut blog, mut approval) = (None, None);
    let mut args = params.iter();
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .map(String::as_str)
                .ok_or_else(|| Fault::bad("Missing dump import flag value."))
        };
        match flag.as_str() {
            "--dry-run" => options.dry_run = true,
            "--settings" => options.settings = true,
            "--source-permalinks" => options.source_permalinks = true,
            "--blog-id" if blog.is_none() => blog = Some(blog_id(value()?)?),
            "--apply-blog" if approval.is_none() => approval = Some(value()?),
            "--prefix" if options.prefix.is_none() => options.prefix = Some(value()?),
            "--source-url" => options.source_url = Some(value()?),
            "--uploads" => options.uploads = Some(Path::new(value()?)),
            _ => return Err(Fault::bad("Unknown dump import flag.")),
        }
    }
    if approval.is_some() && (blog.is_none() || options.dry_run) {
        return Err(Fault::bad(
            "Use --apply-blog only with --blog-id, without --dry-run.",
        ));
    }
    if blog.is_some() && approval.is_none() {
        options.dry_run = true;
    }
    let path = crate::paths::ordinary(Path::new(input))?;
    let raw = wxr::read_dump(&path, sql::FILE_LIMIT)?;
    let text = std::str::from_utf8(&raw).map_err(|_| Fault::bad("Expected a UTF-8 MySQL dump."))?;
    let result = import_selected(db, base, text, &options, blog, approval)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&result).map_err(Fault::internal)?
    );
    Ok(())
}
