//! Native classic menus, separate from block navigation posts and from
//! imported review-only records. Only locally created, explicitly marked
//! terms and items belong to this API.
mod items;
mod schema;

use crate::{
    auth::Role,
    blocks::{Block, menus},
    data::{Data, positive, slug},
    db,
    error::{Fault, Result},
    terms::{self, Term},
    web::{Ctx, Http, collection, created, ok},
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

const MENU: &str = "_wpr_classic_menu_v1";
const PRIMARY: &str = "_wpr_classic_primary_v1";
const TAX: &str = "nav_menu";
const MAX_MENUS: i64 = 64;
pub(crate) const ROUTES: [&str; 3] = ["menus", "menu-items", "menu-locations"];

// Existing native post types or taxonomies must survive a server upgrade.
// Disable the entire related route family, even for an inactive extension.
pub(crate) fn available(c: &Ctx) -> bool {
    ROUTES.iter().all(|name| !c.registry.reserved(name))
}

pub(crate) fn assigned(c: &Ctx) -> Result<i64> {
    Ok(c.opt(PRIMARY, "0")?.parse().unwrap_or(0))
}
pub(crate) fn select_blocks(c: &Ctx) -> Result<()> {
    let previous = assigned(c)?;
    if previous > 0 {
        db::set(c.db, PRIMARY, "0")?;
        bump(c, previous)?;
    }
    Ok(())
}

pub(crate) fn select(c: &Ctx, id: i64) -> Result<()> {
    if id < 0 {
        return Err(Fault::bad("Choose a classic menu or 0."));
    }
    let previous = assigned(c)?;
    if id > 0 {
        version(c, id)?;
        db::set(c.db, "primary_navigation", "0")?;
    }
    if previous != id {
        select_blocks(c)?;
        if id > 0 {
            db::set(c.db, PRIMARY, &id.to_string())?;
            bump(c, id)?;
        }
    }
    Ok(())
}
fn version(c: &Ctx, id: i64) -> Result<i64> {
    let value:Option<i64>=c.db.query_row(
        "SELECT CAST(min(meta_value) AS INTEGER) FROM wp_termmeta m JOIN wp_term_taxonomy t USING(term_id)
        WHERE t.taxonomy='nav_menu' AND m.term_id=? AND m.meta_key=? HAVING count(*)=1",
        params![id,MENU],|r|r.get(0)).optional()?;
    value.filter(|v| *v > 0).ok_or_else(Fault::not_found)
}
fn bump(c: &Ctx, id: i64) -> Result<()> {
    c.db.execute("UPDATE wp_termmeta SET meta_value=CAST(meta_value AS INTEGER)+1 WHERE term_id=? AND meta_key=?",params![id,MENU])?;
    Ok(())
}
fn current(d: &Data, actual: i64) -> Result<()> {
    if d.number("wpr_version", actual)? != actual {
        return Err(Fault::conflict(
            "The menu changed. Read the latest version before saving.",
        ));
    }
    Ok(())
}

fn limited(value: &str, max: usize) -> Result<&str> {
    let v = value.trim();
    if v.len() > max || v.chars().any(char::is_control) {
        return Err(Fault::bad("Expected short plain text."));
    }
    Ok(v)
}
fn string<'a>(d: &'a Data, key: &str, default: &'a str, max: usize) -> Result<&'a str> {
    match d.0.get(key) {
        Some(Value::String(v)) => limited(v, max),
        None => Ok(default),
        _ => Err(Fault::bad(format!("Expected text for {key}."))),
    }
}
fn validate(d: &Data, keys: &[&str]) -> Result<()> {
    for (key, value) in &d.0 {
        if matches!(
            key.as_str(),
            "type" | "status" | "target" | "object" | "url" | "name" | "slug"
        ) && !value.is_string()
        {
            return Err(Fault::bad("Invalid menu field type."));
        }
        if keys.contains(&key.as_str())
            || matches!(
                key.as_str(),
                "context" | "_wpnonce" | "_fields" | "wpr_version"
            )
        {
            continue;
        }
        if matches!(
            key.as_str(),
            "meta" | "classes" | "xfn" | "attr_title" | "description"
        ) && (value.as_object().is_some_and(|m| m.is_empty())
            || value.as_array().is_some_and(|a| a.is_empty())
            || value.as_str() == Some(""))
        {
            continue;
        }
        return Err(Fault::bad("Unsupported menu field."));
    }
    Ok(())
}
fn item_links(c: &Ctx, ep: &str, id: i64) -> Value {
    let base = format!("{}/wp-json/wp/v2/{ep}", c.base);
    json!({"self":[{"href":format!("{base}/{id}")}],"collection":[{"href":base}]})
}
fn menu_value(c: &Ctx, menu: &Term, edit: bool) -> Result<Value> {
    let id = menu.id;
    let rev = version(c, id)?;
    let mut links = item_links(c, "menus", id);
    links["https://api.w.org/menu-item"] =
        json!([{"href":format!("{}/wp-json/wp/v2/menu-items?menus={id}",c.base)}]);
    let mut result = json!({"id":id,"name":menu.name,"description":menu.description,"slug":menu.slug,
        "locations":if assigned(c)?==id{vec!["primary"]}else{vec![]},"auto_add":false,"meta":{},"_links":links});
    if edit {
        result["wpr_version"] = json!(rev);
    }
    Ok(result)
}
fn location(c: &Ctx) -> Result<Value> {
    let id = assigned(c)?;
    let base = format!("{}/wp-json/wp/v2", c.base);
    let mut links = json!({"self":[{"href":format!("{base}/menu-locations/primary")}],"collection":[{"href":format!("{base}/menu-locations")}]});
    if id > 0 {
        version(c, id)?;
        links["https://api.w.org/menu"] = json!([{"href":format!("{base}/menus/{id}")}]);
    }
    Ok(json!({"name":"primary","description":"Primary menu","menu":id,"_links":links}))
}
fn read_menus(c: &Ctx, q: &Data, id: Option<i64>, edit: bool) -> Result<Response> {
    if let Some(id) = id {
        return Ok(ok(q.project(menu_value(
            c,
            &terms::get(c.db, TAX, id)?,
            edit,
        )?)?));
    }
    let mut stmt = c.db.prepare(
        "SELECT DISTINCT t.term_id FROM wp_term_taxonomy t JOIN wp_termmeta m USING(term_id)
        WHERE t.taxonomy='nav_menu' AND m.meta_key=? ORDER BY t.term_id LIMIT ?",
    )?;
    let ids = stmt
        .query_map(params![MENU, MAX_MENUS + 1], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if ids.len() > MAX_MENUS as usize {
        return Err(Fault::conflict("Too many native menus."));
    }
    let include = q.ids("include")?;
    let exclude = q.ids("exclude")?;
    let slugs = q.list("slug")?;
    let search = q.text("search", "").to_lowercase();
    let hide = q.flag("hide_empty", false)?;
    let mut records = Vec::new();
    for id in ids {
        if !include.is_empty() && !include.contains(&id) || exclude.contains(&id) {
            continue;
        }
        let t = terms::get(c.db, TAX, id)?;
        if !slugs.is_empty() && !slugs.contains(&t.slug)
            || !t.name.to_lowercase().contains(&search)
            || hide && !items::has_published(c, id)?
        {
            continue;
        }
        records.push(t);
    }
    match q
        .only("orderby", &["id", "name", "slug", "include"], "name")?
        .as_str()
    {
        "name" => records.sort_by_cached_key(|t| t.name.to_lowercase()),
        "slug" => records.sort_by_key(|t| t.slug.clone()),
        "include" => records.sort_by_key(|t| include.iter().position(|id| *id == t.id)),
        _ => {}
    }
    if q.only("order", &["asc", "desc"], "asc")? == "desc" {
        records.reverse();
    }
    collection(
        q,
        records
            .iter()
            .map(|t| menu_value(c, t, edit))
            .collect::<Result<_>>()?,
    )
}

fn change_menu(c: &Ctx, d: &Data, id: Option<i64>) -> Result<Value> {
    validate(d, &["name", "slug", "description", "auto_add", "locations"])?;
    if d.flag("auto_add", false)? {
        return Err(Fault::bad("Automatic page insertion is not supported."));
    }
    let prior = if let Some(id) = id {
        current(d, version(c, id)?)?;
        Some(terms::get(c.db, TAX, id)?)
    } else {
        None
    };
    let name = string(
        d,
        "name",
        prior.as_ref().map_or("", |t| t.name.as_str()),
        200,
    )?;
    if name.is_empty() {
        return Err(Fault::bad("A menu name is required."));
    }
    let value = slug(string(
        d,
        "slug",
        prior.as_ref().map_or(name, |t| t.slug.as_str()),
        240,
    )?);
    if value.is_empty() {
        return Err(Fault::bad("A menu slug is required."));
    }
    let description = string(
        d,
        "description",
        prior.as_ref().map_or("", |t| t.description.as_str()),
        2048,
    )?;
    let id = if let Some(id) = id {
        if terms::by_slug(c.db, TAX, &value)?.is_some_and(|existing| existing != id) {
            return Err(Fault::conflict("Menu slug is in use."));
        }
        c.db.execute(
            "UPDATE wp_terms SET name=?,slug=? WHERE term_id=?",
            params![name, value, id],
        )?;
        c.db.execute(
            "UPDATE wp_term_taxonomy SET description=? WHERE term_id=? AND taxonomy='nav_menu'",
            params![description, id],
        )?;
        bump(c, id)?;
        id
    } else {
        let full: bool = c.db.query_row(
            "SELECT count(*)>=? FROM wp_termmeta WHERE meta_key=?",
            params![MAX_MENUS, MENU],
            |r| r.get(0),
        )?;
        if full {
            return Err(Fault::conflict(
                "Remove an unused menu before creating another.",
            ));
        }
        let id = terms::insert(c.db, TAX, name, &value, description, 0)?;
        c.db.execute(
            "INSERT INTO wp_termmeta(term_id,meta_key,meta_value) VALUES(?,?,'1')",
            params![id, MENU],
        )?;
        id
    };
    if d.has("locations") {
        let old = assigned(c)?;
        match d.list("locations")?.as_slice() {
            [] if old == id => db::set(c.db, PRIMARY, "0")?,
            [] => {}
            [slot] if slot == "primary" => {
                if old > 0 && old != id {
                    bump(c, old)?;
                }
                db::set(c.db, "primary_navigation", "0")?;
                db::set(c.db, PRIMARY, &id.to_string())?;
            }
            _ => return Err(Fault::bad("Only the primary menu location is supported.")),
        }
    }
    menu_value(c, &terms::get(c.db, TAX, id)?, true)
}

fn remove_menu(c: &Ctx, q: &Data, id: i64) -> Result<Value> {
    current(q, version(c, id)?)?;
    let prior = menu_value(c, &terms::get(c.db, TAX, id)?, true)?;
    if c.db.query_row("SELECT EXISTS(SELECT 1 FROM wp_term_relationships r JOIN wp_term_taxonomy t USING(term_taxonomy_id)
        WHERE t.term_id=?)",[id],|r|r.get::<_,bool>(0))?{
        return Err(Fault::conflict("Remove the menu items first. Imported records are never removed here."));
    }
    if assigned(c)? == id {
        db::set(c.db, PRIMARY, "0")?;
    }
    c.db.execute("DELETE FROM wp_terms WHERE term_id=?", [id])?;
    Ok(json!({"deleted":true,"previous":prior}))
}

pub(crate) fn register(c: &Ctx, ep: &str, help: bool, routes: &mut Value) {
    let path = format!("/wp/v2/{ep}");
    let capture = if ep == "menu-locations" {
        "(?P<location>[a-zA-Z0-9_-]+)"
    } else {
        r"(?P<id>[\d]+)"
    };
    routes[&path] = schema::descriptor(c, ep, false, help);
    routes[format!("{path}/{capture}")] = schema::descriptor(c, ep, true, help);
}

fn read(c: &Ctx, r: &Http, ep: &str, id: Option<i64>) -> Result<Response> {
    let context = r.q.only("context", &["view", "edit", "embed"], "view")?;
    let edit = context == "edit";
    c.require(if ep == "menu-locations" || edit {
        Role::Administrator
    } else {
        Role::Contributor
    })?;
    match ep {
        "menus" => read_menus(c, &r.q, id, edit),
        "menu-items" => items::read(c, &r.q, id, edit),
        "menu-locations" => {
            let value = location(c)?;
            Ok(ok(if id.is_some() {
                r.q.project(value)?
            } else {
                json!({"primary":r.q.project(value)?})
            }))
        }
        _ => Err(Fault::not_found()),
    }
}

pub(crate) fn route(c: &Ctx, r: &Http, ep: &str, parts: &[&str]) -> Result<Response> {
    let options = r.method == Method::OPTIONS;
    let id = match parts {
        [] => None,
        ["primary"] if ep == "menu-locations" => Some(1),
        [key] if ep != "menu-locations" && positive(key).is_ok() => Some(positive(key)?),
        _ if options => return Ok(ok(json!([]))),
        _ => return Err(Fault::not_found()),
    };
    let item = id.is_some();
    let mut response = if options {
        ok(r.q.project(schema::descriptor(c, ep, item, true))?)
    } else if r.read() {
        read(c, r, ep, id)?
    } else {
        if ep == "menu-locations" || !schema::methods(ep, item).contains(&r.method.as_str()) {
            return Err(Fault::not_found());
        }
        c.require(Role::Administrator)?;
        let result = db::atomic(c.db, || {
            if r.is_delete() {
                let id = id.ok_or_else(Fault::not_found)?;
                if !r.q.flag("force", false)? {
                    return Err(Fault::bad("Permanent menu removal requires force=true."));
                }
                if ep == "menus" {
                    remove_menu(c, &r.q, id)
                } else {
                    items::remove(c, &r.q, id)
                }
            } else if ep == "menus" {
                change_menu(c, &r.body, id)
            } else {
                items::write(c, &r.body, id)
            }
        })?;
        let result = r.q.project(result)?;
        if id.is_none() {
            created(result)
        } else {
            ok(result)
        }
    };
    let exists = match id {
        _ if !c.at_least(Role::Contributor) => false,
        Some(id) if ep == "menu-items" => items::visible(c, id)?,
        Some(id) if ep == "menus" => match version(c, id) {
            Ok(_) => true,
            Err(e) if e.0 == axum::http::StatusCode::NOT_FOUND => false,
            Err(e) => return Err(e),
        },
        _ => true,
    };
    let allowed = if c.at_least(Role::Administrator) {
        Some(schema::methods(ep, item).join(", "))
    } else if ep != "menu-locations"
        && c.at_least(Role::Contributor)
        && r.q.text("context", "view") != "edit"
    {
        Some("GET".to_owned())
    } else {
        None
    };
    if exists && let Some(methods) = allowed {
        response.headers_mut().insert(
            header::ALLOW,
            HeaderValue::from_str(&methods).map_err(Fault::internal)?,
        );
    }
    Ok(response)
}

pub(crate) fn header(c: &Ctx) -> Result<Option<String>> {
    if !available(c) {
        return Ok(None);
    }
    let id = assigned(c)?;
    if id == 0 {
        return Ok(None);
    }
    match version(c, id) {
        Ok(_) => (),
        Err(e) if e.0 == axum::http::StatusCode::NOT_FOUND => return Ok(None),
        Err(e) => return Err(e),
    }
    let tree = items::navigation(c, id)?;
    menus::classic_header(c, &tree)
}
