use super::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const ITEM: &str = "_wpr_classic_item_v1";
const LIMIT: usize = 128;
const SITE_LIMIT: usize = 2048;
const DEPTH: usize = 12;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    menu: i64,
    parent: i64,
    kind: String,
    object: String,
    object_id: i64,
    url: String,
    target: String,
}
#[derive(Default)]
struct Item {
    id: i64,
    title: String,
    status: String,
    order: i64,
    rev: i64,
    dest: Target,
}

impl Item {
    fn attrs(&self) -> Value {
        let d = &self.dest;
        json!({"kind":d.kind.replace('_',"-"),"type":d.object,"id":d.object_id,"url":d.url,
            "label":self.title,"opensInNewTab":d.target=="_blank"})
    }
    fn value(&self, c: &Ctx, edit: bool) -> Result<Value> {
        let d = &self.dest;
        let resolved = menus::classic_destination(c, &self.attrs())?;
        let invalid = resolved.is_none();
        let (url, label) =
            resolved.unwrap_or_else(|| (String::new(), crate::data::esc(&self.title)));
        let mut title = json!({"rendered":label});
        if edit {
            title["raw"] = json!(self.title);
        }
        let mut links = item_links(c, "menu-items", self.id);
        links["https://api.w.org/term"] = json!([{"href":format!("{}/wp-json/wp/v2/menus/{}",c.base,d.menu),"taxonomy":"nav_menu"}]);
        if d.parent > 0 {
            links["up"] =
                json!([{"href":format!("{}/wp-json/wp/v2/menu-items/{}",c.base,d.parent)}]);
        }
        let label = match d.kind.as_str() {
            "custom" => "Custom Link",
            "post_type_archive" => "Post Type Archive",
            "taxonomy" => "Taxonomy",
            _ => "Post Type",
        };
        let mut result = json!({"id":self.id,"title":title,"url":url,"status":self.status,
            "menu_order":self.order,"parent":d.parent,"menus":d.menu,"type":d.kind,
            "type_label":label,"object":d.object,"object_id":if d.kind=="custom"{self.id}else{d.object_id},
            "target":d.target,"attr_title":"","description":"","classes":[],"xfn":[],"invalid":invalid,"meta":{},"_links":links});
        if edit {
            result["wpr_version"] = json!(self.rev);
        }
        Ok(result)
    }
}

// The internal target is authoritative. Standard _menu_item_* projections
// are written in the same transaction for a WXR round trip. A source WXR
// field alone cannot opt a legacy record into the live native menu path.
fn load(c: &Ctx, id: i64, menu: i64) -> Result<Vec<Item>> {
    let cap = if id != 0 {
        1
    } else if menu != 0 {
        LIMIT
    } else {
        SITE_LIMIT
    };
    let mut q = c.db.prepare(
        "SELECT p.ID,p.post_title,p.post_status,p.menu_order,p.version,t.term_id,m.meta_value
         FROM wp_posts p JOIN wp_postmeta m ON p.ID=m.post_id AND m.meta_key=?1
         JOIN wp_term_relationships r ON p.ID=r.object_id
         JOIN wp_term_taxonomy t USING(term_taxonomy_id)
         JOIN wp_termmeta a ON a.term_id=t.term_id AND a.meta_key=?2
         WHERE p.post_type='nav_menu_item' AND t.taxonomy='nav_menu'
           AND p.post_status IN ('publish','draft')
           AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)
           AND (?3=0 OR p.ID=?3) AND (?4=0 OR t.term_id=?4)
         ORDER BY p.menu_order,p.ID LIMIT ?5",
    )?;
    let mut rows = q.query(params![ITEM, MENU, id, menu, (cap + 1) as i64])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let dest: Target =
            serde_json::from_str(&row.get::<_, String>(6)?).map_err(Fault::internal)?;
        if dest.menu != row.get::<_, i64>(5)? || out.len() >= cap {
            return Err(Fault::conflict("A menu record needs review."));
        }
        out.push(Item {
            id: row.get(0)?,
            title: row.get(1)?,
            status: row.get(2)?,
            order: row.get(3)?,
            rev: row.get(4)?,
            dest,
        });
    }
    Ok(out)
}
fn one(c: &Ctx, id: i64) -> Result<Item> {
    load(c, id, 0)?.pop().ok_or_else(Fault::not_found)
}
pub(super) fn visible(c: &Ctx, id: i64) -> Result<bool> {
    let Some(item) = load(c, id, 0)?.pop() else {
        return Ok(false);
    };
    Ok(c.at_least(Role::Administrator)
        || item.status == "publish" && menus::classic_destination(c, &item.attrs())?.is_some())
}
pub(super) fn has_published(c: &Ctx, menu: i64) -> Result<bool> {
    Ok(load(c, 0, menu)?.iter().any(|i| i.status == "publish"))
}

