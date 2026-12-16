//! WordPress eXtended RSS 1.2 interchange.
//! Read-only inputs, explicit transactions, no PHP evaluation or network fetching.
pub mod audit;
mod bundle;
mod compression;
pub(crate) use compression::read_dump;
pub mod discussion;
pub mod join;
mod links;
pub(crate) use links::Links as ImportedLinks;
mod menus;
mod visibility;
use crate::{
    data::{date, esc, link, now, slug},
    db,
    error::{Fault, Result},
    media, posts, terms,
};
pub use bundle::{export_bundle, import_bundle, verify_bundle};
pub use menus::MenuReport;
use roxmltree::{Document, Node, ParsingOptions};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    io::Read,
    path::Path,
};

// [element, fixed taxonomy (empty for custom), slug, name, description, parent].
const TERM_TAGS: [[&str; 6]; 3] = [
    [
        "category",
        "category",
        "category_nicename",
        "cat_name",
        "category_description",
        "category_parent",
    ],
    [
        "tag",
        "post_tag",
        "tag_slug",
        "tag_name",
        "tag_description",
        "tag_parent",
    ],
    [
        "term",
        "",
        "term_slug",
        "term_name",
        "term_description",
        "term_parent",
    ],
];

const WP: &str = "http://wordpress.org/export/1.2/";
const CONTENT: &str = "http://purl.org/rss/1.0/modules/content/";
const EXCERPT: &str = "http://wordpress.org/export/1.2/excerpt/";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const MAX_XML: u64 = 64 * 1024 * 1024;
const MAX_FILE: u64 = 10 * 1024 * 1024;
type Element<'a> = Node<'a, 'a>;

