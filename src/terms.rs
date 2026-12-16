use crate::{
    auth::Role,
    data::{Data, positive, slug},
    db,
    error::{Fault, Result},
    posts,
    web::{Ctx, Http, created, ok},
};
use axum::response::Response;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

mod archive;
pub(crate) mod bases;
pub(crate) use archive::{ancestry, archive_at, by_archive_slug, term_path};
mod collection;
pub(crate) use collection::listing_many;

fn post_types<'a>(c: &'a Ctx, tax: &str) -> impl Iterator<Item = &'a str> {
    matches!(tax, "category" | "post_tag")
        .then_some("post")
        .into_iter()
        .chain(
            c.registry
                .taxonomies
                .get(tax)
                .into_iter()
                .flat_map(|spec| spec.types.iter().map(String::as_str)),
        )
}

pub fn route_name(tax: &str) -> &str {
    match tax {
        "category" => "categories",
        "post_tag" => "tags",
        other => other,
    }
}
pub fn path_name(tax: &str) -> &str {
    match tax {
        "post_tag" => "tag",
        other => other,
    }
}
const COLUMNS: &str = "t.term_id,t.name,t.slug,x.taxonomy,x.description,x.parent,
    (SELECT count(*) FROM wp_term_relationships r JOIN wp_posts p ON p.ID=r.object_id
     WHERE r.term_taxonomy_id=x.term_taxonomy_id AND p.post_status='publish') AS published_count";