fn validate_tree(items: &[Item]) -> Result<()> {
    let ids: HashMap<_, _> = items.iter().map(|i| (i.id, i)).collect();
    if ids.len() != items.len() || items.len() > LIMIT {
        return Err(Fault::conflict("Too many or duplicate menu items."));
    }
    for item in items {
        let mut parent = item.dest.parent;
        let mut depth = 1;
        while parent != 0 {
            if depth >= DEPTH || parent == item.id {
                return Err(Fault::bad("Menus must be acyclic, at most 12 levels deep."));
            }
            let existing = ids
                .get(&parent)
                .ok_or_else(|| Fault::bad("The parent must belong to the same menu."))?;
            if item.status == "publish" && existing.status != "publish" {
                return Err(Fault::conflict(
                    "Publish the parent first, or move or unpublish its children.",
                ));
            }
            parent = existing.dest.parent;
            depth += 1;
        }
    }
    Ok(())
}
pub(super) fn navigation(c: &Ctx, menu: i64) -> Result<Vec<Block>> {
    fn level(items: &[Item], parent: i64) -> Vec<Block> {
        items
            .iter()
            .filter(|i| i.status == "publish" && i.dest.parent == parent)
            .map(|i| {
                let inner = level(items, i.id);
                Block::Part {
                    kind: if inner.is_empty() {
                        "navigation-link"
                    } else {
                        "navigation-submenu"
                    }
                    .into(),
                    attrs: i.attrs(),
                    inner,
                }
            })
            .collect()
    }
    let items = load(c, 0, menu)?;
    validate_tree(&items)?;
    Ok(level(&items, 0))
}

pub(super) fn read(c: &Ctx, q: &Data, id: Option<i64>, edit: bool) -> Result<Response> {
    let admin = c.at_least(Role::Administrator);
    if let Some(id) = id {
        let item = one(c, id)?;
        if !admin && item.status != "publish" {
            return Err(Fault::not_found());
        }
        let response = item.value(c, edit)?;
        if !admin && response["invalid"] == true {
            return Err(Fault::not_found());
        }
        return Ok(ok(q.project(response)?));
    }
    let selected = q.ids("menus")?;
    let include = q.ids("include")?;
    let exclude = q.ids("exclude")?;
    let parents = q
        .list("parent")?
        .iter()
        .map(|n| {
            n.parse::<i64>()
                .ok()
                .filter(|id| *id >= 0)
                .ok_or_else(|| Fault::bad("Invalid parent."))
        })
        .collect::<Result<Vec<i64>>>()?;
    let mut statuses = q.list("status")?;
    if statuses.is_empty() {
        statuses.push("publish".into());
    }
    if statuses
        .iter()
        .any(|v| !matches!(v.as_str(), "publish" | "draft" | "any"))
    {
        return Err(Fault::bad("Use publish, draft or any."));
    }
    if !admin && statuses.iter().any(|s| s != "publish") {
        return Err(Fault::denied());
    }
    let search = q.text("search", "").to_lowercase();
    let mut records = load(c, 0, if selected.len() == 1 { selected[0] } else { 0 })?;
    records.retain(|i| {
        (selected.is_empty() || selected.contains(&i.dest.menu))
            && (include.is_empty() || include.contains(&i.id))
            && !exclude.contains(&i.id)
            && (parents.is_empty() || parents.contains(&i.dest.parent))
            && statuses.iter().any(|s| s == "any" || *s == i.status)
            && i.title.to_lowercase().contains(&search)
    });
    match q
        .only(
            "orderby",
            &["menu_order", "title", "id", "include"],
            "menu_order",
        )?
        .as_str()
    {
        "id" => records.sort_by_key(|i| i.id),
        "title" => records.sort_by_cached_key(|i| i.title.to_lowercase()),
        "include" => records.sort_by_key(|i| include.iter().position(|id| *id == i.id)),
        _ => {}
    }
    if q.only("order", &["asc", "desc"], "asc")? == "desc" {
        records.reverse();
    }
    let mut result = Vec::new();
    for item in records {
        let value = item.value(c, edit)?;
        if admin || value["invalid"] != true {
            result.push(value);
        }
    }
    collection(q, result)
}

