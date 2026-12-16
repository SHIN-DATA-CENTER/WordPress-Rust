mod filters;
pub(crate) mod formats;
mod hierarchy;
mod sticky;
use sticky::Listing;
pub(crate) mod sections;
use crate::{
    auth::{Actor, Role},
    data::{Data, Page, esc, iso, now, plain_html, positive, slug},
    db,
    error::{Fault, Result},
    media,
    query::Filter,
    rest::{Selection, embedded},
    terms,
    web::{Ctx, Http, created, ok, paged},
};
use axum::response::Response;
pub use hierarchy::{by_slug, unique_slug};
pub(crate) use hierarchy::{page_by_path, unique_slug_registered};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

const COLUMNS: &str = "ID,post_type,post_status,post_author,post_date,post_modified,post_name,post_title,post_content,post_excerpt,post_parent,menu_order,comment_status,ping_status,guid,featured_media,sticky,version,template,post_format,post_mime_type,EXISTS(SELECT 1 FROM post_passwords WHERE post_id=wp_posts.ID)";
pub(crate) const FORMATS: &[&str] = &[
    "standard", "aside", "gallery", "link", "image", "quote", "status", "video", "audio", "chat",
];
const STATUSES: &[&str] = &[
    "publish", "draft", "pending", "future", "private", "trash", "inherit",
];

