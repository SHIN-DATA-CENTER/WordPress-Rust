//! Append later discussion without treating another export as an instruction
//! to replace existing posts, moderator edits or account associations.
use super::{
    Element, Import, MAX_XML, WP, channel, children, document, field, integer, meta, read_dump,
    record_meta, source_name, stamp, value,
};
use crate::{
    auth,
    clock::Zone,
    data::link,
    db,
    error::{Fault, Result},
    mysql, paths,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::Path,
};

#[derive(Default, Serialize)]
struct Counts {
    comments_seen: usize,
    existing: usize,
    locally_removed_or_blocked: usize,
    ineligible_post: usize,
    excluded_type_or_status: usize,
    blocked_by_parent: usize,
    to_moderate: usize,
    previously_approved: usize,
    metadata_rows: usize,
    omitted_author_urls: usize,
    local_dates_converted: usize,
    links_rewritten: usize,
    unresolved_links: usize,
}
fn unique(node: Element, keys: &[&str]) -> Result<()> {
    let mut seen = HashSet::new();
    for n in node
        .children()
        .filter(|c| c.is_element() && c.tag_name().namespace() == Some(WP))
    {
        let key = n.tag_name().name();
        if keys.contains(&key) && !seen.insert(key) {
            return Err(Fault::bad("Ambiguous field in discussion export."));
        }
    }
    Ok(())
}
// A retired mapping remains a tombstone even when the moderator permanently
// deleted the local row. Its descendants cannot silently become top-level.
#[derive(Clone, Copy)]
struct Target {
    post: i64,
    id: Option<i64>,
}
struct Incoming<'a> {
    post: i64,
    parent: i64,
    node: Element<'a>,
}
struct Batch<'a, 'xml> {
    importer: Import<'a>,
    signature: Sha256,
    counts: Counts,
    pending: BTreeMap<i64, Incoming<'xml>>,
    resolved: BTreeMap<i64, Target>,
}
impl<'a, 'xml> Batch<'a, 'xml> {
    fn record(&mut self, value: serde_json::Value) {
        self.signature.update(value.to_string().as_bytes());
        self.signature.update([0]);
    }
    fn existing(&mut self, old: i64, post: i64) -> Result<Option<Target>> {
        let found=self.importer.db.query_row(
            "SELECT x.local_id,c.comment_post_ID,c.comment_type,c.comment_approved,c.comment_parent
             FROM wxr_objects x LEFT JOIN wp_comments c ON c.comment_ID=x.local_id
             WHERE x.source=? AND x.kind='comment' AND x.external_id=?",
             params![self.importer.source,old.to_string()],
             |r|Ok((r.get::<_,i64>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<String>>(3)?,r.get::<_,Option<i64>>(4)?))
        ).optional()?;
        let Some((id, mapped, kind, status, parent)) = found else {
            return Ok(None);
        };
        if mapped.is_some_and(|i| i != post) {
            return Err(Fault::conflict(
                "A mapped comment belongs to a different post.",
            ));
        }
        self.record(json!([
            "existing", old, post, id, mapped, kind, status, parent
        ]));
        let visible = kind.as_deref() == Some("comment")
            && matches!(status.as_deref(), Some("hold" | "approved"));
        Ok(Some(Target {
            post,
            id: visible.then_some(id),
        }))
    }
    fn post(&mut self, item: Element, external: i64) -> Result<Option<i64>> {
        unique(
            item,
            &[
                "post_id",
                "post_type",
                "status",
                "post_password",
                "attachment_url",
            ],
        )?;
        if children(item, None, "guid").count() > 1 || children(item, None, "link").count() > 1 {
            return Err(Fault::bad("Ambiguous post identity in discussion file."));
        }
        let found = self
            .importer
            .db
            .query_row(
                "SELECT p.ID,p.post_type,p.post_status,p.guid,p.version,
               EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)
             FROM wxr_objects o JOIN wp_posts p ON p.ID=o.local_id
             WHERE o.source=? AND o.kind='post' AND o.external_id=?",
                params![self.importer.source, external.to_string()],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, bool>(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((local, kind, status, guid, version, protected)) = found else {
            return Ok(None);
        };
        let declared = value(item, None, "guid");
        let expected = if declared.is_empty() {
            format!("{}/?p={external}", self.importer.source)
        } else {
            declared
        };
        if field(item, "post_type") != kind || guid != expected {
            return Err(Fault::conflict(
                "The mapped post type or GUID changed. Review the original site and export.",
            ));
        }
        self.record(json!([
            "target", external, local, kind, status, version, protected
        ]));
        if !protected {
            self.importer.track_links(item, external)?;
        }
        let eligible = matches!(kind.as_str(), "post" | "page")
            && !protected
            && status == "publish"
            && field(item, "status") == "publish"
            && children(item, Some(WP), "post_password").next().is_some()
            && field(item, "post_password").is_empty();
        Ok(eligible.then_some(local))
    }
    fn inspect(&mut self, channel: Element<'xml>) -> Result<()> {
        let mut seen_posts = HashSet::new();
        let mut seen_comments = HashSet::new();
        for item in children(channel, None, "item") {
            let external = integer(item, "post_id")?;
            if external <= 0 || !seen_posts.insert(external) || seen_posts.len() > 10000 {
                return Err(Fault::bad(
                    "Expected distinct positive post IDs, at most 10,000 items.",
                ));
            }
            let post = self.post(item, external)?;
            for node in children(item, Some(WP), "comment") {
                unique(
                    node,
                    &[
                        "comment_id",
                        "comment_parent",
                        "comment_content",
                        "comment_type",
                        "comment_date_gmt",
                        "comment_date",
                        "comment_approved",
                        "comment_author",
                        "comment_author_email",
                        "comment_author_url",
                    ],
                )?;
                let old = integer(node, "comment_id")?;
                if old <= 0 || !seen_comments.insert(old) || seen_comments.len() > 25000 {
                    return Err(Fault::bad(
                        "Expected distinct positive comment IDs, at most 25,000 comments.",
                    ));
                }
                self.counts.comments_seen += 1;
                let Some(post) = post else {
                    self.counts.ineligible_post += 1;
                    continue;
                };
                if let Some(target) = self.existing(old, post)? {
                    if target.id.is_none() {
                        self.counts.locally_removed_or_blocked += 1
                    } else {
                        self.counts.existing += 1
                    }
                    self.resolved.insert(old, target);
                    continue;
                }
                if !matches!(field(node, "comment_type").as_str(), "" | "comment")
                    || !matches!(
                        field(node, "comment_approved").as_str(),
                        "0" | "hold" | "unapproved" | "1" | "approve" | "approved"
                    )
                {
                    self.counts.excluded_type_or_status += 1;
                    self.resolved.insert(old, Target { post, id: None });
                    continue;
                }
                let parent = integer(node, "comment_parent")?;
                self.pending.insert(old, Incoming { post, parent, node });
            }
        }
        Ok(())
    }
    fn insert(&mut self, old: i64, row: Incoming, parent: i64) -> Result<i64> {
        let node = row.node;
        let author = field(node, "comment_author");
        let email = field(node, "comment_author_email");
        let url = field(node, "comment_author_url");
        let safe_url =
            if url.len() <= 2048 && !url.chars().any(char::is_control) && link(&url).is_ok() {
                url.as_str()
            } else {
                self.counts.omitted_author_urls += 1;
                ""
            };
        let content = self
            .importer
            .links
            .markup(&field(node, "comment_content"), &mut self.importer.report)?;
        if content.trim().is_empty()
            || content.len() > 65535
            || author.len() > 1024
            || email.len() > 1024
        {
            return Err(Fault::bad(
                "Expected a nonempty comment within the moderation limits.",
            ));
        }
        let date = stamp(
            node,
            "comment_date_gmt",
            "comment_date",
            self.importer.source_zone,
            &mut self.importer.report,
        )?;
        if self.importer.report.dates_defaulted != 0 {
            return Err(Fault::bad(
                "A new comment lacks a usable date. Resolve it before review.",
            ));
        }
        if matches!(
            field(node, "comment_approved").as_str(),
            "1" | "approve" | "approved"
        ) {
            self.counts.previously_approved += 1;
        }
        self.importer.db.execute(
            "INSERT INTO wp_comments(comment_post_ID,comment_parent,comment_author,comment_author_email,
             comment_author_url,comment_date,comment_content,comment_approved,comment_type,user_id)
             VALUES(?,?,?,?,?,?,?,'hold','comment',NULL)",
            params![row.post,parent,author,email,safe_url,date,content])?;
        let local = self.importer.db.last_insert_rowid();
        self.importer.remember("comment", &old.to_string(), local)?;
        let fields = meta(node, "commentmeta");
        record_meta(self.importer.db, "commentmeta", local, &fields)?;
        self.record(json!([
            "add",
            old,
            row.post,
            parent,
            local,
            date,
            auth::digest(&content)
        ]));
        self.counts.metadata_rows += fields.len();
        self.counts.to_moderate += 1;
        Ok(local)
    }
    fn append(&mut self) -> Result<()> {
        // Explicit graph walk, not recursion. A parent can be later in the
        // export, already mapped but absent from it, or deliberately excluded.
        let pending = std::mem::take(&mut self.pending);
        let mut children: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        let mut queue = VecDeque::new();
        for (&old, row) in &pending {
            if row.parent != 0 && pending.contains_key(&row.parent) {
                children.entry(row.parent).or_default().push(old);
            } else {
                if row.parent != 0 && !self.resolved.contains_key(&row.parent) {
                    let target = self
                        .existing(row.parent, row.post)?
                        .ok_or_else(|| Fault::bad("A reply requires a missing source parent."))?;
                    self.resolved.insert(row.parent, target);
                }
                queue.push_back((old, 0));
            }
        }
        let mut pending = pending;
        while let Some((old, depth)) = queue.pop_front() {
            if depth > 64 {
                return Err(Fault::bad("A new comment chain exceeds 64 levels."));
            }
            let row = pending
                .remove(&old)
                .ok_or_else(|| Fault::bad("Invalid discussion graph."))?;
            let post = row.post;
            let parent = if row.parent == 0 {
                Some(0)
            } else {
                let target = self
                    .resolved
                    .get(&row.parent)
                    .ok_or_else(|| Fault::bad("Missing comment parent."))?;
                if target.post != post {
                    return Err(Fault::bad("Replies cannot cross mapped post boundaries."));
                }
                target.id
            };
            let id = if let Some(parent) = parent {
                Some(self.insert(old, row, parent)?)
            } else {
                self.counts.blocked_by_parent += 1;
                None
            };
            self.resolved.insert(old, Target { post, id });
            if let Some(follow) = children.remove(&old) {
                queue.extend(follow.into_iter().map(|child| (child, depth + 1)));
            }
        }
        if !pending.is_empty() {
            return Err(Fault::bad("Circular parent references in new comments."));
        }
        let report = &self.importer.report;
        self.counts.local_dates_converted = report.local_dates_converted;
        self.counts.links_rewritten = report.content_urls_rewritten + report.media_urls_rewritten;
        self.counts.unresolved_links = report.ambiguous_urls + report.unresolved_media_urls;
        Ok(())
    }
}

