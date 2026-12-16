//! Durable, bounded data for the one native block widget area. The inactive
//! tray is administrative data and cannot be rendered into the public page.
use super::{ACTIVE, INACTIVE, number};
use crate::{
    blocks::{self, Block},
    db,
    error::{Fault, Result},
    posts::Post,
    web::Ctx,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const KEY: &str = "_wpr_block_widgets_v1";
const MAX_WIDGETS: usize = 24;
const MAX_ID: i64 = 9_007_199_254_740_991;

#[derive(Default, PartialEq, Eq, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Store {
    pub(super) version: i64,
    serial: i64,
    data: BTreeMap<i64, String>,
    active: Vec<i64>,
    inactive: Vec<i64>,
}

fn corrupt() -> Fault {
    Fault::conflict("Check the saved widget areas before editing.")
}
fn order_error() -> Fault {
    Fault::bad("Use a distinct list of known widget IDs.")
}
fn validate_nodes(body: &[Block], budget: &mut usize) -> Result<()> {
    for node in body {
        let Block::Part { kind, attrs, inner } = node else {
            continue;
        };
        *budget = budget
            .checked_sub(1)
            .ok_or_else(|| Fault::bad("Too many widget blocks."))?;
        if !matches!(
            kind.as_str(),
            "group"
                | "columns"
                | "column"
                | "paragraph"
                | "heading"
                | "list"
                | "list-item"
                | "separator"
                | "spacer"
                | "image"
                | "buttons"
                | "button"
                | "quote"
                | "details"
                | "preformatted"
                | "table"
                | "code"
                | "site-title"
                | "site-logo"
                | "site-tagline"
                | "search"
                | "loginout"
                | "latest-posts"
                | "latest-comments"
                | "page-list"
                | "tag-cloud"
                | "categories"
                | "archives"
                | "calendar"
        ) || !attrs["metadata"]["bindings"].is_null()
        {
            return Err(Fault::bad(
                "Only supported standalone sidebar blocks without bindings can be used.",
            ));
        }
        validate_nodes(inner, budget)?;
    }
    Ok(())
}
fn validate_content(body: &str, budget: &mut usize) -> Result<()> {
    if body.trim().is_empty()
        || body.len() > 32 * 1024
        || body.contains('\0')
        || body.contains("<?")
    {
        return Err(Fault::bad(
            "Expected nonempty native block source up to 32 KiB.",
        ));
    }
    validate_nodes(&blocks::tree(body)?, budget)
}
impl Store {
    pub(super) fn load(c: &Ctx) -> Result<Self> {
        let data = c.opt(KEY, "")?;
        if data.is_empty() {
            return Ok(Self::default());
        }
        if data.len() > 512 * 1024 {
            return Err(corrupt());
        }
        let state: Self = serde_json::from_str(&data).map_err(|_| corrupt())?;
        state.check().map_err(|_| corrupt())?;
        Ok(state)
    }
    fn check(&self) -> Result<()> {
        let members = self
            .active
            .iter()
            .chain(&self.inactive)
            .copied()
            .collect::<BTreeSet<_>>();
        if !(0..=MAX_ID).contains(&self.version)
            || !(0..=MAX_ID).contains(&self.serial)
            || self.active.len() + self.inactive.len() != self.data.len()
            || !members.into_iter().eq(self.data.keys().copied())
            || self.data.keys().any(|id| *id < 1 || *id > self.serial)
        {
            return Err(corrupt());
        }
        if self.data.len() > MAX_WIDGETS
            || self.data.values().map(String::len).sum::<usize>() > 64 * 1024
        {
            return Err(Fault::bad(
                "Keep at most 24 widgets and 64 KiB of source across both areas.",
            ));
        }
        let mut budget = 96;
        for raw in self.data.values() {
            validate_content(raw, &mut budget)?
        }
        Ok(())
    }
    pub(super) fn persist(&mut self, c: &Ctx, old: &Self) -> Result<()> {
        if self != old {
            self.version += 1;
            self.check()?;
            let raw = serde_json::to_string(self).map_err(Fault::internal)?;
            db::set(c.db, KEY, &raw)?;
        }
        Ok(())
    }
    pub(super) fn ids(&self, area: &str) -> &[i64] {
        if area == ACTIVE {
            &self.active
        } else {
            &self.inactive
        }
    }
    fn destination(&mut self, area: &str) -> &mut Vec<i64> {
        if area == ACTIVE {
            &mut self.active
        } else {
            &mut self.inactive
        }
    }
    fn remove(&mut self, id: i64) {
        self.active.retain(|x| *x != id);
        self.inactive.retain(|x| *x != id);
    }
    pub(super) fn add(&mut self, area: &str, body: &str) -> Result<i64> {
        self.serial += 1;
        let id = self.serial;
        if id > MAX_ID {
            return Err(corrupt());
        }
        self.data.insert(id, body.into());
        self.destination(area).push(id);
        Ok(id)
    }
    pub(super) fn edit(&mut self, id: i64, area: Option<&str>, body: Option<&str>) -> Result<()> {
        let raw = self.data.get_mut(&id).ok_or_else(Fault::not_found)?;
        if let Some(content) = body {
            *raw = content.to_owned()
        }
        if let Some(dest) = area
            && !self.ids(dest).contains(&id)
        {
            self.remove(id);
            self.destination(dest).push(id);
        }
        Ok(())
    }
    pub(super) fn delete(&mut self, id: i64) -> Result<()> {
        self.data.remove(&id).ok_or_else(Fault::not_found)?;
        self.remove(id);
        Ok(())
    }
    pub(super) fn reorder(&mut self, area: &str, widgets: &Value) -> Result<()> {
        let list = widgets
            .as_array()
            .filter(|items| items.len() <= MAX_WIDGETS)
            .ok_or_else(order_error)?;
        let mut order = Vec::new();
        for item in list {
            let id = item.as_str().and_then(number).ok_or_else(order_error)?;
            if !self.data.contains_key(&id) || order.contains(&id) {
                return Err(order_error());
            }
            order.push(id)
        }
        if area == ACTIVE {
            self.inactive.retain(|id| !order.contains(id));
            self.inactive
                .extend(self.active.iter().filter(|id| !order.contains(*id)));
            self.active = order;
        } else {
            // Omitting a widget here must never publish it or orphan its data.
            if self.inactive.iter().any(|id| !order.contains(id)) {
                return Err(Fault::bad(
                    "Keep all inactive widgets in this list. Move or delete a widget explicitly.",
                ));
            }
            self.active.retain(|id| !order.contains(id));
            self.inactive = order;
        }
        Ok(())
    }
    fn render(&self, c: &Ctx, id: i64) -> Result<String> {
        if !self.active.contains(&id) {
            return Ok(String::new());
        }
        let post = Post {
            kind: "wp_block".into(),
            status: "publish".into(),
            content: self.data.get(&id).ok_or_else(Fault::not_found)?.clone(),
            ..Post::default()
        };
        let html = blocks::content(&c.anonymous(), &post)?;
        if html.trim().is_empty() {
            return Ok(String::new());
        }
        Ok(format!(
            r#"<section id="block-{id}" class="widget widget_block">{html}</section>"#
        ))
    }
    pub(super) fn detail(&self, c: &Ctx, id: i64, edit: bool) -> Result<Value> {
        let raw = self.data.get(&id).ok_or_else(Fault::not_found)?;
        let sidebar = if self.active.contains(&id) {
            ACTIVE
        } else {
            INACTIVE
        };
        let key = format!("block-{id}");
        let base = format!("{}/wp-json/wp/v2", c.base);
        let mut item = json!({"id":key,"id_base":"block","sidebar":sidebar,"rendered":self.render(c,id)?,"wpr_version":self.version,
            "_links":{"self":[{"href":format!("{base}/widgets/{key}")}],"collection":[{"href":format!("{base}/widgets")}],
            "about":[{"href":format!("{base}/widget-types/block")}],"wp:sidebar":[{"href":format!("{base}/sidebars/{sidebar}")}]}});
        if edit {
            item["instance"] = json!({"raw":{"content":raw}});
            item["rendered_form"] = Value::Null;
        }
        Ok(item)
    }
    pub(super) fn area(&self, c: &Ctx, id: &str) -> Value {
        let active = id == ACTIVE;
        let base = format!("{}/wp-json/wp/v2", c.base);
        json!({"id":id,"name":if active{"Sidebar"}else{"Inactive Widgets"},"description":if active{"Block widgets after the optional sidebar pattern."}else{"Not displayed on the site."},
            "class":"","before_widget":"<section id=\"%1$s\" class=\"widget %2$s\">","after_widget":"</section>","before_title":"<h2>","after_title":"</h2>",
            "status":if active{"active"}else{"inactive"},"widgets":self.ids(id).iter().map(|id|format!("block-{id}")).collect::<Vec<_>>(),"wpr_version":self.version,
            "_links":{"self":[{"href":format!("{base}/sidebars/{id}")}],"collection":[{"href":format!("{base}/sidebars")}],"wp:widget":[{"href":format!("{base}/widgets?sidebar={id}")}]}})
    }
    pub(super) fn content(c: &Ctx) -> Result<String> {
        let state = Self::load(c)?;
        let mut html = String::new();
        for id in &state.active {
            html.push_str(&state.render(c, *id)?);
        }
        Ok(html)
    }
}