const FROM: &str = "wp_terms t JOIN wp_term_taxonomy x ON x.term_id=t.term_id";
pub struct Term {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub tax: String,
    pub description: String,
    pub parent: i64,
    pub count: i64,
}
impl Term {
    fn row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            name: r.get(1)?,
            slug: r.get(2)?,
            tax: r.get(3)?,
            description: r.get(4)?,
            parent: r.get(5)?,
            count: r.get(6)?,
        })
    }
    pub fn json(&self, c: &Ctx) -> Value {
        let api = format!("{}/wp-json/wp/v2", c.base);
        let endpoint = route_name(&self.tax);
        let collection = format!("{api}/{endpoint}");
        let mut links = json!({
            "self":[{"href":format!("{collection}/{}",self.id)}],
            "collection":[{"href":collection}],
            "about":[{"href":format!("{api}/taxonomies/{}",self.tax)}]
        });
        let related = post_types(c, &self.tax)
            .map(|kind| json!({"href":format!("{api}/{}?{endpoint}={}",posts::endpoint(kind),self.id)}))
            .collect::<Vec<_>>();
        if !related.is_empty() {
            links["wp:post_type"] = Value::Array(related);
        }
        let mut v = json!({
            "id":self.id,"count":self.count,"description":self.description,
            "link":self.archive_link(c),
            "name":self.name,"slug":self.slug,"taxonomy":self.tax,"meta":{},"_links":links
        });
        if c.registry.hierarchical(&self.tax) {
            v["parent"] = json!(self.parent);
            if self.parent > 0 && self.parent != self.id {
                v["_links"]["up"] =
                    json!([{"href":format!("{collection}/{}",self.parent),"embeddable":true}]);
            }
        }
        v
    }
}
pub fn get(db: &Connection, tax: &str, id: i64) -> Result<Term> {
    db.query_row(
        &format!("SELECT {COLUMNS} FROM {FROM} WHERE t.term_id=? AND x.taxonomy=?"),
        params![id, tax],
        Term::row,
    )
    .optional()?
    .ok_or_else(Fault::not_found)
}
pub fn by_slug(db: &Connection, tax: &str, name: &str) -> Result<Option<i64>> {
    Ok(db.query_row("SELECT term_id FROM wp_terms JOIN wp_term_taxonomy USING(term_id) WHERE slug=? AND taxonomy=?",params![name,tax],|r|r.get(0)).optional()?)
}
pub fn listing(c: &Ctx, tax: &str, q: &Data) -> Result<(i64, Vec<Term>)> {
    listing_many(c, vec![tax.to_owned()], q)
}
pub fn relationships(db: &Connection, id: i64, tax: &str) -> Result<Vec<i64>> {
    let mut s=db.prepare("SELECT x.term_id FROM wp_term_relationships r JOIN wp_term_taxonomy x USING(term_taxonomy_id) WHERE r.object_id=? AND x.taxonomy=? ORDER BY r.term_order,x.term_id")?;
    Ok(s.query_map(params![id, tax], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn assign(db: &Connection, id: i64, tax: &str, ids: &[i64]) -> Result<()> {
    db.execute("DELETE FROM wp_term_relationships WHERE object_id=? AND term_taxonomy_id IN (SELECT term_taxonomy_id FROM wp_term_taxonomy WHERE taxonomy=?)",params![id,tax])?;
    for (i, target) in ids.iter().enumerate() {
        if db.execute("INSERT INTO wp_term_relationships(object_id,term_taxonomy_id,term_order) SELECT ?,term_taxonomy_id,? FROM wp_term_taxonomy WHERE term_id=? AND taxonomy=?",params![id,i,target,tax])?!=1{return Err(Fault::bad("Unknown taxonomy term."))}
    }
    Ok(())
}
pub fn insert(
    db: &Connection,
    tax: &str,
    name: &str,
    slug_value: &str,
    description: &str,
    parent: i64,
) -> Result<i64> {
    if name.trim().is_empty() || slug_value.is_empty() {
        return Err(Fault::bad("Term name and slug are required."));
    }
    if by_slug(db, tax, slug_value)?.is_some() {
        return Err(Fault::conflict("Term already exists."));
    }
    db.execute(
        "INSERT INTO wp_terms(name,slug) VALUES(?,?)",
        params![name, slug_value],
    )?;
    let id = db.last_insert_rowid();
    db.execute(
        "INSERT INTO wp_term_taxonomy(term_id,taxonomy,description,parent) VALUES(?,?,?,?)",
        params![id, tax, description, parent],
    )?;
    Ok(id)
}
fn change(c: &Ctx, d: &Data, tax: &str, id: Option<i64>) -> Result<i64> {
    c.require(Role::Editor)?;
    for field in ["name", "description", "slug"] {
        if d.0.get(field).is_some_and(|v| !v.is_string()) {
            return Err(Fault::bad(format!("Expected string {field}.")));
        }
    }
    if d.0
        .get("meta")
        .is_some_and(|value| value.as_object().is_none_or(|m| !m.is_empty()))
    {
        return Err(Fault::bad("No writable term metadata is registered."));
    }
    let current = id.map(|id| get(c.db, tax, id)).transpose()?;
    let name = d
        .text("name", current.as_ref().map_or("", |x| &x.name))
        .trim();
    if name.len() > 200 || name.is_empty() {
        return Err(Fault::bad("Invalid name."));
    }
    let slug = slug(d.text("slug", current.as_ref().map_or(name, |x| &x.slug)));
    if slug.is_empty() {
        return Err(Fault::bad("Invalid slug."));
    }
    let description = d.text(
        "description",
        current.as_ref().map_or("", |x| &x.description),
    );
    let parent = d.number("parent", current.as_ref().map_or(0, |x| x.parent))?;
    if parent < 0 {
        return Err(Fault::bad("Expected a nonnegative parent."));
    }
    if parent != 0 && !c.registry.hierarchical(tax) {
        return Err(Fault::bad("A flat taxonomy cannot have parents."));
    }
    let mut next = parent;
    for _ in 0..64 {
        if next == 0 {
            break;
        }
        if Some(next) == id {
            return Err(Fault::bad("A term cannot be its own ancestor."));
        }
        next = get(c.db, tax, next)?.parent
    }
    if next != 0 {
        return Err(Fault::bad("Hierarchy too deep."));
    }
    if let Some(id) = id {
        if by_slug(c.db, tax, &slug)?.is_some_and(|other| other != id) {
            return Err(Fault::conflict("Term already exists."));
        }
        c.db.execute(
            "UPDATE wp_terms SET name=?,slug=? WHERE term_id=?",
            params![name, slug, id],
        )?;
        c.db.execute(
            "UPDATE wp_term_taxonomy SET description=?,parent=? WHERE term_id=?",
            params![description, parent, id],
        )?;
        Ok(id)
    } else {
        insert(c.db, tax, name, &slug, description, parent)
    }
}
pub fn route(c: &Ctx, r: &Http, tax: &str, rest: &[&str]) -> Result<Response> {
    if rest.len() > 1 {
        return Err(Fault::not_found());
    }
    let id = rest.first().map(|s| positive(s)).transpose()?;
    if r.read() {
        // Resolve the post's visibility, totals, page and parent embeds against
        // one SQLite read snapshot without reserving the site writer lock.
        let snapshot = c.db.unchecked_transaction()?;
        let response = collection::read(c, r, tax, id)?;
        snapshot.commit()?;
        return Ok(response);
    }
    c.require(Role::Editor)?;
    db::atomic(c.db, || {
        if r.is_delete() {
            let id = id.ok_or_else(Fault::not_found)?;
            let force = if r.q.has("force") {
                r.q.flag("force", false)?
            } else {
                r.body.flag("force", false)?
            };
            if !force {
                return Err(Fault::bad("Deleting terms requires force=true."));
            }
            let term = get(c.db, tax, id)?;
            let default = positive(&c.opt("default_category", "1")?)?;
            if tax == "category" && default == id {
                return Err(Fault::denied());
            }
            let previous = term.json(c);
            c.db.execute(
                "UPDATE wp_term_taxonomy SET parent=? WHERE parent=? AND taxonomy=?",
                params![term.parent, id, tax],
            )?;
            c.db.execute("DELETE FROM wp_terms WHERE term_id=?", [id])?;
            if tax == "category" {
                c.db.execute("INSERT INTO wp_term_relationships(object_id,term_taxonomy_id) SELECT ID,(SELECT term_taxonomy_id FROM wp_term_taxonomy WHERE term_id=?) FROM wp_posts p WHERE post_type='post' AND NOT EXISTS(SELECT 1 FROM wp_term_relationships r JOIN wp_term_taxonomy x USING(term_taxonomy_id) WHERE r.object_id=p.ID AND x.taxonomy='category')",[default])?;
            }
            return Ok(ok(r
                .q
                .project(json!({"deleted":true,"previous":previous}))?));
        }
        let saved = change(c, &r.body, tax, id)?;
        let item = r.q.project(get(c.db, tax, saved)?.json(c))?;
        Ok(if id.is_some() {
            ok(item)
        } else {
            created(item)
        })
    })
}