#[derive(Clone, Default)]
pub struct Post {
    pub id: i64,
    pub kind: String,
    pub status: String,
    pub author: i64,
    pub date: String,
    pub modified: String,
    pub slug: String,
    pub title: String,
    pub content: String,
    pub excerpt: String,
    pub parent: i64,
    pub menu_order: i64,
    pub comments: String,
    pub pings: String,
    pub guid: String,
    pub featured: i64,
    pub sticky: bool,
    pub version: i64,
    pub template: String,
    pub format: String,
    pub mime: String,
    pub protected: bool,
    /// Only the private form preview can supply a non-persistent note list.
    #[doc(hidden)]
    pub transient_notes: Option<String>,
}
pub fn endpoint(kind: &str) -> &str {
    match kind {
        "post" => "posts",
        "page" => "pages",
        "attachment" => "media",
        "wp_block" => "blocks",
        "wp_navigation" => "navigation",
        _ => kind,
    }
}
pub fn type_name(endpoint: &str) -> Option<&'static str> {
    Some(match endpoint {
        "posts" => "post",
        "pages" => "page",
        "media" => "attachment",
        "blocks" => "wp_block",
        "navigation" => "wp_navigation",
        _ => return None,
    })
}
pub(crate) fn editable_kind(kind: &str) -> Role {
    match kind {
        "page" | "wp_block" | "wp_navigation" => Role::Editor,
        "attachment" => Role::Author,
        "post" => Role::Contributor,
        _ => Role::Editor,
    }
}
pub fn render(value: &str) -> String {
    let safe = ammonia::Builder::new()
        .add_generic_attributes(["class"])
        .add_tag_attributes("a", ["id"])
        .add_tag_attributes("li", ["id"])
        .add_tag_attributes("sup", ["data-fn"])
        .attribute_filter(crate::footnotes::attribute)
        .add_tags([
            "details",
            "summary",
            "nav",
            "time",
            "figure",
            "figcaption",
            "audio",
            "video",
            "source",
        ])
        .add_tag_attributes("audio", ["src", "controls", "preload", "aria-label"])
        .add_tag_attributes(
            "video",
            [
                "src",
                "controls",
                "preload",
                "poster",
                "width",
                "height",
                "aria-label",
            ],
        )
        .add_tag_attributes("source", ["src", "type"])
        .add_tag_attributes("img", ["loading"])
        .add_tag_attributes("nav", ["aria-label"])
        .add_tag_attributes("summary", ["aria-label"])
        .add_tag_attributes("details", ["open", "name"])
        .add_tag_attribute_values("a", "target", ["_blank"])
        .add_tag_attributes("span", ["aria-current", "aria-hidden"])
        .add_tag_attributes("a", ["aria-label", "aria-current"])
        .add_tag_attributes("td", ["aria-current"])
        .add_tag_attributes("th", ["scope"])
        .add_tag_attributes("time", ["datetime"])
        .clean(value)
        .to_string();
    if safe.is_empty()
        || safe.contains("<p>")
        || safe.contains("<p ")
        || safe.contains("<div")
        || safe.contains("<nav")
        || safe.contains("<h")
        || safe.contains("<ul")
        || ["<ol", "<pre", "<table", "<blockquote", "<details", "<hr"]
            .iter()
            .any(|tag| safe.contains(tag))
        || safe.contains("<figure")
    {
        return safe;
    }
    safe.split("\n\n")
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!("<p>{}</p>", s.replace('\n', "<br>\n")))
        .collect()
}
impl Post {
    pub fn row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            kind: r.get(1)?,
            status: r.get(2)?,
            author: r.get(3)?,
            date: r.get(4)?,
            modified: r.get(5)?,
            slug: r.get(6)?,
            title: r.get(7)?,
            content: r.get(8)?,
            excerpt: r.get(9)?,
            parent: r.get(10)?,
            menu_order: r.get(11)?,
            comments: r.get(12)?,
            pings: r.get(13)?,
            guid: r.get(14)?,
            featured: r.get(15)?,
            sticky: r.get(16)?,
            version: r.get(17)?,
            template: r.get(18)?,
            format: r.get(19)?,
            mime: r.get(20)?,
            protected: r.get(21)?,
            transient_notes: None,
        })
    }
    pub fn link(&self, c: &Ctx) -> Result<String> {
        crate::permalink::link(c, self)
    }
    pub fn editable(&self, user: &Actor) -> bool {
        user.role >= editable_kind(&self.kind) && user.can_edit(self.author, &self.status)
    }
    pub fn unlocked(&self, c: &Ctx) -> bool {
        !self.protected
            || c.post_access == Some(self.id)
            || c.user.as_ref().is_some_and(|actor| self.editable(actor))
    }
    pub fn visible(&self, c: &Ctx) -> bool {
        if matches!(self.kind.as_str(), "wp_block" | "wp_navigation") {
            return c.at_least(Role::Editor);
        }
        (self.status == "publish" || self.kind == "attachment" && self.status == "inherit")
            || c.user.as_ref().is_some_and(|actor| self.editable(actor))
    }
    pub fn summary(&self) -> String {
        if !self.excerpt.trim().is_empty() {
            return render(&self.excerpt);
        }
        let text = plain_html(sections::teaser(&self.content));
        let mut chars = text.chars();
        let mut excerpt = chars.by_ref().take(280).collect::<String>();
        if chars.next().is_some() {
            excerpt.push('…')
        }
        render(&excerpt)
    }
    pub fn json(&self, c: &Ctx, edit: bool, embed: bool) -> Result<Value> {
        self.representation(c, edit, &Selection::full(embed))
    }
    pub(crate) fn representation(&self, c: &Ctx, edit: bool, select: &Selection) -> Result<Value> {
        if !self.visible(c) {
            return Err(Fault::not_found());
        }
        if edit && !self.editable(c.actor()?) {
            return Err(Fault::denied());
        }
        let locked = !self.unlocked(c);
        let content = if locked || !select.field("content") {
            String::new()
        } else {
            crate::blocks::content(c, self)?
        };
        let summary = if locked || !select.field("excerpt") {
            String::new()
        } else {
            crate::smilies::display(c, self.summary())?
        };
        let route = endpoint(&self.kind);
        let api = format!("{}/wp-json/wp/v2", c.base);
        let collection = format!("{api}/{route}");
        let item = format!("{collection}/{}", self.id);
        let mut v = json!({
            "id":self.id,"date":c.clock.zone.local_iso(&self.date)?,"date_gmt":iso(&self.date),"modified":c.clock.zone.local_iso(&self.modified)?,"modified_gmt":iso(&self.modified),
            "guid":{"rendered":esc(&self.guid)},"slug":self.slug,"status":self.status,"type":self.kind,"link":self.link(c)?,
            "title":{"rendered":esc(&self.title)},"content":{"rendered":content,"protected":self.protected},
            "excerpt":{"rendered":summary,"protected":self.protected},"author":self.author,"featured_media":if locked{0}else{self.featured},
            "comment_status":self.comments,"ping_status":self.pings,"template":self.template,"meta":{},
            "_links":{"self":[{"href":item}],"collection":[{"href":collection}],"about":[{"href":format!("{api}/types/{}",self.kind)}],
                "author":[{"embeddable":true,"href":format!("{api}/users/{}",self.author)}],"replies":[{"embeddable":true,"href":format!("{api}/comments?post={}",self.id)}],
                "version-history":[{"href":format!("{item}/revisions")}]}});
        if edit {
            v["title"]["raw"] = json!(self.title);
            v["content"]["raw"] = json!(self.content);
            v["excerpt"]["raw"] = json!(self.excerpt);
            v["guid"]["raw"] = json!(self.guid);
            v["version"] = json!(self.version);
            v["permalink_template"] = json!(format!("{}/%postname%/", c.base));
            v["generated_slug"] = json!(slug(&self.title));
        }
        if self.kind == "wp_block" {
            let state = crate::blocks::patterns::sync_status(c.db, self.id)?;
            if edit && state.is_none() {
                v["wpr_pattern_sync_unavailable"] = json!(true)
            }
            v[crate::blocks::patterns::SYNC] = json!(state);
        }
        if self.kind == "post" {
            v["sticky"] = json!(self.sticky);
            v["format"] = json!(self.format);
            v["categories"] = json!(terms::relationships(c.db, self.id, "category")?);
            v["tags"] = json!(terms::relationships(c.db, self.id, "post_tag")?);
            v["_links"]["wp:term"] = json!([{"taxonomy":"category","embeddable":true,"href":format!("{api}/categories?post={}",self.id)},{"taxonomy":"post_tag","embeddable":true,"href":format!("{api}/tags?post={}",self.id)}]);
        } else {
            v["parent"] = json!(self.parent);
            v["menu_order"] = json!(self.menu_order)
        }
        if !locked && select.field("meta") {
            v["meta"] = c.registry.values(c.db, self, edit)?;
            if c.registry.core_notes(&self.kind) {
                match crate::footnotes::visible(c.db, self, edit)? {
                    Some(raw) if !raw.is_empty() && raw != "[]" => {
                        v["meta"]["footnotes"] = json!(raw)
                    }
                    None if edit => v["wpr_footnotes_unavailable"] = json!(true),
                    _ => {}
                }
            }
        }
        for tax in c.registry.taxes(&self.kind) {
            v[tax] = json!(terms::relationships(c.db, self.id, tax)?);
            let mut links = v["_links"]["wp:term"].take();
            if !links.is_array() {
                links = json!([]);
            }
            if let Some(items) = links.as_array_mut() {
                items.push(json!({"taxonomy":tax,"embeddable":true,"href":format!("{api}/{tax}?post={}",self.id)}));
            }
            v["_links"]["wp:term"] = links;
        }
        if self.kind == "attachment" {
            media::add_fields(c, self, &mut v, edit)?
        }
        if !locked && self.featured > 0 {
            v["_links"]["wp:featuredmedia"] =
                json!([{"embeddable":true,"href":format!("{api}/media/{}",self.featured)}])
        }
        if self.parent > 0
            && matches!(self.kind.as_str(), "page" | "attachment")
            && let Ok(parent) = by_id(c.db, self.parent)
            && c.registry.public(&parent.kind)
            && parent.status == "publish"
            && parent.visible(c)
        {
            v["_links"]["up"] = json!([{"href":format!("{api}/{}/{}",endpoint(&parent.kind),parent.id),"embeddable":true}]);
            if select.relation("up") {
                v["_embedded"]["up"] =
                    json!([parent.representation(c, false, &Selection::brief())?]);
            }
        }
        if select.relation("author") {
            let author = crate::users::get(c.db, self.author)?;
            v["_embedded"]["author"] = json!([embedded("user", author.json(c, false)?)]);
        }
        if select.relation("replies")
            && !locked
            && self.status == "publish"
            && c.registry.public(&self.kind)
        {
            v["_embedded"]["replies"] = json!([crate::comments::embedded_replies(c, self.id)?]);
        }
        if select.relation("wp:term")
            && (self.kind == "post" || c.registry.taxes(&self.kind).next().is_some())
        {
            let mut groups = vec![];
            for tax in ["category", "post_tag"]
                .into_iter()
                .filter(|_| self.kind == "post")
                .chain(c.registry.taxes(&self.kind))
            {
                let mut group = vec![];
                for term_id in terms::relationships(c.db, self.id, tax)? {
                    group.push(embedded("term", terms::get(c.db, tax, term_id)?.json(c)))
                }
                groups.push(group)
            }
            v["_embedded"]["wp:term"] = json!(groups);
        }
        if select.relation("wp:featuredmedia")
            && !locked
            && self.featured > 0
            && let Ok(p) = get(c.db, "attachment", self.featured)
            && p.status == "inherit"
            && p.visible(c)
        {
            v["_embedded"]["wp:featuredmedia"] =
                json!([p.representation(c, false, &Selection::brief())?]);
        }
        Ok(select.finish(v))
    }
}
pub fn get(db: &Connection, kind: &str, id: i64) -> Result<Post> {
    db.query_row(
        &format!("SELECT {COLUMNS} FROM wp_posts WHERE ID=? AND post_type=?"),
        params![id, kind],
        Post::row,
    )
    .optional()?
    .ok_or_else(Fault::not_found)
}
pub fn by_id(db: &Connection, id: i64) -> Result<Post> {
    db.query_row(
        &format!("SELECT {COLUMNS} FROM wp_posts WHERE ID=?"),
        [id],
        Post::row,
    )
    .optional()?
    .ok_or_else(Fault::not_found)
}
pub fn listing(c: &Ctx, kind: &str, q: &Data) -> Result<(i64, Vec<Post>)> {
    listing_select(c, kind, q, Listing::Normal)
}
pub(crate) fn index_listing(c: &Ctx, q: &Data) -> Result<(i64, Vec<Post>)> {
    listing_select(c, "post", q, Listing::Index)
}
pub(crate) fn loop_listing(c: &Ctx, q: &Data) -> Result<(i64, Vec<Post>)> {
    listing_select(c, "post", q, Listing::Loop)
}
fn preview_columns() -> String {
    COLUMNS.replace(
        "post_content,post_excerpt",
        "substr(post_content,1,4096),substr(post_excerpt,1,2048)",
    )
}
/// Bound memory when a block only needs a short excerpt, not entire articles.
pub(crate) fn listing_preview(c: &Ctx, kind: &str, q: &Data) -> Result<(i64, Vec<Post>)> {
    listing_select(c, kind, q, Listing::Preview)
}
/// Never materialize multi-megabyte article bodies to compute a comment link.
pub(crate) fn link_preview(db: &Connection, id: i64) -> Result<Post> {
    db.prepare_cached(&format!(
        "SELECT {} FROM wp_posts WHERE ID=?",
        preview_columns()
    ))?
    .query_row([id], Post::row)
    .optional()?
    .ok_or_else(Fault::not_found)
}
fn listing_select(c: &Ctx, kind: &str, q: &Data, mode: Listing) -> Result<(i64, Vec<Post>)> {
    let include_protected = mode.full();
    let preview = (!include_protected).then(preview_columns);
    let columns = preview.as_deref().unwrap_or(COLUMNS);
    let mut f = Filter::default();
    if !include_protected || !q.text("search", "").is_empty() && q.text("context", "view") != "edit"
    {
        f.clause("NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=wp_posts.ID)");
    }
    if kind == "any" {
        f.any("post_type IN ({})", c.registry.public_types());
        f.any("post_type IN ({})", q.list("subtype")?);
    } else {
        f.one("post_type=?", kind.to_owned())
    }
    if matches!(kind, "wp_block" | "wp_navigation") {
        c.require(Role::Editor)?;
    }
    let mut statuses = q.list("status")?;
    if statuses.is_empty() {
        statuses.push(if kind == "attachment" {
            "inherit".into()
        } else {
            "publish".into()
        })
    }
    if statuses
        .iter()
        .any(|v| !matches!(v.as_str(), "publish") && !(v == "inherit" && kind == "attachment"))
    {
        let a = c.require(editable_kind(kind))?;
        if a.role < Role::Editor {
            f.one("(post_status='publish' OR post_author=?)", a.id)
        }
        if statuses == ["any"] {
            statuses = STATUSES
                .iter()
                .filter(|x| **x != "trash")
                .map(|s| s.to_string())
                .collect()
        }
    }
    if statuses.iter().any(|x| !STATUSES.contains(&x.as_str())) {
        return Err(Fault::bad("Invalid post status."));
    }
    f.any("post_status IN ({})", statuses);
    if q.text("context", "view") == "edit" {
        let a = c.require(editable_kind(kind))?;
        if a.role < Role::Editor {
            f.one("post_author=?", a.id)
        }
        if a.role == Role::Contributor {
            f.clause("post_status IN ('draft','pending','trash')")
        }
    }
    f.ids(q, "ID")?;
    f.any("post_name IN ({})", q.list("slug")?);
    f.any("post_author IN ({})", q.ids("author")?);
    f.any("post_author NOT IN ({})", q.ids("author_exclude")?);
    filters::filters(&mut f, c, q, kind == "attachment")?;
    if q.has("format") {
        f.any("post_format IN ({})", q.list("format")?);
    }
    if q.has("sticky") {
        f.one("sticky=?", q.flag("sticky", false)? as i64)
    }
    if q.has("menu_order") {
        f.one("menu_order=?", q.number("menu_order", 0)?)
    }
    if kind == "attachment" && (q.has("media_type") || q.has("mime_type")) {
        // As of WP 6.9 these two arguments accept lists and form a union,
        // not an intersection. Unsupported filters must not widen results.
        let mut types = std::collections::BTreeSet::new();
        for family in q.list("media_type")? {
            if !matches!(
                family.as_str(),
                "image" | "audio" | "video" | "application" | "text"
            ) {
                return Err(Fault::bad("Invalid media family."));
            }
            let prefix = format!("{family}/");
            types.extend(
                media::binary::MIME_TYPES
                    .into_iter()
                    .filter(|t| t.starts_with(&prefix)),
            );
        }
        for value in q.list("mime_type")? {
            types.insert(
                media::binary::allowed(&value)
                    .ok_or_else(|| Fault::bad("Unsupported attachment MIME type."))?,
            );
        }
        if types.is_empty() {
            f.clause("0");
        } else {
            f.any(
                "post_mime_type IN ({})",
                types.into_iter().map(str::to_owned).collect(),
            );
        }
    } else if q.has("mime_type") {
        f.one("post_mime_type=?", q.text("mime_type", "").to_owned());
    }
    for (key, sql) in [
        ("after", "post_date>?"),
        ("before", "post_date<?"),
        ("modified_after", "post_modified>?"),
        ("modified_before", "post_modified<?"),
    ] {
        if q.has(key) {
            f.one(sql, c.clock.zone.to_utc(q.text(key, ""))?)
        }
    }
    if q.has("wpr_archive_week") {
        f.one(
            "wpr_archive_week(post_date)=?",
            q.text("wpr_archive_week", "").to_owned(),
        );
    }
    let order = filters::order(&mut f, q)?;
    let page = Page::new(q)?;
    let ceiling = mode.ceiling(q, page)?;
    let (total, mut list) = f.page(c.db, columns, "wp_posts", &order, page, Post::row)?;
    sticky::prepend(c.db, columns, f, ceiling, total, &mut list)?;
    Ok((total, list))
}
fn select_template(c: &Ctx, kind: &str, p: &mut Post, d: &Data) -> Result<()> {
    if let Some(value) = d.0.get("template") {
        let name = value
            .as_str()
            .ok_or_else(|| Fault::bad("Choose a template name."))?;
        let selection = if name == "default" { "" } else { name };
        // Unknown legacy names survive imports and theme changes. New
        // assignments must resolve for this post type in the active theme.
        if selection != p.template
            && !selection.is_empty()
            && crate::themes::active(c.db)?
                .assignment(kind, selection)
                .is_none()
        {
            return Err(Fault::bad(
                "This theme does not offer that template for this post type.",
            ));
        }
        p.template = selection.into();
    }
    Ok(())
}

