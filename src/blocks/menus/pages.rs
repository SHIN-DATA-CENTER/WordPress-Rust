//! Native page-list traversal for standalone content and menu subtrees.
//! Only publicly reachable, unprotected branches are eligible.
use super::{Ctx, Destination, MAX_LEVEL, Menu, Post, Result, Value, literal, number, published};
use std::collections::{HashMap, HashSet};
const MAX_PAGES: usize = 100;
type Groups = HashMap<i64, Vec<Post>>;

fn parent_id(c: &Ctx, a: &Value) -> Result<Option<i64>> {
    let parent = a.get("parentPageID").map_or(0, |v| number(v, -1));
    let mut id = parent;
    let mut seen = HashSet::new();
    while id != 0 {
        if id < 0 || !seen.insert(id) || seen.len() >= 64 - MAX_LEVEL {
            return Ok(None);
        }
        let Some(page) = published(c, id)? else {
            return Ok(None);
        };
        if page.kind != "page" {
            return Ok(None);
        }
        id = page.parent;
    }
    Ok(Some(parent))
}

// Project only link data and expand one level per query. Filtering before
// expansion means excluded parents do not promote their children.
fn load(c: &Ctx, parent: i64) -> Result<Groups> {
    let mut remaining = MAX_PAGES;
    let mut groups = Groups::new();
    let mut ids = vec![parent];
    for _ in 0..MAX_LEVEL {
        if ids.is_empty() || remaining == 0 {
            break;
        }
        let placeholders = vec!["?"; ids.len()].join(",");
        let mut stmt = c.db.prepare(&format!(
            "SELECT ID,post_parent,post_title,post_name FROM wp_posts
             WHERE post_type='page' AND post_status='publish' AND post_parent IN ({placeholders})
             AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=wp_posts.ID)
             ORDER BY menu_order,post_title COLLATE NOCASE,ID LIMIT {remaining}"
        ))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(ids.iter()))?;
        let mut children = Vec::new();
        while let Some(row) = rows.next()? {
            let p = Post {
                id: row.get(0)?,
                parent: row.get(1)?,
                title: row.get(2)?,
                slug: row.get(3)?,
                kind: "page".into(),
                status: "publish".into(),
                ..Post::default()
            };
            children.push(p.id);
            groups.entry(p.parent).or_default().push(p);
            remaining -= 1;
        }
        ids = children;
    }
    Ok(groups)
}

impl Menu<'_, '_> {
    fn children(&mut self, groups: &Groups, parent: i64, current: i64) -> Result<()> {
        if let Some(pages) = groups.get(&parent) {
            for page in pages {
                self.spend(1)?;
                let text = if page.title.trim().is_empty() {
                    if self.ja {
                        "（無題）"
                    } else {
                        "(no title)"
                    }
                } else {
                    &page.title
                };
                let dest = Destination {
                    href: Some(page.link(self.c)?),
                    label: literal(text),
                    new_tab: false,
                };
                self.render_item(
                    &dest,
                    groups.contains_key(&page.id),
                    Some(page.id == current),
                    |menu| menu.children(groups, page.id, current),
                )?;
            }
        }
        Ok(())
    }
    pub(super) fn pages(&mut self, attrs: &Value, current: i64) -> Result<()> {
        if let Some(parent) = parent_id(self.c, attrs)? {
            self.children(&load(self.c, parent)?, parent, current)?;
        }
        self.spend(0)
    }
}

pub(in crate::blocks) fn render(
    c: &Ctx,
    attrs: &Value,
    current: i64,
    work: &mut usize,
) -> Result<String> {
    let mut menu = Menu {
        c,
        out: String::new(),
        ja: c.clock.japanese,
        always: true,
        work,
        links: 0,
        overrides: &super::super::bindings::Overrides::default(),
    };
    menu.pages(attrs, current)?;
    if menu.out.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        r#"<ul class="wp-block-page-list">{}</ul>"#,
        menu.out
    ))
}