fn title(d: &Data, prior: &str) -> Result<String> {
    let value = match d.0.get("title") {
        None => prior,
        Some(Value::String(v)) => v,
        Some(v) => v
            .get("raw")
            .and_then(Value::as_str)
            .ok_or_else(|| Fault::bad("Use a text title or title.raw."))?,
    };
    Ok(limited(value, 1024)?.to_owned())
}
fn target(c: &Ctx, d: &Data, item: &mut Item) -> Result<()> {
    let old = &item.dest;
    let menu = d.number("menus", old.menu)?;
    if menu <= 0 {
        return Err(Fault::bad("A classic menu id is required."));
    }
    if item.id != 0 && menu != old.menu {
        return Err(Fault::bad("Moving items between menus is not supported."));
    }
    version(c, menu)?;
    let kind = d.only(
        "type",
        &["custom", "post_type", "taxonomy", "post_type_archive"],
        if item.id == 0 { "custom" } else { &old.kind },
    )?;
    let retained = kind == old.kind;
    let parent = d.number("parent", old.parent)?;
    let target = d.only("target", &["", "_blank"], &old.target)?;
    let object_id = d.number("object_id", if retained { old.object_id } else { 0 })?;
    let object = string(d, "object", if retained { &old.object } else { "" }, 64)?;
    let url = string(d, "url", if retained { &old.url } else { "" }, 4096)?.to_owned();
    let mut dest = Target {
        menu,
        parent,
        target,
        kind,
        ..Default::default()
    };
    match dest.kind.as_str() {
        "custom" => {
            if item.title.is_empty()
                || !menus::custom(&url)
                || !matches!(object, "" | "custom")
                || (object_id != 0 && object_id != item.id)
            {
                return Err(Fault::bad(
                    "Custom items require a title and a plain local, fragment or HTTP(S) URL.",
                ));
            }
            dest.object = "custom".into();
            dest.url = url.clone();
        }
        "post_type" | "taxonomy" if object_id > 0 && !object.is_empty() => {
            dest.object = object.to_owned();
            dest.object_id = object_id;
        }
        "post_type_archive" if object_id == 0 && !object.is_empty() => {
            dest.object = object.to_owned()
        }
        _ => return Err(Fault::bad("Invalid menu item target.")),
    }
    item.dest = dest;
    let Some((resolved, _)) = menus::classic_destination(c, &item.attrs())? else {
        return Err(Fault::bad("Select a currently public menu target."));
    };
    if !url.is_empty() && resolved != url {
        return Err(Fault::bad("Entity links use their current URL."));
    }
    Ok(())
}