const USAGE: &str = "Use import-comments wxr|mysql FILE [--prefix wp_] [--source-url URL | --blog-id N] [--dry-run | --apply PLAN_SHA256].";
pub fn command(db: &Connection, base: &str, args: &[String]) -> Result<()> {
    let [format, file, flags @ ..] = args else {
        return Err(Fault::bad(USAGE));
    };
    let mut iter = flags.iter().map(String::as_str);
    let (mut prefix, mut source_url, mut approval) = (None, None, None);
    let mut blog = None;
    let mut dry = false;
    while let Some(flag) = iter.next() {
        match flag {
            "--blog-id" if format == "mysql" && blog.is_none() => {
                blog = Some(mysql::blog_id(
                    iter.next().ok_or_else(|| Fault::bad(USAGE))?,
                )?)
            }
            "--prefix" if format == "mysql" && prefix.is_none() => {
                prefix = Some(iter.next().ok_or_else(|| Fault::bad(USAGE))?)
            }
            "--source-url" if format == "mysql" && source_url.is_none() => {
                source_url = Some(iter.next().ok_or_else(|| Fault::bad(USAGE))?)
            }
            "--dry-run" if !dry && approval.is_none() => dry = true,
            "--apply" if !dry && approval.is_none() => {
                approval = Some(iter.next().ok_or_else(|| Fault::bad(USAGE))?)
            }
            _ => return Err(Fault::bad(USAGE)),
        }
    }
    if !matches!(format.as_str(), "wxr" | "mysql") {
        return Err(Fault::bad(USAGE));
    }
    let input = read_dump(&paths::ordinary(Path::new(file))?, MAX_XML)?;
    let text = std::str::from_utf8(&input).map_err(|_| Fault::bad("Expected UTF-8 input."))?;
    let sql = if format == "mysql" {
        Some(mysql::discussion_input(
            text,
            prefix.unwrap_or("wp_"),
            source_url,
            blog,
        )?)
    } else {
        None
    };
    let xml = sql.as_ref().map_or(text, |(body, _)| body.as_str());
    let doc = document(xml)?;
    if children(doc.root_element(), None, "channel").count() != 1 {
        return Err(Fault::bad("Expected one WXR channel."));
    }
    let channel = channel(doc.root_element())?;
    unique(channel, &["base_blog_url", "wxr_version"])?;
    if children(channel, None, "link").count() > 1 {
        return Err(Fault::bad("Ambiguous site link."));
    }
    let source = source_name(channel)?;
    if source.len() > 2048
        || source.contains(['#', '?', '\\'])
        || source.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(Fault::bad(
            "Expected an explicit source site without a query.",
        ));
    }
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='wxr_objects')",
        [],
        |r| r.get::<_, bool>(0),
    )? || !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM wxr_objects WHERE source=? AND kind='post')",
        [&source],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Fault::conflict(
            "Import this source's posts before appending comments.",
        ));
    }
    let zone = sql
        .as_ref()
        .and_then(|(_, zone)| *zone)
        .unwrap_or(Zone::load(db)?);
    let mut batch = Batch {
        importer: Import::from_source(db, base, source, zone)?,
        signature: Sha256::new(),
        counts: Counts::default(),
        pending: BTreeMap::new(),
        resolved: BTreeMap::new(),
    };
    let site = db::opt(db, "siteurl", "")?;
    batch.record(json!([
        "comments-v1",
        format,
        auth::digest(text),
        prefix,
        base,
        site,
        batch.importer.source,
        zone.name()
    ]));
    if let Some(blog) = blog {
        batch.record(json!(["network-blog-v1", blog]));
    }
    batch.inspect(channel)?;
    batch.append()?;
    let mut report = json!({"action":"append-held-comments","format":format,"source":batch.importer.source,"site":site,
        "target":base,"source_zone":zone.name(),"counts":batch.counts});
    batch.record(report.clone());
    let digest = hex::encode(batch.signature.finalize());
    if approval.is_some_and(|sha| !sha.eq_ignore_ascii_case(&digest)) {
        return Err(Fault::conflict(
            "Discussion plan differs. Review a new dry run; no rows saved.",
        ));
    }
    report["plan_sha256"] = json!(digest);
    report["applied"] = json!(approval.is_some());
    let output = serde_json::to_string_pretty(&report).map_err(Fault::internal)?;
    if approval.is_some() {
        tx.commit()?
    } else {
        tx.rollback()?
    }
    println!("{output}");
    Ok(())
}
