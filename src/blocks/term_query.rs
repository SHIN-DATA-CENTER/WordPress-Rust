//! Independent term contexts for article and pattern content. A Terms Query
//! iterates terms without changing the surrounding article/Query Loop row.
use super::{
    Block, Ctx, Data, Fault, Post, Renderer, Result, Value, esc, number, query_loop,
    term_lists::label, terms, yes,
};
use crate::terms::Term;

#[derive(Default)]
pub(super) struct Scope {
    terms: Vec<Term>,
    current: Option<usize>,
}
fn load(c: &Ctx, query: &Value) -> Result<Option<Scope>> {
    // On regular posts/pages there is no taxonomy archive to inherit.
    if !query.is_object() && !query.is_null() {
        return Ok(None);
    }
    let tax = match query.get("taxonomy") {
        None => "category",
        Some(v) => v.as_str().unwrap_or(""),
    };
    if !matches!(tax, "category" | "post_tag") && !c.registry.taxonomies.contains_key(tax) {
        return Ok(None);
    }
    let mut q = Data::default();
    let n = number(&query["perPage"], 10);
    q.set("per_page", if n <= 0 { 100 } else { n.min(100) });
    q.set("hide_empty", query.get("hideEmpty").is_none_or(yes));
    let include = match query.get("include") {
        None => &[][..],
        Some(Value::Array(items)) if items.len() <= 100 => items.as_slice(),
        _ => return Ok(None),
    };
    if include.is_empty() {
        let key = match query["orderBy"].as_str().unwrap_or("name") {
            "id" | "term_id" => "id",
            value @ ("name" | "slug" | "count" | "description" | "term_group") => value,
            _ => return Ok(None),
        };
        q.set("orderby", key);
        let direction = query["order"]
            .as_str()
            .unwrap_or("asc")
            .to_ascii_lowercase();
        if !matches!(direction.as_str(), "asc" | "desc") {
            return Ok(None);
        }
        q.set("order", direction);
        if !yes(&query["showNested"]) && c.registry.hierarchical(tax) {
            q.set("parent", 0);
        }
    } else {
        let ids = include
            .iter()
            .map(|raw| number(raw, 0))
            .filter(|id| *id > 0)
            .collect::<Vec<_>>();
        // An unresolved imported list contains zeroes. It must never become
        // the default all-terms query, including after an ID collision.
        if ids.is_empty() {
            return Ok(None);
        }
        q.set("include", Value::from(ids));
        q.set("orderby", "include");
        q.set("order", "asc");
    }
    let terms = terms::listing(c, tax, &q)?.1;
    Ok((!terms.is_empty()).then_some(Scope {
        terms,
        current: None,
    }))
}
impl Renderer<'_, '_> {
    pub(super) fn terms_query(
        &mut self,
        attrs: &Value,
        inner: &[Block],
        post: &Post,
        rows: Option<&query_loop::Loop>,
        depth: usize,
    ) -> Result<()> {
        if self.term_scope.is_some() {
            return Ok(());
        }
        self.term_scope = load(self.c, &attrs["termQuery"])?;
        if self.term_scope.is_none() {
            return Ok(());
        }
        let result = self.render(inner, post, rows, depth);
        self.term_scope = None;
        result
    }
    pub(super) fn term_template(
        &mut self,
        inner: &[Block],
        post: &Post,
        rows: Option<&query_loop::Loop>,
        depth: usize,
    ) -> Result<()> {
        let Some(scope) = self.term_scope.as_ref() else {
            return Ok(());
        };
        if scope.current.is_some() {
            return Ok(());
        }
        let count = scope.terms.len();
        self.operations = self
            .operations
            .checked_sub(count)
            .ok_or_else(|| Fault::bad("Block work limit reached."))?;
        self.add(r#"<ul class="wp-block-term-template">"#)?;
        for index in 0..count {
            let scope = self.term_scope.as_mut().expect("current term context");
            scope.current = Some(index);
            let term = &scope.terms[index];
            let item = format!(
                r#"<li class="wp-block-term term-{} {} taxonomy-{}">"#,
                term.id,
                esc(&term.tax),
                esc(&term.tax)
            );
            self.add(&item)?;
            self.render(inner, post, rows, depth)?;
            self.add("</li>")?;
        }
        self.term_scope
            .as_mut()
            .expect("current term context")
            .current = None;
        self.add("</ul>")
    }
    pub(super) fn term_field(&self, kind: &str, attrs: &Value) -> String {
        let Some(term) = self
            .term_scope
            .as_ref()
            .and_then(|scope| scope.terms.get(scope.current?))
        else {
            return String::new();
        };
        match kind {
            "term-name" => {
                let tag = match number(&attrs["level"], 0) {
                    level @ 1..=6 => format!("h{level}"),
                    _ => "p".into(),
                };
                let mut name = label(&term.name);
                if yes(&attrs["isLink"]) {
                    name = format!(
                        r#"<a href="{}{}">{name}</a>"#,
                        self.c.prefix,
                        esc(&term.archive_path(self.c))
                    );
                }
                format!(r#"<{tag} class="wp-block-term-name">{name}</{tag}>"#)
            }
            "term-count" => {
                let (open, close) = match attrs["bracketType"].as_str() {
                    Some("none") => ("", ""),
                    Some("square") => ("&#91;", "&#93;"),
                    Some("curly") => ("{", "}"),
                    Some("angle") => ("&lt;", "&gt;"),
                    _ => ("(", ")"),
                };
                format!(
                    r#"<span class="wp-block-term-count">{open}{}{close}</span>"#,
                    term.count
                )
            }
            "term-description" if !term.description.trim().is_empty() => {
                format!(
                    r#"<div class="wp-block-term-description">{}</div>"#,
                    label(&term.description)
                )
            }
            _ => String::new(),
        }
    }
}