fn project(c: &Ctx, i: &Item) -> Result<()> {
    let d = &i.dest;
    for (key, value) in [
        (ITEM, serde_json::to_string(d).map_err(Fault::internal)?),
        ("_menu_item_type", d.kind.clone()),
        ("_menu_item_object", d.object.clone()),
        (
            "_menu_item_object_id",
            if d.kind == "custom" {
                i.id
            } else {
                d.object_id
            }
            .to_string(),
        ),
        ("_menu_item_menu_item_parent", d.parent.to_string()),
        ("_menu_item_url", d.url.clone()),
        ("_menu_item_target", d.target.clone()),
    ] {
        c.db.execute(
            "DELETE FROM wp_postmeta WHERE post_id=? AND meta_key=?",
            params![i.id, key],
        )?;
        c.db.execute(
            "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(?,?,?)",
            params![i.id, key, value],
        )?;
    }
    Ok(())
}
pub(super) fn write(c: &Ctx, d: &Data, id: Option<i64>) -> Result<Value> {
    validate(
        d,
        &[
            "menus",
            "parent",
            "title",
            "type",
            "object",
            "object_id",
            "target",
            "menu_order",
            "url",
            "status",
        ],
    )?;
    let mut item = if let Some(id) = id {
        let item = one(c, id)?;
        current(d, item.rev)?;
        item
    } else {
        Item::default()
    };
    item.title = title(d, &item.title)?;
    item.status = d.only(
        "status",
        &["draft", "publish"],
        if id.is_none() {
            "publish"
        } else {
            &item.status
        },
    )?;
    target(c, d, &mut item)?;
    let menu = item.dest.menu;
    let mut records = load(c, 0, menu)?;
    if id.is_none() {
        if records.len() >= LIMIT
            || c.db.query_row(
                "SELECT count(*)>=? FROM wp_postmeta WHERE meta_key=?",
                params![SITE_LIMIT as i64, ITEM],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(Fault::conflict("Menu item limit reached."));
        }
        item.order = records.last().map_or(1, |i| i.order.saturating_add(1));
    }
    item.order = d.number("menu_order", item.order)?;
    if !(0..=i32::MAX as i64).contains(&item.order) {
        return Err(Fault::bad("Invalid menu order."));
    }
    let record = if let Some(id) = id {
        if c.db.execute("UPDATE wp_posts SET post_title=?,post_status=?,menu_order=?,version=version+1,post_modified=CURRENT_TIMESTAMP
            WHERE ID=? AND post_type='nav_menu_item' AND version=?",
            params![item.title,item.status,item.order,id,item.rev])?!=1{return Err(Fault::conflict("Menu item changed."));}
        records.retain(|i| i.id != id);
        id
    } else {
        let unique = format!("menu-item-{}", &crate::auth::random()[..24]);
        c.db.execute(
            "INSERT INTO wp_posts(post_type,post_name,post_author,post_title,post_status,menu_order,comment_status,ping_status)
             VALUES('nav_menu_item',?,?,?,?,?,'closed','closed')",
            params![unique,c.actor()?.id,item.title,item.status,item.order])?;
        let id = c.db.last_insert_rowid();
        terms::assign(c.db, id, TAX, &[menu])?;
        item.id = id;
        id
    };
    project(c, &item)?;
    records.push(item);
    validate_tree(&records)?;
    bump(c, menu)?;
    one(c, record)?.value(c, true)
}

pub(super) fn remove(c: &Ctx, q: &Data, id: i64) -> Result<Value> {
    let item = one(c, id)?;
    current(q, item.rev)?;
    if load(c, 0, item.dest.menu)?
        .iter()
        .any(|i| i.dest.parent == id)
    {
        return Err(Fault::conflict("Remove or move child items first."));
    }
    let previous = item.value(c, true)?;
    if c.db.execute(
        "DELETE FROM wp_posts WHERE ID=? AND post_type='nav_menu_item'",
        [id],
    )? != 1
    {
        return Err(Fault::conflict("Menu item changed."));
    }
    bump(c, item.dest.menu)?;
    Ok(json!({"deleted":true,"previous":previous}))
}
