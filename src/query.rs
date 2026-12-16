//! Values always travel as SQLite parameters; clauses are selected by the code.
mod search;
use crate::{
    data::{Data, Page},
    error::{Fault, Result},
};
use rusqlite::{Connection, Row, params_from_iter, types::Value};
pub(crate) use search::register as register_search;

#[derive(Default)]
pub struct Filter {
    terms: Vec<String>,
    args: Vec<Value>,
    order_args: Vec<Value>,
}
impl Filter {
    pub fn clause(&mut self, sql: impl Into<String>) {
        self.terms.push(sql.into())
    }
    pub fn one(&mut self, sql: &str, arg: impl Into<Value>) {
        self.clause(sql);
        self.args.push(arg.into())
    }
    pub fn any<T: Into<Value>>(&mut self, sql: &str, args: Vec<T>) {
        if args.is_empty() {
            return;
        }
        self.clause(sql.replace("{}", &vec!["?"; args.len()].join(",")));
        self.args.extend(args.into_iter().map(Into::into))
    }
    pub(crate) fn group(&mut self, mut group: Filter, or: bool) {
        if group.terms.is_empty() {
            return;
        }
        self.clause(format!(
            "({})",
            group.terms.join(if or { " OR " } else { " AND " })
        ));
        self.args.append(&mut group.args);
    }
    pub(crate) fn terms(&mut self, tax: &str, ids: Vec<i64>, exclude: bool, require_all: bool) {
        if ids.is_empty() {
            return;
        }
        let body = " FROM wp_term_relationships r JOIN wp_term_taxonomy x USING(term_taxonomy_id) WHERE r.object_id=wp_posts.ID AND x.taxonomy=? AND x.term_id IN ({})";
        self.args.push(Value::Text(tax.to_owned()));
        if require_all {
            let n = ids.len();
            self.any(
                &format!("(SELECT count(DISTINCT x.term_id){body})={n}"),
                ids,
            );
        } else {
            let neg = if exclude { "NOT " } else { "" };
            self.any(&format!("{neg}EXISTS(SELECT 1{body})"), ids);
        }
    }
    pub(crate) fn explicit_order<T: Into<Value>>(
        &mut self,
        col: &str,
        items: Vec<T>,
    ) -> Result<String> {
        if items.is_empty() {
            return Err(Fault::bad("Requested ordering requires a nonempty list."));
        }
        let mut sort = format!("CASE {col}");
        for (i, v) in items.into_iter().enumerate() {
            sort.push_str(&format!(" WHEN ? THEN {i}"));
            self.order_args.push(v.into());
        }
        Ok(format!("{sort} END ASC,{col} ASC"))
    }
    pub(crate) fn search_posts(
        &mut self,
        needle: &str,
        columns: &[&str],
        exact: bool,
    ) -> Result<()> {
        if needle.len() > 500 || needle.contains('\0') {
            return Err(Fault::bad("Invalid search query."));
        }
        if !needle.is_empty() {
            // Static allowlist in posts::filters, including only the built-in
            // filename subquery for attachment requests without search_columns.
            let matcher = if exact {
                "wpr_post_exact"
            } else {
                "wpr_post_matches"
            };
            self.one(
                &format!("{matcher}(?,{})", columns.join(",")),
                needle.to_owned(),
            );
        }
        Ok(())
    }
    pub(crate) fn relevance(&mut self, text: &str, dir: &str) -> String {
        self.order_args.push(Value::Text(text.to_owned()));
        format!(
            "wpr_post_rank(?,post_title,post_excerpt,post_content) DESC,post_date {dir},ID {dir}"
        )
    }
    pub fn ids(&mut self, q: &Data, col: &str) -> Result<()> {
        self.any(&format!("{col} IN ({{}})"), q.ids("include")?);
        self.any(&format!("{col} NOT IN ({{}})"), q.ids("exclude")?);
        Ok(())
    }
    pub fn search(&mut self, needle: &str, columns: &[&str]) -> Result<()> {
        if needle.len() > 500 {
            return Err(Fault::bad("Search query too long."));
        }
        if needle.is_empty() {
            return Ok(());
        }
        let needle = search::key(needle);
        let parts: Vec<_> = columns
            .iter()
            .map(|c| format!("instr(wpr_search_key({c}),?)>0"))
            .collect();
        self.clause(format!("({})", parts.join(" OR ")));
        self.args
            .extend(columns.iter().map(|_| Value::Text(needle.to_owned())));
        Ok(())
    }
    pub fn page<T>(
        &self,
        conn: &Connection,
        columns: &str,
        from: &str,
        order: &str,
        page: Page,
        mapper: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<(i64, Vec<T>)> {
        let clause = if self.terms.is_empty() {
            "1".to_owned()
        } else {
            self.terms.join(" AND ")
        };
        let total = conn.query_row(
            &format!("SELECT count(*) FROM {from} WHERE {clause}"),
            params_from_iter(self.args.iter()),
            |r| r.get(0),
        )?;
        let sql = format!(
            "SELECT {columns} FROM {from} WHERE {clause} ORDER BY {order} LIMIT {} OFFSET {}",
            page.size, page.offset
        );
        let mut st = conn.prepare(&sql)?;
        let records = st
            .query_map(
                params_from_iter(self.args.iter().chain(self.order_args.iter())),
                mapper,
            )?
            .collect::<rusqlite::Result<_>>()?;
        Ok((total, records))
    }
}
pub fn direction(q: &Data, default: &str) -> Result<&'static str> {
    match q.text("order", default).to_ascii_lowercase().as_str() {
        "desc" => Ok("DESC"),
        "asc" => Ok("ASC"),
        _ => Err(Fault::bad("Invalid order.")),
    }
}