pub(crate) fn preview_record(c: &Ctx, d: &Data) -> Result<Post> {
    let kind = d.required("post_type", 20)?;
    if !c.registry.public(kind) {
        return Err(Fault::bad("Choose a public post type."));
    }
    let actor = c.require(editable_kind(kind))?;
    let id = d.number("id", -1)?;
    let expected = d.number("version", -1)?;
    let mut page = if id == 0 && expected == 0 {
        let date = now();
        Post {
            kind: kind.into(),
            author: actor.id,
            status: "draft".into(),
            date: date.clone(),
            modified: date,
            slug: "preview".into(),
            format: "standard".into(),
            comments: "closed".into(),
            pings: "closed".into(),
            ..Post::default()
        }
    } else if id > 0 {
        let item = get(c.db, kind, id)?;
        if !item.editable(actor) {
            return Err(Fault::denied());
        }
        if item.status == "trash" || item.version != expected {
            return Err(Fault::conflict(
                "Reload this item before previewing changes.",
            ));
        }
        item
    } else {
        return Err(Fault::bad("Expected an item and current version."));
    };
    for (field, destination) in [
        ("title", &mut page.title),
        ("content", &mut page.content),
        ("excerpt", &mut page.excerpt),
    ] {
        if let Some(raw) = d.0.get(field) {
            *destination = raw
                .as_str()
                .filter(|s| !s.contains('\0'))
                .ok_or_else(|| Fault::bad("Expected plain text fields."))?
                .replace("\r\n", "\n");
        }
    }
    page.title = page.title.trim().to_owned();
    check_size(&page)?;
    select_template(c, kind, &mut page, d)?;
    if let Some(raw) = d.0.get("footnotes") {
        page.transient_notes = Some(
            raw.as_str()
                .filter(|raw| c.registry.core_notes(kind) && crate::footnotes::valid(raw))
                .ok_or_else(|| Fault::bad("Expected a valid core footnote list."))?
                .to_owned(),
        );
    }
    Ok(page)
}

