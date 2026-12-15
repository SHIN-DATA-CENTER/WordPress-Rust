//! Breadcrumbs in the singular content renderer, never unreviewed HTML from
//! page titles or styles embedded in the block's custom separator.
use super::{Ctx, Fault, Post, Renderer, Result, Value, esc, posts, term_lists::label, terms, yes};
use std::{collections::HashSet, fmt::Write};
struct Item {
    title: String,
    link: Option<String>,
}

fn page(c: &Ctx, id: i64) -> Result<Option<Post>> {
    match posts::link_preview(c.db, id) {
        Ok(p) if p.kind == "page" && p.status == "publish" && !p.protected => Ok(Some(p)),
        Ok(_) | Err(Fault(axum::http::StatusCode::NOT_FOUND, _, _)) => Ok(None),
        Err(e) => Err(e),
    }
}
fn title(c: &Ctx, p: &Post) -> String {
    if p.title.trim().is_empty() {
        if c.clock.japanese {
            "(タイトルなし)"
        } else {
            "(no title)"
        }
        .into()
    } else {
        p.title.clone()
    }
}
fn charge(left: &mut usize) -> Result<()> {
    *left = left
        .checked_sub(1)
        .ok_or_else(|| Fault::bad("Block work limit reached."))?;
    Ok(())
}
fn parents(c: &Ctx, p: &Post, left: &mut usize) -> Result<Vec<Item>> {
    let mut id = p.parent;
    let mut path = vec![];
    let mut seen = HashSet::from([p.id]);
    while id > 0 {
        if seen.len() > 64 || !seen.insert(id) {
            return Ok(vec![]);
        }
        charge(left)?;
        let Some(parent) = page(c, id)? else {
            return Ok(vec![]);
        };
        path.push(Item {
            title: title(c, &parent),
            link: Some(parent.link(c)?),
        });
        id = parent.parent;
    }
    path.reverse();
    Ok(path)
}
fn term_path(c: &Ctx, p: &Post, left: &mut usize) -> Result<Vec<Item>> {
    if p.id <= 0 {
        return Ok(vec![]);
    }
    let core = ["category", "post_tag"]
        .into_iter()
        .filter(|_| p.kind == "post");
    for tax in core.chain(c.registry.taxes(&p.kind)) {
        charge(left)?;
        let Some(mut id) = terms::relationships(c.db, p.id, tax)?.first().copied() else {
            continue;
        };
        let mut path = vec![];
        let mut seen = HashSet::new();
        while id > 0 {
            if seen.len() >= 64 || !seen.insert(id) {
                return Ok(vec![]);
            }
            charge(left)?;
            let term = match terms::get(c.db, tax, id) {
                Ok(t) => t,
                Err(Fault(axum::http::StatusCode::NOT_FOUND, _, _)) => return Ok(vec![]),
                Err(e) => return Err(e),
            };
            path.push(Item {
                link: Some(term.archive_link(c)),
                title: term.name,
            });
            if !c.registry.hierarchical(tax) {
                break;
            }
            id = term.parent;
        }
        path.reverse();
        return Ok(path);
    }
    Ok(vec![])
}
impl Renderer<'_, '_> {
    pub(super) fn breadcrumbs(&mut self, p: &Post, a: &Value) -> Result<String> {
        let c = self.c;
        if !c.registry.public(&p.kind) || !p.unlocked(c) || (p.id <= 0 && p.status != "draft") {
            return Ok(String::new());
        }
        let pages = c.opt("show_on_front", "posts")? == "page";
        let front = pages
            && p.kind == "page"
            && p.id > 0
            && c.opt("page_on_front", "0")? == p.id.to_string();
        if front && !yes(&a["showOnHomePage"]) {
            return Ok(String::new());
        }
        let ja = c.clock.japanese;
        let mut items = vec![];
        if a.get("showHomeItem").is_none_or(yes) {
            items.push(Item {
                title: if ja { "ホーム" } else { "Home" }.into(),
                link: (!front).then(|| format!("{}/", c.base)),
            });
        }
        if !front {
            if p.kind == "post" && pages {
                let id = c.opt("page_for_posts", "0")?.parse().unwrap_or(0);
                if id > 0
                    && let Some(parent) = page(c, id)?
                {
                    let url = parent.link(c)?;
                    if url.trim_end_matches('/') != c.base {
                        items.push(Item {
                            title: title(c, &parent),
                            link: Some(url),
                        });
                    }
                }
            } else if let Some(name) = c.registry.types.get(&p.kind) {
                items.push(Item {
                    title: name.clone(),
                    link: Some(format!("{}/{}/", c.base, p.kind)),
                });
            }
            let use_terms = p.kind != "page"
                || yes(&a["prefersTaxonomy"]) && c.registry.taxes(&p.kind).next().is_some();
            let trail = if use_terms {
                term_path(c, p, &mut self.operations)?
            } else {
                parents(c, p, &mut self.operations)?
            };
            items.extend(trail);
            items.push(Item {
                title: title(c, p),
                link: None,
            });
        }
        if a.get("showCurrentItem").is_some_and(|v| !yes(v)) {
            items.pop();
        }
        if items.is_empty() {
            return Ok(String::new());
        }
        let sep = label(
            &a["separator"]
                .as_str()
                .unwrap_or("/")
                .chars()
                .take(32)
                .collect::<String>(),
        );
        let description = if ja {
            "パンくずリスト"
        } else {
            "Breadcrumbs"
        };
        let mut out =
            format!(r#"<nav class="wp-block-breadcrumbs" aria-label="{description}"><ol>"#);
        for (i, item) in items.into_iter().enumerate() {
            out.push_str("<li>");
            if i > 0 && !sep.is_empty() {
                write!(
                    out,
                    r#"<span class="wpr-separator" aria-hidden="true">{sep}</span>"#
                )
                .unwrap();
            }
            let text = label(&item.title);
            if let Some(url) = item.link {
                write!(out, r#"<a href="{}">{text}</a>"#, esc(&url)).unwrap();
            } else {
                write!(out, r#"<span aria-current="page">{text}</span>"#).unwrap();
            }
            out.push_str("</li>");
        }
        out.push_str("</ol></nav>");
        Ok(out)
    }
}