#[derive(Default, Debug, Serialize)]
pub struct Report {
    pub dry_run: bool,
    pub created: usize,
    pub publish_status: usize,
    pub future_status: usize,
    pub skipped_existing: usize,
    pub authors_disabled: usize,
    pub terms_created: usize,
    pub comments_created: usize,
    pub images_created: usize,
    pub other_files_created: usize,
    pub pending_attachments: usize,
    pub inherited_made_private: usize,
    pub protected_made_private: usize,
    pub unsupported_types_private: usize,
    pub design_records_private: usize,
    pub unknown_status_private: usize,
    pub missing_parents: usize,
    pub slug_changes: usize,
    pub missing_featured_images: usize,
    pub dates_defaulted: usize,
    pub local_dates_converted: usize,
    pub scheduled_dates_quarantined: usize,
    pub unlinked_authors: usize,
    pub remapped_block_ids: usize,
    pub missing_block_ids: usize,
    pub remapped_image_classes: usize,
    pub unmatched_image_classes: usize,
    pub remapped_caption_ids: usize,
    pub unmatched_caption_ids: usize,
    pub media_urls_rewritten: usize,
    pub content_urls_rewritten: usize,
    pub ambiguous_urls: usize,
    pub unresolved_media_urls: usize,
    pub classic_menus: MenuReport,
}
fn children<'a>(
    node: Element<'a>,
    ns: Option<&'static str>,
    name: &'static str,
) -> impl Iterator<Item = Element<'a>> {
    node.children().filter(move |x| {
        x.is_element() && x.tag_name().namespace() == ns && x.tag_name().name() == name
    })
}
fn value(node: Element, ns: Option<&'static str>, name: &'static str) -> String {
    children(node, ns, name)
        .next()
        .map(|v| {
            v.children()
                .filter(|x| x.is_text())
                .filter_map(|x| x.text())
                .collect()
        })
        .unwrap_or_default()
}
fn field(n: Element, name: &'static str) -> String {
    value(n, Some(WP), name)
}
fn integer(n: Element, name: &'static str) -> Result<i64> {
    let v = field(n, name);
    if v.trim().is_empty() {
        return Ok(0);
    }
    v.trim()
        .parse::<i64>()
        .ok()
        .filter(|v| *v >= 0)
        .ok_or_else(|| Fault::bad(format!("Invalid wp:{name}.")))
}
fn stamp(
    n: Element,
    key: &'static str,
    local: &'static str,
    zone: crate::clock::Zone,
    report: &mut Report,
) -> Result<String> {
    if let Ok(v) = date(&field(n, key)) {
        zone.local(&v)?;
        return Ok(v);
    }
    let wall = field(n, local);
    if date(&wall).is_ok() {
        let converted = zone.to_utc(&wall)?;
        report.local_dates_converted += 1;
        return Ok(converted);
    }
    report.dates_defaulted += 1;
    Ok(now())
}
fn normalized(s: &str) -> String {
    slug(&percent_encoding::percent_decode_str(s).decode_utf8_lossy())
}
pub(crate) fn limited_read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let f = std::fs::File::open(path)?;
    if !f.metadata()?.is_file() || f.metadata()?.len() > max {
        return Err(Fault::bad(
            "Import file is not a regular file within the allowed size.",
        ));
    }
    let mut bytes = Vec::new();
    f.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Fault::bad("Import file too large."));
    }
    Ok(bytes)
}
fn local_file(root: &Path, relative: &str) -> Result<Option<Vec<u8>>> {
    if relative.is_empty() {
        return Ok(None);
    }
    if relative.len() > 4096
        || relative.split('/').count() > 32
        || !relative.split('/').all(crate::paths::component)
    {
        return Err(Fault::bad("Unsafe attachment path in WXR."));
    }
    let mut path = root.to_owned();
    for segment in relative.split('/') {
        path.push(segment);
        let meta = match path.symlink_metadata() {
            Ok(value) => value,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if crate::paths::is_link(&meta) {
            return Err(Fault::bad("Linked attachments are not supported."));
        }
    }
    if !path.is_file() {
        return Ok(None);
    }
    let checked = path.canonicalize()?;
    if !checked.starts_with(root) {
        return Err(Fault::bad(
            "Attachment path leaves the selected uploads directory.",
        ));
    }
    Ok(Some(limited_read(&checked, MAX_FILE)?))
}
pub(crate) fn retained_key(key: &str) -> bool {
    !key.is_empty() && key != "_edit_lock" && !key.starts_with("_wpr_")
}
fn raw_meta(n: Element, tag: &'static str) -> impl Iterator<Item = (String, String)> {
    children(n, Some(WP), tag).map(|m| (field(m, "meta_key"), field(m, "meta_value")))
}
fn meta(n: Element, tag: &'static str) -> Vec<(String, String)> {
    raw_meta(n, tag).filter(|(k, _)| retained_key(k)).collect()
}
fn metadata(m: &[(String, String)], k: &str) -> String {
    m.iter()
        .find(|(name, _)| name == k)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}
fn record_meta(db: &Connection, table: &str, id: i64, fields: &[(String, String)]) -> Result<()> {
    let sql = match table {
        "postmeta" => "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(?,?,?)",
        "termmeta" => "INSERT INTO wp_termmeta(term_id,meta_key,meta_value) VALUES(?,?,?)",
        "commentmeta" => "INSERT INTO wp_commentmeta(comment_id,meta_key,meta_value) VALUES(?,?,?)",
        "usermeta" => "INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(?,?,?)",
        _ => return Err(Fault::bad("Unsupported metadata table.")),
    };
    for (k, v) in fields {
        db.execute(sql, params![id, k, v])?;
    }
    Ok(())
}
struct Import<'a> {
    source_zone: crate::clock::Zone,
    registry: crate::extensions::Registry,
    db: &'a Connection,
    base: &'a str,
    source: String,
    uploads: Option<&'a Path>,
    manifest: Option<&'a bundle::Manifest>,
    report: Report,
    authors: HashMap<String, i64>,
    by_author_id: HashMap<i64, i64>,
    new_posts: Vec<i64>,
    links: links::Links,
}
impl<'a> Import<'a> {
    fn from_source(
        db: &'a Connection,
        base: &'a str,
        source: String,
        source_zone: crate::clock::Zone,
    ) -> Result<Self> {
        let links = links::Links::new(&source)?;
        Ok(Self {
            db,
            base,
            source,
            source_zone,
            links,
            registry: crate::extensions::Registry::load(db)?,
            uploads: None,
            manifest: None,
            report: Report::default(),
            authors: HashMap::new(),
            by_author_id: HashMap::new(),
            new_posts: vec![],
        })
    }
    fn mapped(&self, kind: &str, external: &str) -> Result<Option<i64>> {
        let map = self
            .db
            .query_row(
                "SELECT local_id FROM wxr_objects WHERE source=? AND kind=? AND external_id=?",
                params![self.source, kind, external],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        if let Some(id) = map {
            let sql = match kind {
                "author" => "SELECT EXISTS(SELECT 1 FROM wp_users WHERE ID=?)",
                "post" => "SELECT EXISTS(SELECT 1 FROM wp_posts WHERE ID=?)",
                "term" => "SELECT EXISTS(SELECT 1 FROM wp_terms WHERE term_id=?)",
                "comment" => "SELECT EXISTS(SELECT 1 FROM wp_comments WHERE comment_ID=?)",
                _ => return Err(Fault::bad("Unknown WXR record.")),
            };
            if !self.db.query_row(sql, [id], |r| r.get::<_, bool>(0))? {
                return Err(Fault::conflict(
                    "The imported item has been deleted locally. Re-import into a clean site.",
                ));
            }
        }
        Ok(map)
    }
    fn remember(&self, kind: &str, external: &str, id: i64) -> Result<()> {
        self.db.execute(
            "INSERT INTO wxr_objects(source,kind,external_id,local_id) VALUES(?,?,?,?)",
            params![self.source, kind, external, id],
        )?;
        Ok(())
    }
    fn author(&mut self, login: &str, name: &str, original_mail: &str) -> Result<i64> {
        if login.is_empty() {
            self.report.unlinked_authors += 1;
            return self.author("wpr-unattributed", "Imported author", "");
        }
        if let Some(id) = self.authors.get(login) {
            return Ok(*id);
        }
        let id = if let Some(id) = self.mapped("author", login)? {
            id
        } else {
            let hash = &crate::auth::digest(&format!("{}\0{login}", self.source))[..16];
            let generated = format!("wxr-{hash}");
            let mut nick = normalized(login);
            if nick.is_empty()
                || self.db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM wp_users WHERE user_nicename=?)",
                    [&nick],
                    |r| r.get::<_, bool>(0),
                )?
            {
                nick = generated.clone()
            }
            let display = if name.trim().is_empty() { login } else { name };
            // Never merge untrusted imported identities with existing accounts or grant a login.
            self.db.execute("INSERT INTO wp_users(user_login,user_pass,user_nicename,user_email,display_name,role) VALUES(?,'!disabled-wxr',?,?,?,'subscriber')",
                params![generated,nick,format!("{generated}@example.invalid"),display])?;
            let id = self.db.last_insert_rowid();
            record_meta(
                self.db,
                "usermeta",
                id,
                &[
                    ("wxr_login".into(), login.into()),
                    ("wxr_email".into(), original_mail.into()),
                ],
            )?;
            self.remember("author", login, id)?;
            self.report.authors_disabled += 1;
            id
        };
        self.authors.insert(login.to_owned(), id);
        Ok(id)
    }
    fn taxonomy(
        &mut self,
        tax: &str,
        raw: &str,
        name: &str,
        description: &str,
    ) -> Result<(i64, bool)> {
        if tax.is_empty()
            || tax.len() > 64
            || !tax
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(Fault::bad("Invalid taxonomy."));
        }
        let name = if name.is_empty() { raw } else { name };
        let mut slug = normalized(raw);
        if slug.is_empty() {
            slug = normalized(name)
        }
        if slug.is_empty() {
            slug = format!("term-{}", &crate::auth::digest(name)[..12])
        }
        if let Some(id) = terms::by_slug(self.db, tax, &slug)? {
            return Ok((id, false));
        }
        let id = terms::insert(self.db, tax, name, &slug, description, 0)?;
        self.report.terms_created += 1;
        Ok((id, true))
    }
    fn begin(&mut self, channel: Element) -> Result<()> {
        self.db.execute_batch("CREATE TABLE IF NOT EXISTS wxr_objects(source TEXT NOT NULL,kind TEXT NOT NULL,external_id TEXT NOT NULL,local_id INTEGER NOT NULL,PRIMARY KEY(source,kind,external_id));")?;
        for n in children(channel, Some(WP), "author") {
            let id = self.author(
                &field(n, "author_login"),
                &field(n, "author_display_name"),
                &field(n, "author_email"),
            )?;
            let external = integer(n, "author_id")?;
            if external > 0 {
                self.by_author_id.insert(external, id);
            }
        }
        let mut parents = vec![];
        for [tag, kind, slug_key, name_key, description_key, parent_key] in TERM_TAGS {
            for n in children(channel, Some(WP), tag) {
                let tax = if kind.is_empty() {
                    field(n, "term_taxonomy")
                } else {
                    kind.into()
                };
                let (id, new) = self.taxonomy(
                    &tax,
                    &field(n, slug_key),
                    &field(n, name_key),
                    &field(n, description_key),
                )?;
                let old = integer(n, "term_id")?;
                if old > 0 {
                    let key = old.to_string();
                    match self.mapped("term", &key)? {
                        Some(local) if local != id => {
                            return Err(Fault::bad("Conflicting WXR term ID."));
                        }
                        Some(_) => {}
                        None => self.remember("term", &key, id)?,
                    }
                }
                if new {
                    record_meta(self.db, "termmeta", id, &meta(n, "termmeta"))?;
                    let parent = normalized(&field(n, parent_key));
                    if !parent.is_empty() {
                        parents.push((id, tax, parent))
                    }
                }
            }
        }
        for (id, tax, parent) in parents {
            if let Some(parent) = terms::by_slug(self.db, &tax, &parent)? {
                if id == parent {
                    return Err(Fault::bad("Recursive term hierarchy."));
                }
                self.db.execute(
                    "UPDATE wp_term_taxonomy SET parent=? WHERE term_id=?",
                    params![parent, id],
                )?;
            } else {
                self.report.missing_parents += 1
            }
        }
        Ok(())
    }
    fn comments(&mut self, item: Element, post: i64) -> Result<()> {
        let mut parents = vec![];
        for n in children(item, Some(WP), "comment") {
            let old = integer(n, "comment_id")?;
            if old == 0 || self.mapped("comment", &old.to_string())?.is_some() {
                return Err(Fault::bad("Missing or duplicate WXR comment ID."));
            }
            let user = self
                .by_author_id
                .get(&integer(n, "comment_user_id")?)
                .copied();
            let approved = match field(n, "comment_approved").as_str() {
                "1" | "approve" | "approved" => "approved",
                "spam" => "spam",
                "trash" => "trash",
                _ => "hold",
            };
            let date = stamp(
                n,
                "comment_date_gmt",
                "comment_date",
                self.source_zone,
                &mut self.report,
            )?;
            let kind = field(n, "comment_type");
            self.db.execute("INSERT INTO wp_comments(comment_post_ID,comment_author,comment_author_email,comment_author_url,comment_date,comment_content,comment_approved,comment_type,user_id) VALUES(?,?,?,?,?,?,?,?,?)",
                params![post,field(n,"comment_author"),field(n,"comment_author_email"),field(n,"comment_author_url"),date,field(n,"comment_content"),approved,if kind.is_empty(){"comment"}else{&kind},user])?;
            let id = self.db.last_insert_rowid();
            self.remember("comment", &old.to_string(), id)?;
            self.report.comments_created += 1;
            record_meta(self.db, "commentmeta", id, &meta(n, "commentmeta"))?;
            let parent = integer(n, "comment_parent")?;
            if parent != 0 {
                parents.push((id, parent))
            }
        }
        for (id, old) in parents {
            if let Some(parent) = self.mapped("comment", &old.to_string())?
                && parent != id
                && self.db.query_row(
                    "SELECT comment_post_ID FROM wp_comments WHERE comment_ID=?",
                    [parent],
                    |r| r.get::<_, i64>(0),
                )? == post
            {
                self.db.execute(
                    "UPDATE wp_comments SET comment_parent=? WHERE comment_ID=?",
                    params![parent, id],
                )?;
            } else {
                self.report.missing_parents += 1
            }
        }
        Ok(())
    }
    fn allocate_slug(
        &mut self,
        kind: &str,
        parent: i64,
        id: i64,
        title: &str,
        raw: &str,
    ) -> Result<String> {
        let candidate = normalized(raw);
        let name = posts::unique_slug_registered(
            self.db,
            &self.registry,
            kind,
            parent,
            if candidate.is_empty() {
                title
            } else {
                &candidate
            },
            id,
        )?;
        if name != candidate {
            self.report.slug_changes += 1;
        }
        Ok(name)
    }
    fn item(&mut self, node: Element, external: i64) -> Result<()> {
        let key = external.to_string();
        if self.mapped("post", &key)?.is_some() {
            self.report.skipped_existing += 1;
            return Ok(());
        }
        let kind = field(node, "post_type");
        if kind.is_empty()
            || kind.len() > 64
            || !kind
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(Fault::bad("Invalid post type."));
        }
        let raw_status = field(node, "status");
        let mut status = match raw_status.as_str() {
            "publish" | "draft" | "pending" | "private" | "trash" | "future" => raw_status.as_str(),
            "inherit" if kind == "attachment" => "inherit",
            _ => {
                self.report.unknown_status_private += 1;
                "private"
            }
        };
        let protected = !field(node, "post_password").is_empty();
        if protected {
            status = "private";
            self.report.protected_made_private += 1
        }
        if !matches!(
            kind.as_str(),
            "attachment" | "post" | "page" | "wp_block" | "wp_navigation"
        ) && !self.registry.types.contains_key(&kind)
        {
            status = "private";
            self.report.unsupported_types_private += 1;
        }
        let title = value(node, None, "title");
        let raw_slug = field(node, "post_name");
        // An item's parent may occur later or receive a different ID. A transaction-
        // local name outside the slug alphabet prevents false root collisions.
        let name = if kind == "page" {
            format!("~pending-page-{external}~")
        } else {
            self.allocate_slug(&kind, 0, 0, &title, &raw_slug)?
        };
        let author = self.author(&value(node, Some(DC), "creator"), "", "")?;
        let defaults = self.report.dates_defaulted;
        let created = stamp(
            node,
            "post_date_gmt",
            "post_date",
            self.source_zone,
            &mut self.report,
        )?;
        if status == "future" && self.report.dates_defaulted != defaults {
            status = "private";
            self.report.scheduled_dates_quarantined += 1;
        }
        let modified = stamp(
            node,
            "post_modified_gmt",
            "post_modified",
            self.source_zone,
            &mut self.report,
        )?;
        let mut fields = meta(node, "postmeta");
        if matches!(
            kind.as_str(),
            "wp_template" | "wp_template_part" | "wp_global_styles"
        ) {
            self.report.design_records_private += 1;
            fields.push(("_wpr_design_slug".into(), raw_slug.clone()));
            fields.push((
                "_wpr_design_state".into(),
                if !protected && raw_status == "publish" {
                    "published".into()
                } else {
                    "pending-review".into()
                },
            ));
        }
        let attached = metadata(&fields, "_wp_attached_file");
        let old_url = field(node, "attachment_url");
        let mut image = None;
        if kind == "attachment" {
            // A non-public attachment never becomes public merely because files are present.
            if let Some(root) = self.uploads
                && status == "inherit"
                && !protected
            {
                image =
                    local_file(root, &attached)?.filter(|bytes| media::supported(bytes).is_some());
                if let Some(manifest) = self.manifest {
                    let bytes = image.as_deref().ok_or_else(|| {
                        Fault::conflict("Bundle attachment went missing during import.")
                    })?;
                    manifest.match_file(&attached, external, bytes)?;
                }
            }
            if image.is_none() {
                status = "private";
                self.report.pending_attachments += 1;
                fields.push(("_wpr_pending_attachment".to_owned(), old_url.clone()));
            }
        }
        let mut guid = value(node, None, "guid");
        if guid.is_empty() {
            guid = format!("{}/?p={external}", self.source)
        }
        let available = self.db.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM wp_posts WHERE ID=?)",
            [external],
            |row| row.get::<_, bool>(0),
        )?;
        let open = |v: String| if v == "open" { "open" } else { "closed" };
        self.db.execute("INSERT INTO wp_posts(ID,post_type,post_status,post_title,post_name,post_content,post_excerpt,post_author,post_date,post_modified,guid,comment_status,ping_status,menu_order,sticky,template) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![available.then_some(external),kind,status,title,name,value(node,Some(CONTENT),"encoded"),value(node,Some(EXCERPT),"encoded"),author,created,modified,guid,open(field(node,"comment_status")),open(field(node,"ping_status")),field(node,"menu_order").parse::<i64>().unwrap_or(0),integer(node,"is_sticky")?!=0,metadata(&fields,"_wp_page_template")])?;
        let id = self.db.last_insert_rowid();
        self.remember("post", &key, id)?;
        self.new_posts.push(id);
        if let Some(bytes) = image {
            let (_, is_image) = media::import_file(
                self.db,
                id,
                &name,
                &bytes,
                &metadata(&fields, "_wp_attachment_image_alt"),
            )?;
            if is_image {
                self.report.images_created += 1;
            } else {
                self.report.other_files_created += 1;
            }
        }
        record_meta(self.db, "postmeta", id, &fields)?;
        let mut assigned: HashMap<String, Vec<i64>> = HashMap::new();
        for cat in children(node, None, "category") {
            let tax = cat.attribute("domain").unwrap_or("category");
            let raw = cat.attribute("nicename").unwrap_or("");
            let (term, _) = self.taxonomy(tax, raw, cat.text().unwrap_or(raw), "")?;
            let ids = assigned.entry(tax.into()).or_default();
            if !ids.contains(&term) {
                ids.push(term)
            }
            if tax == "post_format"
                && kind == "post"
                && let Some(format) = crate::posts::formats::slug_type(raw)
            {
                self.db.execute(
                    "UPDATE wp_posts SET post_format=? WHERE ID=?",
                    params![format, id],
                )?;
            }
        }
        if kind == "post" && !assigned.contains_key("category") {
            let default = db::opt(self.db, "default_category", "1")?
                .parse::<i64>()
                .map_err(Fault::internal)?;
            assigned.insert("category".into(), vec![default]);
        }
        for (tax, ids) in assigned {
            terms::assign(self.db, id, &tax, &ids)?
        }
        self.comments(node, id)?;
        self.report.created += 1;
        self.report.publish_status += usize::from(status == "publish");
        self.report.future_status += usize::from(status == "future");
        Ok(())
    }
    // Index both new and previously imported public items before reconciling
    // references. This includes forward links and append-only re-imports.
    fn track_links(&mut self, node: Element, external: i64) -> Result<()> {
        let id = self
            .mapped("post", &external.to_string())?
            .ok_or_else(Fault::not_found)?;
        let (kind,status,filename):(String,String,Option<String>)=self.db.query_row(
            "SELECT p.post_type,p.post_status,m.filename FROM wp_posts p LEFT JOIN media m ON m.attachment=p.ID WHERE p.ID=?",
            [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        if kind == "attachment" && status == "inherit" {
            if self
                .db
                .prepare_cached("SELECT 1 FROM post_passwords WHERE post_id=?")?
                .exists([id])?
            {
                return Ok(());
            }
            if let Some(name) = filename
                && !field(node, "attachment_url").is_empty()
            {
                self.links.media(
                    self.db,
                    (external, id),
                    self.base,
                    &field(node, "attachment_url"),
                    &name,
                )?;
            }
        } else if status != "publish"
            || (!matches!(kind.as_str(), "post" | "page") && !self.registry.public(&kind))
        {
            return Ok(());
        }
        self.links.post(
            &self.source,
            self.base,
            &value(node, None, "link"),
            &kind,
            (external, id),
        );
        Ok(())
    }
    fn reconcile(&mut self, node: Element) -> Result<()> {
        let key = integer(node, "post_id")?.to_string();
        let id = self.mapped("post", &key)?.ok_or_else(Fault::not_found)?;
        let source_parent = integer(node, "post_parent")?;
        let parent = if source_parent == 0 {
            0
        } else if let Some(local) = self.mapped("post", &source_parent.to_string())? {
            if local == id {
                return Err(Fault::bad("Invalid post hierarchy."));
            }
            local
        } else {
            self.report.missing_parents += 1;
            0
        };
        if field(node, "post_type") == "page" {
            if parent != 0
                && !self.db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM wp_posts WHERE ID=? AND post_type='page')",
                    [parent],
                    |row| row.get::<_, bool>(0),
                )?
            {
                return Err(Fault::bad("A page parent must be another page."));
            }
            let slug = self.allocate_slug(
                "page",
                parent,
                id,
                &value(node, None, "title"),
                &field(node, "post_name"),
            )?;
            self.db.execute(
                "UPDATE wp_posts SET post_parent=?,post_name=? WHERE ID=?",
                params![parent, slug, id],
            )?;
        } else if parent != 0 {
            self.db.execute(
                "UPDATE wp_posts SET post_parent=? WHERE ID=?",
                params![parent, id],
            )?;
        }
        let fields = meta(node, "postmeta");
        let thumb = metadata(&fields, "_thumbnail_id");
        if !thumb.is_empty() {
            if let Some(local) = self.mapped("post", &thumb)?
                && self.db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM media m JOIN wp_posts p ON p.ID=m.attachment
                       WHERE m.attachment=? AND m.width>0 AND m.height>0
                         AND p.post_type='attachment' AND p.post_status='inherit'
                         AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID))",
                    [local],
                    |r| r.get::<_, bool>(0),
                )?
            {
                self.db.execute(
                    "UPDATE wp_posts SET featured_media=? WHERE ID=?",
                    params![local, id],
                )?;
                self.db.execute("UPDATE wp_postmeta SET meta_value=? WHERE post_id=? AND meta_key='_thumbnail_id'",params![local.to_string(),id])?;
            } else {
                self.report.missing_featured_images += 1
            }
        }
        let original = value(node, Some(CONTENT), "encoded");
        let (mut content, changed, missing) = crate::blocks::remap(&original, |kind, old| {
            if kind == "user" {
                Ok(self.by_author_id.get(&old).copied())
            } else {
                self.mapped(kind, &old.to_string())
            }
        })?;
        self.report.remapped_block_ids += changed;
        self.report.missing_block_ids += missing;
        content = self.links.markup(&content, &mut self.report)?;
        let original_excerpt = value(node, Some(EXCERPT), "encoded");
        let excerpt = self.links.markup(&original_excerpt, &mut self.report)?;
        if content != original || excerpt != original_excerpt {
            self.db.execute(
                "UPDATE wp_posts SET post_content=?,post_excerpt=? WHERE ID=?",
                params![content, excerpt, id],
            )?;
        }
        for n in children(node, Some(WP), "comment") {
            let prior = field(n, "comment_content");
            let updated = self.links.markup(&prior, &mut self.report)?;
            if updated != prior
                && let Some(mapped) =
                    self.mapped("comment", &integer(n, "comment_id")?.to_string())?
            {
                self.db.execute("UPDATE wp_comments SET comment_content=? WHERE comment_ID=? AND comment_post_ID=?",params![updated,mapped,id])?;
            }
        }
        Ok(())
    }
    fn verify_ancestry(&self) -> Result<()> {
        for id in &self.new_posts {
            let mut cursor = *id;
            let mut path = HashSet::new();
            while cursor != 0 {
                if path.len() >= 64 || !path.insert(cursor) {
                    return Err(Fault::bad("Invalid, cyclic or oversized post hierarchy."));
                }
                cursor = self.db.query_row(
                    "SELECT post_parent FROM wp_posts WHERE ID=?",
                    [cursor],
                    |r| r.get(0),
                )?;
            }
        }
        for (table, key, relation) in [
            ("wp_term_taxonomy", "term_id", "parent"),
            ("wp_comments", "comment_ID", "comment_parent"),
        ] {
            let mut q = self.db.prepare(&format!(
                "SELECT {key},{relation} FROM {table} WHERE {relation}<>0"
            ))?;
            let parents = q
                .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?
                .collect::<rusqlite::Result<HashMap<i64, i64>>>()?;
            for id in parents.keys() {
                let mut cursor = *id;
                let mut path = HashSet::new();
                while let Some(next) = parents.get(&cursor) {
                    if path.len() >= 64 || !path.insert(cursor) {
                        return Err(Fault::bad("Invalid, cyclic or oversized hierarchy."));
                    }
                    cursor = *next;
                }
            }
        }
        Ok(())
    }
}
pub fn read_file(
    db: &Connection,
    base: &str,
    input: &Path,
    uploads: Option<&Path>,
    dry_run: bool,
) -> Result<Report> {
    let raw = read_dump(input, MAX_XML)?;
    let text = std::str::from_utf8(&raw).map_err(|_| Fault::bad("Use a UTF-8 WXR file."))?;
    import(db, base, text, uploads, dry_run)
}
pub fn import(
    db: &Connection,
    base: &str,
    text: &str,
    uploads: Option<&Path>,
    dry_run: bool,
) -> Result<Report> {
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)?;
    let report = import_in_transaction(
        db,
        base,
        text,
        uploads,
        dry_run,
        crate::clock::Zone::load(db)?,
        None,
    )?;
    if dry_run {
        tx.rollback()?;
    } else {
        tx.commit()?;
    }
    Ok(report)
}
fn document(text: &str) -> Result<Document<'_>> {
    if text.len() as u64 > MAX_XML {
        return Err(Fault::bad("WXR is too large."));
    }
    Document::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )
    .map_err(|_| Fault::bad("Malformed or unsupported WXR XML."))
}
fn channel(root: Element<'_>) -> Result<Element<'_>> {
    let channel = children(root, None, "channel")
        .next()
        .ok_or_else(|| Fault::bad("Missing WXR channel."))?;
    if field(channel, "wxr_version") != "1.2" {
        return Err(Fault::bad("Expected WordPress WXR 1.2."));
    }
    Ok(channel)
}
fn source_name(channel: Element) -> Result<String> {
    let mut source = field(channel, "base_blog_url");
    if source.is_empty() {
        source = value(channel, None, "link")
    }
    if source.is_empty() {
        return Err(Fault::bad("Missing source URL."));
    }
    Ok(link(&source)?.trim_end_matches('/').to_owned())
}
pub(crate) fn redirect_input(text: &str) -> Result<crate::legacy_links::Input> {
    use crate::legacy_links::{Entry, Input};
    let doc = document(text)?;
    let channel = channel(doc.root_element())?;
    let source = source_name(channel)?;
    let mut items = vec![];
    let mut seen = HashSet::new();
    for item in children(channel, None, "item") {
        if items.len() >= 2000 {
            return Err(Fault::bad(
                "Review at most 2,000 source items in one redirects file.",
            ));
        }
        let external_id = integer(item, "post_id")?;
        if external_id == 0 || external_id > i64::MAX / 2 || !seen.insert(external_id) {
            return Err(Fault::bad("Missing, oversized or repeated WXR post ID."));
        }
        if children(item, None, "link").count() > 1
            || [
                "post_id",
                "post_type",
                "post_name",
                "status",
                "post_password",
            ]
            .iter()
            .any(|key| children(item, Some(WP), key).count() > 1)
        {
            return Err(Fault::bad("Ambiguous WXR fields in redirect input."));
        }
        let kind = field(item, "post_type");
        let published =
            matches!(kind.as_str(), "post" | "page") && field(item, "status") == "publish";
        let unverified = published && children(item, Some(WP), "post_password").next().is_none();
        let public = published && !unverified && field(item, "post_password").is_empty();
        items.push(Entry {
            external_id,
            kind,
            public,
            unverified,
            link: value(item, None, "link"),
            slug: field(item, "post_name"),
            old_slugs: raw_meta(item, "postmeta")
                .filter_map(|(key, value)| (key == "_wp_old_slug").then_some(value))
                .collect(),
        });
    }
    Ok(Input { source, items })
}
pub(crate) fn inventory(
    text: &str,
    registry: Option<&crate::extensions::Registry>,
) -> Result<crate::plugin_inventory::Inventory> {
    fn count(
        result: &mut crate::plugin_inventory::Metadata,
        kind: &str,
        n: Element,
        tag: &'static str,
    ) {
        let rows = raw_meta(n, tag).collect::<Vec<_>>();
        result.owner(kind, rows.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
    let doc = document(text)?;
    let channel = channel(doc.root_element())?;
    let mut report = crate::plugin_inventory::Inventory::new("wxr", registry.is_some());
    for tag in ["category", "tag", "term"] {
        for term in children(channel, Some(WP), tag) {
            count(&mut report.termmeta, "", term, "termmeta");
        }
    }
    for item in children(channel, None, "item") {
        let kind = field(item, "post_type");
        report.post(&kind);
        if let (Some(audit), Some(registry)) = (&mut report.blocks, registry) {
            audit.inspect(registry, &kind, &value(item, Some(CONTENT), "encoded"));
        }
        count(&mut report.postmeta, &kind, item, "postmeta");
        for comment in children(item, Some(WP), "comment") {
            count(&mut report.commentmeta, "", comment, "commentmeta");
        }
    }
    Ok(report)
}
pub(crate) fn import_in_transaction(
    db: &Connection,
    base: &str,
    text: &str,
    uploads: Option<&Path>,
    dry_run: bool,
    source_zone: crate::clock::Zone,
    manifest: Option<&bundle::Manifest>,
) -> Result<Report> {
    import_with_links(db, base, text, uploads, dry_run, source_zone, manifest)
        .map(|(report, _)| report)
}
/// Keep this source's fully indexed local destinations for SQL-only revisions.
pub(crate) fn import_with_links(
    db: &Connection,
    base: &str,
    text: &str,
    uploads: Option<&Path>,
    dry_run: bool,
    source_zone: crate::clock::Zone,
    manifest: Option<&bundle::Manifest>,
) -> Result<(Report, ImportedLinks)> {
    if db.is_autocommit() {
        return Err(Fault::conflict("An import transaction is required."));
    }
    let doc = document(text)?;
    let channel = channel(doc.root_element())?;
    let source = source_name(channel)?;
    let local = uploads.map(crate::paths::ordinary).transpose()?;
    if local.as_ref().is_some_and(|p| !p.is_dir()) {
        return Err(Fault::bad("Expected a directory for local media."));
    }
    let mut state = Import {
        uploads: local.as_deref(),
        manifest,
        report: Report {
            dry_run,
            ..Default::default()
        },
        ..Import::from_source(db, base, source, source_zone)?
    };
    state.begin(channel)?;
    let mut seen = HashSet::new();
    let mut pending = vec![];
    for item in children(channel, None, "item") {
        let old = integer(item, "post_id")?;
        if old == 0 || old > i64::MAX / 2 || !seen.insert(old) {
            return Err(Fault::bad("Missing, oversized or repeated WXR post ID."));
        }
        visibility::validate(item)?;
        let count = state.report.created;
        state.item(item, old)?;
        if count != state.report.created {
            pending.push(item)
        }
    }
    // Apply only to this transaction's new media and before indexing any
    // links, featured images, or derived files. Preserve editorial decisions
    // and the append-only import contract on retries.
    let restricted = visibility::restricted(&state, channel)?;
    for &item in &pending {
        let old = integer(item, "post_id")?;
        if restricted.contains(&old) {
            let id = state
                .mapped("post", &old.to_string())?
                .ok_or_else(Fault::not_found)?;
            state.report.inherited_made_private += state.db.execute(
                "UPDATE wp_posts SET post_status='private'
                   WHERE ID=? AND post_type='attachment' AND post_status='inherit'",
                [id],
            )?;
        }
    }
    for item in children(channel, None, "item") {
        state.track_links(item, integer(item, "post_id")?)?;
    }
    for &item in &pending {
        state.reconcile(item)?
    }
    state.verify_ancestry()?;
    menus::convert(&mut state, &pending)?;
    Ok((state.report, state.links))
}
pub(crate) fn xml(s: &str) -> String {
    esc(&s
        .chars()
        .filter(|c| *c >= '\u{20}' || matches!(c, '\n' | '\t' | '\r'))
        .filter(|c| !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .collect::<String>())
}
pub(crate) fn tag(out: &mut String, k: &str, s: impl std::fmt::Display) {
    writeln!(out, "<{k}>{}</{k}>", xml(&s.to_string())).unwrap()
}
pub(crate) fn wp(out: &mut String, k: &str, s: impl std::fmt::Display) {
    tag(out, &format!("wp:{k}"), s)
}
pub(crate) fn pairs(out: &mut String, table: &str, k: &str, v: &str) {
    writeln!(
        out,
        "<wp:{table}><wp:meta_key>{}</wp:meta_key><wp:meta_value>{}</wp:meta_value></wp:{table}>",
        xml(k),
        xml(v)
    )
    .unwrap()
}
fn values(db: &Connection, table: &str, id: i64) -> Result<Vec<(String, String)>> {
    let sql = match table {
        "postmeta" => {
            "SELECT meta_key,meta_value FROM wp_postmeta WHERE post_id=? ORDER BY meta_id"
        }
        "termmeta" => {
            "SELECT meta_key,meta_value FROM wp_termmeta WHERE term_id=? ORDER BY meta_id"
        }
        "commentmeta" => {
            "SELECT meta_key,meta_value FROM wp_commentmeta WHERE comment_id=? ORDER BY meta_id"
        }
        "usermeta" => {
            "SELECT meta_key,meta_value FROM wp_usermeta WHERE user_id=? ORDER BY umeta_id"
        }
        _ => return Err(Fault::bad("Unsupported export metadata table.")),
    };
    let mut s = db.prepare(sql)?;
    Ok(s.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
fn export_comments(
    db: &Connection,
    out: &mut String,
    post: i64,
    zone: crate::clock::Zone,
) -> Result<()> {
    let mut q=db.prepare("SELECT comment_ID,comment_author,comment_author_email,comment_author_url,comment_date,comment_content,comment_approved,comment_type,comment_parent,coalesce(user_id,0) FROM wp_comments WHERE comment_post_ID=? ORDER BY comment_ID")?;
    let mut rows = q.query([post])?;
    while let Some(row) = rows.next()? {
        out.push_str("<wp:comment>\n");
        let id = row.get::<_, i64>(0)?;
        wp(out, "comment_id", id);
        for (idx, key) in [
            (1, "comment_author"),
            (2, "comment_author_email"),
            (3, "comment_author_url"),
            (4, "comment_date"),
            (4, "comment_date_gmt"),
            (5, "comment_content"),
            (7, "comment_type"),
        ] {
            let value = row.get::<_, String>(idx)?;
            wp(
                out,
                key,
                if key == "comment_date" {
                    zone.local_sql(&value)?
                } else {
                    value
                },
            )
        }
        wp(out, "comment_author_IP", "");
        let status = row.get::<_, String>(6)?;
        wp(
            out,
            "comment_approved",
            match status.as_str() {
                "approved" => "1",
                "hold" => "0",
                other => other,
            },
        );
        wp(out, "comment_parent", row.get::<_, i64>(8)?);
        wp(out, "comment_user_id", row.get::<_, i64>(9)?);
        for (k, v) in values(db, "commentmeta", id)? {
            pairs(out, "commentmeta", &k, &v)
        }
        out.push_str("</wp:comment>\n");
    }
    Ok(())
}
pub(crate) fn header() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:excerpt="{EXCERPT}" xmlns:content="{CONTENT}" xmlns:dc="{DC}" xmlns:wp="{WP}">
<channel>
"#
    )
}
pub fn export(db: &Connection, base: &str) -> Result<String> {
    let tx = db.unchecked_transaction()?;
    let content = export_body(db, base)?;
    tx.commit()?;
    Ok(content)
}
pub(crate) fn export_body(db: &Connection, base: &str) -> Result<String> {
    let ctx = crate::web::Ctx {
        root: Path::new("."),
        db,
        base: base.to_owned(),
        prefix: String::new(),
        cookie: String::new(),
        user: None,
        post_access: None,
        registry: crate::extensions::Registry::load(db)?,
        clock: crate::clock::Clock::load(db)?,
    };
    let zone = ctx.clock.zone;
    let mut out = header();
    tag(&mut out, "title", db::opt(db, "blogname", "")?);
    tag(&mut out, "link", base);
    tag(&mut out, "description", db::opt(db, "blogdescription", "")?);
    tag(
        &mut out,
        "language",
        db::opt(db, "WPLANG", "en_US")?.replace('_', "-"),
    );
    wp(&mut out, "wxr_version", "1.2");
    wp(&mut out, "base_site_url", base);
    wp(&mut out, "base_blog_url", base);
    let mut authors = HashMap::new();
    {
        let mut q=db.prepare("SELECT ID,user_login,user_email,display_name FROM wp_users WHERE EXISTS(SELECT 1 FROM wp_posts p WHERE p.post_author=wp_users.ID) ORDER BY ID")?;
        let mut rows = q.query([])?;
        while let Some(row) = rows.next()? {
            let id = row.get::<_, i64>(0)?;
            let fields = values(db, "usermeta", id)?;
            let mut login = metadata(&fields, "wxr_login");
            let mut mail = metadata(&fields, "wxr_email");
            if login.is_empty() {
                login = row.get(1)?;
                mail = row.get(2)?
            }
            out.push_str("<wp:author>\n");
            wp(&mut out, "author_id", id);
            wp(&mut out, "author_login", &login);
            wp(&mut out, "author_email", mail);
            wp(&mut out, "author_display_name", row.get::<_, String>(3)?);
            wp(
                &mut out,
                "author_first_name",
                metadata(&fields, "first_name"),
            );
            wp(&mut out, "author_last_name", metadata(&fields, "last_name"));
            out.push_str("</wp:author>\n");
            authors.insert(id, login);
        }
    }
    {
        let mut q=db.prepare("SELECT t.term_id,t.name,t.slug,x.taxonomy,x.description,coalesce(parent.slug,'') FROM wp_terms t JOIN wp_term_taxonomy x USING(term_id) LEFT JOIN wp_terms parent ON parent.term_id=x.parent ORDER BY t.term_id")?;
        let mut rows = q.query([])?;
        while let Some(row) = rows.next()? {
            let id = row.get::<_, i64>(0)?;
            let tax = row.get::<_, String>(3)?;
            let (kind, name, slug_key, desc, parent) = match tax.as_str() {
                "category" => (
                    "category",
                    "cat_name",
                    "category_nicename",
                    "category_description",
                    "category_parent",
                ),
                "post_tag" => ("tag", "tag_name", "tag_slug", "tag_description", ""),
                _ => (
                    "term",
                    "term_name",
                    "term_slug",
                    "term_description",
                    "term_parent",
                ),
            };
            writeln!(out, "<wp:{kind}>").unwrap();
            wp(&mut out, "term_id", id);
            if kind == "term" {
                wp(&mut out, "term_taxonomy", &tax)
            }
            wp(&mut out, slug_key, row.get::<_, String>(2)?);
            if !parent.is_empty() {
                wp(&mut out, parent, row.get::<_, String>(5)?)
            }
            wp(&mut out, name, row.get::<_, String>(1)?);
            wp(&mut out, desc, row.get::<_, String>(4)?);
            for (key, v) in values(db, "termmeta", id)? {
                if !key.starts_with("_wpr_") {
                    pairs(&mut out, "termmeta", &key, &v)
                }
            }
            writeln!(out, "</wp:{kind}>").unwrap();
        }
    }
    {
        let mut stmt = db.prepare("SELECT ID FROM wp_posts ORDER BY ID")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id = row.get::<_, i64>(0)?;
            let p = posts::by_id(db, id)?;
            let cf = values(db, "postmeta", id)?;
            out.push_str("<item>\n");
            tag(&mut out, "title", &p.title);
            tag(&mut out, "link", p.link(&ctx)?);
            tag(&mut out, "pubDate", crate::data::rfc2822(&p.date)?);
            tag(
                &mut out,
                "dc:creator",
                authors.get(&p.author).ok_or_else(Fault::not_found)?,
            );
            writeln!(out, "<guid isPermaLink=\"false\">{}</guid>", xml(&p.guid)).unwrap();
            tag(&mut out, "description", "");
            tag(&mut out, "content:encoded", &p.content);
            tag(&mut out, "excerpt:encoded", &p.excerpt);
            wp(&mut out, "post_id", id);
            let export_status = if p.protected {
                "private".to_owned()
            } else {
                p.status.clone()
            };
            let local_date = zone.local_sql(&p.date)?;
            let local_modified = zone.local_sql(&p.modified)?;
            for (key, v) in [
                ("post_date", &local_date),
                ("post_date_gmt", &p.date),
                ("post_modified", &local_modified),
                ("post_modified_gmt", &p.modified),
                ("comment_status", &p.comments),
                ("ping_status", &p.pings),
                ("post_name", &p.slug),
                ("status", &export_status),
                ("post_type", &p.kind),
            ] {
                wp(&mut out, key, v)
            }
            wp(&mut out, "post_parent", p.parent);
            wp(&mut out, "menu_order", p.menu_order);
            wp(&mut out, "post_password", "");
            wp(&mut out, "is_sticky", i32::from(p.sticky));
            let mut override_keys = HashSet::new();
            if p.kind == "attachment" {
                let img = db
                    .query_row(
                        "SELECT filename,alt_text FROM media WHERE attachment=?",
                        [id],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                    )
                    .optional()?;
                if let Some((name, alt)) = img {
                    wp(
                        &mut out,
                        "attachment_url",
                        format!("{base}/wp-content/uploads/{name}"),
                    );
                    pairs(&mut out, "postmeta", "_wp_attached_file", &name);
                    pairs(&mut out, "postmeta", "_wp_attachment_image_alt", &alt);
                    override_keys.extend([
                        "_wp_attached_file",
                        "_wp_attachment_image_alt",
                        "_wp_attachment_metadata",
                    ]);
                } else {
                    wp(
                        &mut out,
                        "attachment_url",
                        metadata(&cf, "_wpr_pending_attachment"),
                    )
                }
            }
            let mut tq=db.prepare("SELECT x.taxonomy,t.slug,t.name FROM wp_term_relationships r JOIN wp_term_taxonomy x USING(term_taxonomy_id) JOIN wp_terms t USING(term_id) WHERE r.object_id=? ORDER BY r.term_order,t.term_id")?;
            let mut tr = tq.query([id])?;
            let mut emitted = false;
            while let Some(t) = tr.next()? {
                if p.kind == "post"
                    && t.get::<_, String>(0)? == "post_format"
                    && let Some(format) = crate::posts::formats::slug_type(&t.get::<_, String>(1)?)
                {
                    if emitted || format == "standard" || format != p.format {
                        continue;
                    }
                    emitted = true;
                }
                writeln!(
                    out,
                    "<category domain=\"{}\" nicename=\"{}\">{}</category>",
                    xml(&t.get::<_, String>(0)?),
                    xml(&t.get::<_, String>(1)?),
                    xml(&t.get::<_, String>(2)?)
                )
                .unwrap()
            }
            // Older native releases stored the scalar alone. Export a core
            // category even when such a site has no corresponding term row.
            if p.kind == "post"
                && !emitted
                && p.format != "standard"
                && crate::posts::FORMATS.contains(&p.format.as_str())
            {
                writeln!(
                    out,
                    r#"<category domain="post_format" nicename="post-format-{0}">{0}</category>"#,
                    p.format
                )
                .unwrap();
            }
            if p.featured > 0 {
                pairs(
                    &mut out,
                    "postmeta",
                    "_thumbnail_id",
                    &p.featured.to_string(),
                )
            }
            if !p.template.is_empty() {
                pairs(&mut out, "postmeta", "_wp_page_template", &p.template)
            }
            for (k, v) in cf {
                if !k.starts_with("_wpr_")
                    && !matches!(
                        k.as_str(),
                        "_thumbnail_id" | "_wp_page_template" | "_edit_lock"
                    )
                    && !override_keys.contains(k.as_str())
                {
                    pairs(&mut out, "postmeta", &k, &v)
                }
            }
            export_comments(db, &mut out, id, zone)?;
            out.push_str("</item>\n");
            if out.len() as u64 > MAX_XML {
                return Err(Fault::bad("Export exceeds the 64 MiB WXR limit."));
            }
        }
    }
    out.push_str("</channel>\n</rss>\n");
    if out.len() as u64 > MAX_XML {
        return Err(Fault::bad("Export exceeds the 64 MiB WXR limit."));
    }
    Ok(out)
}
pub fn export_file(db: &Connection, base: &str, output: &Path) -> Result<()> {
    let body = export(db, base)?;
    crate::paths::write_new(output, body.as_bytes())
}