fn check_size(p: &Post) -> Result<()> {
    if p.title.len() > 4096 || p.content.len() > 4 * 1024 * 1024 || p.excerpt.len() > 100_000 {
        return Err(Fault::bad("Post is too large."));
    }
    Ok(())
}
// A cooperating client can supply a compare-and-swap token for its own
// working copy. Zero means the editor did not see one when it opened.
fn check_autosave(db: &Connection, post: i64, actor: i64, d: &Data) -> Result<()> {
    if d.has("autosave_id") {
        let copy: i64 = db.query_row(
            "SELECT COALESCE(MAX(id),0) FROM revisions WHERE post_id=? AND author=? AND autosave=1",
            params![post, actor],
            |r| r.get(0),
        )?;
        if copy != d.number("autosave_id", -1)? {
            return Err(Fault::conflict(
                "Another tab changed your working copy. Reload before saving.",
            ));
        }
    }
    Ok(())
}
fn clear_site_selection(db: &Connection, p: &Post) -> Result<()> {
    let key = match p.kind.as_str() {
        "wp_navigation" => "primary_navigation",
        "wp_block" => "sidebar_pattern",
        _ => return Ok(()),
    };
    if db::opt(db, key, "0")? == p.id.to_string() {
        db::set(db, key, "0")?;
    }
    Ok(())
}
pub fn save(c: &Ctx, kind: &str, id: Option<i64>, d: &Data) -> Result<Post> {
    let actor = c.require(editable_kind(kind))?;
    let prior = id.map(|id| get(c.db, kind, id)).transpose()?;
    if let Some(old) = &prior {
        if !old.editable(actor) {
            return Err(Fault::denied());
        }
        if d.number("version", old.version)? != old.version {
            return Err(Fault::conflict(
                "This post has changed. Reload before saving.",
            ));
        }
        check_autosave(c.db, old.id, actor.id, d)?;
        if d.has("autosave_id") {
            c.db.execute(
                "DELETE FROM revisions WHERE post_id=? AND author=? AND autosave=1",
                params![old.id, actor.id],
            )?;
        }
        if old.status == "trash" && d.text("status", "trash") == "trash" {
            return Err(Fault::bad("Restore this post before editing."));
        }
    }
    let mut p = prior.clone().unwrap_or_else(|| Post {
        status: if kind == "attachment" {
            "inherit"
        } else {
            "draft"
        }
        .into(),
        author: actor.id,
        date: now(),
        kind: kind.into(),
        format: "standard".into(),
        comments: if kind == "post" {
            c.opt("default_comment_status", "open")
                .unwrap_or_else(|_| "closed".into())
        } else {
            "closed".into()
        },
        pings: "closed".into(),
        ..Post::default()
    });
    p.author = d.number("author", p.author)?;
    if p.author != actor.id {
        actor.require(Role::Editor)?;
        let user = crate::users::get(c.db, p.author)?;
        if user.role < editable_kind(kind) && prior.as_ref().is_none_or(|p| p.author != user.id) {
            return Err(Fault::bad(
                "The selected author cannot edit this post type.",
            ));
        }
    }
    p.status = d.only("status", STATUSES, &p.status)?;
    if p.status == "trash" || p.status == "inherit" && kind != "attachment" {
        return Err(Fault::bad("Use DELETE to move to trash."));
    }
    if kind == "attachment" && p.status != "inherit" {
        return Err(Fault::bad("Attachments use inherit status."));
    }
    if matches!(p.status.as_str(), "publish" | "private" | "future") {
        actor.require(Role::Author)?;
    }
    p.title = d.text("title", &p.title).trim().to_owned();
    p.content = d
        .text("content", d.text("description", &p.content))
        .to_owned();
    p.excerpt = d.text("excerpt", d.text("caption", &p.excerpt)).to_owned();
    if p.title.is_empty() && p.content.is_empty() && p.excerpt.is_empty() {
        return Err(Fault::bad("Title, content and excerpt are empty."));
    }
    check_size(&p)?;
    if let Some(stamp) = c.clock.zone.requested(d)? {
        p.date = stamp;
    } else if p.status == "publish"
        && prior
            .as_ref()
            .is_some_and(|old| matches!(old.status.as_str(), "draft" | "pending"))
    {
        p.date = now()
    }
    if p.status == "publish" && p.date > now() {
        p.status = "future".into()
    }
    if p.status == "future" && p.date <= now() {
        return Err(Fault::bad("Scheduled posts need a future date."));
    }
    // Evaluate the final status, including public posts moved to a future date.
    if prior.is_some() && p.status != "publish" {
        clear_site_selection(c.db, &p)?;
    }
    p.comments = d.only("comment_status", &["open", "closed"], &p.comments)?;
    p.pings = d.only("ping_status", &["open", "closed"], &p.pings)?;
    select_template(c, kind, &mut p, d)?;
    if kind == "post" {
        let sticky = d.flag("sticky", p.sticky)?;
        if sticky != p.sticky {
            actor.require(Role::Editor)?;
        }
        p.sticky = sticky;
        if d.has("format") {
            p.format = d.only("format", FORMATS, &p.format)?;
        }
    }
    if matches!(kind, "page" | "attachment") {
        p.parent = d.number(
            if kind == "attachment" {
                "post"
            } else {
                "parent"
            },
            p.parent,
        )?;
        p.menu_order = d.number("menu_order", p.menu_order)?;
        let mut cursor = p.parent;
        for _ in 0..64 {
            if cursor == 0 {
                break;
            }
            if cursor == p.id {
                return Err(Fault::bad("Parent cycle."));
            }
            let parent = by_id(c.db, cursor)?;
            if !parent.visible(c)
                || parent.status == "trash"
                || kind == "page" && parent.kind != "page"
                || kind == "attachment" && !matches!(parent.kind.as_str(), "page" | "post")
            {
                return Err(Fault::bad("Invalid parent."));
            }
            cursor = parent.parent;
        }
        if cursor != 0 {
            return Err(Fault::bad("Hierarchy too deep."));
        }
    }
    let requested = d.text("slug", &p.slug);
    p.slug = unique_slug_registered(
        c.db,
        &c.registry,
        kind,
        p.parent,
        if requested.is_empty() {
            &p.title
        } else {
            requested
        },
        p.id,
    )?;
    p.featured = d.number("featured_media", p.featured)?;
    if p.featured != 0 && {
        let featured = get(c.db, "attachment", p.featured)?;
        !featured.visible(c) || featured.status != "inherit" || !featured.mime.starts_with("image/")
    } {
        return Err(Fault::bad("Invalid featured media."));
    }
    let before = prior
        .as_ref()
        .filter(|old| old.status == "publish" && c.registry.public(kind))
        .map(|old| crate::permalink::relative(c, old))
        .transpose()?;
    if let Some(old) = prior {
        if kind == "page"
            && old.status == "publish"
            && (old.slug != p.slug || old.parent != p.parent)
        {
            crate::permalink::remember_descendants(c, &old)?;
        }
        let notes = if c.registry.core_notes(kind) {
            crate::footnotes::snapshot(c.db, old.id)?
        } else {
            None
        };
        let changed = notes.as_deref().is_some_and(|prior| {
            d.0.get("meta")
                .and_then(|m| m.get("footnotes"))
                .is_some_and(|v| v.as_str().unwrap_or("[]") != prior)
        });
        if old.title != p.title || old.content != p.content || old.excerpt != p.excerpt || changed {
            revision(c.db, &old, actor.id, false, notes.as_deref())?;
        }
    } else {
        c.db.execute(
            "INSERT INTO wp_posts(post_type,post_author,post_name,post_parent) VALUES(?,?,?,?)",
            params![kind, p.author, p.slug, p.parent],
        )?;
        p.id = c.db.last_insert_rowid();
        p.guid = format!(
            "{}/?{}={}",
            c.base,
            match kind {
                "page" => "page_id",
                "attachment" => "attachment_id",
                _ => "p",
            },
            p.id
        )
    }
    c.db.execute("UPDATE wp_posts SET post_author=?,post_name=?,post_status=?,post_title=?,post_content=?,post_excerpt=?,post_date=?,post_modified=CURRENT_TIMESTAMP,post_parent=?,menu_order=?,comment_status=?,ping_status=?,featured_media=?,sticky=?,template=?,post_format=?,guid=?,version=?,before_trash=NULL WHERE ID=?",
        params![p.author,p.slug,p.status,p.title,p.content,p.excerpt,p.date,p.parent,p.menu_order,p.comments,p.pings,p.featured,p.sticky,p.template,p.format,p.guid,p.version+1,p.id])?;
    if kind == "post" {
        if d.has("format") && !c.registry.taxonomies.contains_key("post_format") {
            formats::assign(c.db, p.id, &p.format)?;
        }
        for (key, tax) in [("categories", "category"), ("tags", "post_tag")] {
            if d.has(key) || id.is_none() {
                let mut ids = d.ids(key)?;
                if tax == "category" && ids.is_empty() {
                    ids.push(positive(&c.opt("default_category", "1")?)?)
                }
                terms::assign(c.db, p.id, tax, &ids)?;
            }
        }
    } else if kind == "attachment" && d.has("alt_text") {
        if d.text("alt_text", "").len() > 4096 {
            return Err(Fault::bad("Alternative text is too long."));
        }
        c.db.execute(
            "UPDATE media SET alt_text=? WHERE attachment=?",
            params![d.text("alt_text", ""), p.id],
        )?;
    }
    c.registry.update(c.db, &p, d)?;
    crate::post_access::update(c, &p, d)?;
    let current = get(c.db, kind, p.id)?;
    if let Some(old) = before
        && crate::permalink::relative(c, &current)? != old
    {
        crate::permalink::remember(c.db, p.id, &old)?;
    }
    Ok(current)
}
pub fn remove(c: &Ctx, kind: &str, id: i64, force: bool) -> Result<Value> {
    remove_checked(c, kind, id, force, &Data::default())
}
fn remove_checked(c: &Ctx, kind: &str, id: i64, force: bool, query: &Data) -> Result<Value> {
    let p = get(c.db, kind, id)?;
    let actor = c.actor()?;
    if !p.editable(actor) {
        return Err(Fault::denied());
    }
    // Check after edit permissions and inside the route's write transaction,
    // before any side effect. Older clients can still omit the precondition.
    if matches!(kind, "post" | "page" | "attachment")
        && query.number("version", p.version)? != p.version
    {
        return Err(Fault::conflict(
            "This post has changed. Reload before deleting.",
        ));
    }
    let previous = p.json(c, true, false)?;
    clear_site_selection(c.db, &p)?;
    if kind == "page" && c.opt("wp_page_for_privacy_policy", "0")? == id.to_string() {
        db::set(c.db, "wp_page_for_privacy_policy", "0")?;
    }
    if force {
        if p.kind == "page" && p.status == "publish" {
            crate::permalink::remember_descendants(c, &p)?;
        }
        c.db.execute(
            "UPDATE wp_posts SET featured_media=0 WHERE featured_media=?",
            [id],
        )?;
        if kind == "attachment" {
            crate::media::branding::detach(c.db, id)?;
        }
        c.db.execute("DELETE FROM wp_posts WHERE ID=?", [id])?;
        hierarchy::promote(c, &p)?;
        return Ok(json!({"deleted":true,"previous":previous}));
    }
    if p.status == "trash" {
        return Err(Fault::conflict("Post is already in trash."));
    }
    if kind == "attachment" {
        return Err(Fault::bad("Deleting media requires force=true."));
    }
    c.db.execute("UPDATE wp_posts SET before_trash=post_status,post_status='trash',post_modified=CURRENT_TIMESTAMP,version=version+1 WHERE ID=?",[id])?;
    get(c.db, kind, id)?.json(c, true, false)
}
fn revision(
    db: &Connection,
    p: &Post,
    actor: i64,
    autosave: bool,
    notes: Option<&str>,
) -> Result<i64> {
    if autosave {
        db.execute(
            "DELETE FROM revisions WHERE post_id=? AND author=? AND autosave=1",
            params![p.id, actor],
        )?;
    }
    db.execute(
        "INSERT INTO revisions(post_id,author,title,content,excerpt,autosave,footnotes) VALUES(?,?,?,?,?,?,?)",
        params![p.id, actor, p.title, p.content, p.excerpt, autosave,notes],
    )?;
    Ok(db.last_insert_rowid())
}
const REV_FIELDS: &str = "id,post_id,author,date,title,content,excerpt,autosave,footnotes";
fn rev_json(r: &Row, zone: crate::clock::Zone) -> rusqlite::Result<Value> {
    let stamp = r.get::<_, String>(3)?;
    let dt = iso(&stamp);
    let local = zone
        .local_iso(&stamp)
        .map_err(|_| rusqlite::Error::InvalidQuery)?;
    let id = r.get::<_, i64>(0)?;
    let post = r.get::<_, i64>(1)?;
    let title = r.get::<_, String>(4)?;
    let body = r.get::<_, String>(5)?;
    let excerpt = r.get::<_, String>(6)?;
    let notes: Option<String> = r.get(8)?;
    let mut record = json!({"id":id,"parent":post,"author":r.get::<_,i64>(2)?,"date":local,"date_gmt":dt,"modified":local,"modified_gmt":dt,"slug":format!("{post}-revision-v1"),
        "title":{"raw":title,"rendered":esc(&title)},"content":{"raw":body,"rendered":render(&body)},"excerpt":{"raw":excerpt,"rendered":render(&excerpt)}});
    if let Some(raw) = notes {
        record["meta"] = json!({"footnotes":raw});
    }
    Ok(record)
}
fn revisions(c: &Ctx, r: &Http, p: Post, parts: &[&str]) -> Result<Response> {
    let actor = c.actor()?;
    if !p.editable(actor) {
        return Err(Fault::denied());
    }
    let auto = parts[0] == "autosaves";
    if !r.read() && r.body.number("version", p.version)? != p.version {
        return Err(Fault::conflict(
            "The post changed. Reload before updating its history.",
        ));
    }
    if parts.len() > 2 && !matches!(parts, [_, _, "restore"]) {
        return Err(Fault::not_found());
    }
    let id = parts.get(1).map(|s| positive(s)).transpose()?;
    if r.read() && id.is_none() {
        let mut f = Filter::default();
        f.one("post_id=?", p.id);
        f.one("autosave=?", auto as i64);
        if auto {
            f.one("author=?", actor.id)
        }
        let page = Page::new(&r.q)?;
        let (total, list) = f.page(c.db, REV_FIELDS, "revisions", "id DESC", page, |r| {
            rev_json(r, c.clock.zone)
        })?;
        return paged(&r.q, page, total, list);
    }
    let load = |id: i64| -> Result<Value> {
        c.db.query_row(&format!("SELECT {REV_FIELDS} FROM revisions WHERE id=?1 AND post_id=?2 AND autosave=?3 AND (NOT ?3 OR author=?4)"),params![id,p.id,auto,actor.id],|r|rev_json(r,c.clock.zone)).optional()?.ok_or_else(Fault::not_found)
    };
    if let Some(id) = id {
        let record = load(id)?;
        if r.read() {
            return Ok(ok(r.q.project(record)?));
        }
        if r.is_delete() {
            // WP_REST_Revisions_Controller::delete_item does not trash revisions.
            // Discarding the actor's private autosave is a separate editor action.
            if !auto && !r.q.flag("force", false)? {
                return Err(Fault(
                    axum::http::StatusCode::NOT_IMPLEMENTED,
                    "rest_trash_not_supported",
                    "Revisions cannot be trashed. Set force=true to delete.".into(),
                ));
            }
            c.db.execute("DELETE FROM revisions WHERE id=?", [id])?;
            return Ok(ok(json!({"deleted":true,"previous":record})));
        }
        if parts.get(2) == Some(&"restore") {
            let mut input = Data::default();
            for field in ["title", "content", "excerpt"] {
                input.set(field, record[field]["raw"].clone())
            }
            if record["meta"]["footnotes"].is_string() {
                if !c.registry.core_notes(&p.kind) {
                    return Err(Fault::conflict(
                        "A custom field now owns this revision's footnotes.",
                    ));
                }
                input.set("meta", record["meta"].clone());
            }
            return Ok(ok(
                save(c, &p.kind, Some(p.id), &input)?.json(c, true, false)?
            ));
        }
    } else if auto && !r.is_delete() {
        let mut snapshot = p.clone();
        snapshot.title = r.body.text("title", &snapshot.title).into();
        snapshot.content = r.body.text("content", &snapshot.content).into();
        snapshot.excerpt = r.body.text("excerpt", &snapshot.excerpt).into();
        check_size(&snapshot)?;
        check_autosave(c.db, p.id, actor.id, &r.body)?;
        let notes = if c.registry.core_notes(&p.kind) {
            let prior = crate::footnotes::snapshot(c.db, p.id)?;
            match crate::footnotes::change(&r.body)? {
                Some(_) if prior.is_none() => {
                    return Err(Fault::conflict(
                        "Review ambiguous imported footnotes first.",
                    ));
                }
                Some(raw) => Some(raw.to_owned()),
                None => prior,
            }
        } else {
            None
        };
        let new = revision(c.db, &snapshot, actor.id, true, notes.as_deref())?;
        return Ok(created(load(new)?));
    }
    Err(Fault::not_found())
}
pub fn route(c: &Ctx, r: &Http, kind: &str, parts: &[&str]) -> Result<Response> {
    let id = parts.first().map(|x| positive(x)).transpose()?;
    if kind == "attachment"
        && matches!(parts, [_, "post-process"])
        && r.method == axum::http::Method::POST
    {
        return media::subsizes::post_process(c, r, id.ok_or_else(Fault::not_found)?);
    }
    if kind == "attachment" && matches!(parts, [_, "edit"]) && r.method == axum::http::Method::POST
    {
        return media::edit(c, r, id.ok_or_else(Fault::not_found)?);
    }
    if parts.len() >= 2 {
        if !matches!(parts[1], "revisions" | "autosaves") {
            return Err(Fault::not_found());
        }
        let handle = || {
            revisions(
                c,
                r,
                get(c.db, kind, id.ok_or_else(Fault::not_found)?)?,
                &parts[1..],
            )
        };
        return if r.read() {
            handle()
        } else {
            db::atomic(c.db, handle)
        };
    }
    if r.read() {
        let edit = r.q.only("context", &["view", "embed", "edit"], "view")? == "edit";
        let select = Selection::from_query(&r.q)?;
        if let Some(id) = id {
            return Ok(ok(r.q.project(
                get(c.db, kind, id)?.representation(c, edit, &select)?,
            )?));
        }
        // The REST controller normally ignores stickies. Do not reinterpret
        // a previously registered native taxonomy with the same name.
        let (total, list) = if kind == "post"
            && !c.registry.taxonomies.contains_key("ignore_sticky")
            && !r.q.flag("ignore_sticky", true)?
        {
            index_listing(c, &r.q)?
        } else {
            listing(c, kind, &r.q)?
        };
        let values = list
            .iter()
            .map(|p| p.representation(c, edit, &select))
            .collect::<Result<Vec<_>>>()?;
        return paged(&r.q, Page::new(&r.q)?, total, values);
    }
    if kind == "attachment" && id.is_none() && !r.is_delete() {
        return media::upload(c, r);
    }
    db::atomic(c.db, || {
        if r.is_delete() {
            return Ok(ok(remove_checked(
                c,
                kind,
                id.ok_or_else(Fault::not_found)?,
                r.q.flag("force", false)?,
                &r.q,
            )?));
        }
        let value = save(c, kind, id, &r.body)?.json(c, true, false)?;
        Ok(if id.is_some() {
            ok(value)
        } else {
            created(value)
        })
    })
}
