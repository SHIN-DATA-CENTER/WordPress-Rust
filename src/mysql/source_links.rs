//! Optional core permalink reconstruction for a *complete* single-site dump.
//! Resolve only source rows; neither current slugs, GUIDs, active plugins nor
//! the destination clock identify the original pretty URL.
use super::{
    BTreeMap, Fault, Fields, HashMap, HashSet, OptionsMap, Report, Result, Row, permalink,
};
use chrono::NaiveDateTime;

pub(super) struct Source<'a> {
    pub posts: &'a BTreeMap<i64, &'a Row>,
    pub authors: &'a BTreeMap<i64, &'a Row>,
    pub terms: &'a BTreeMap<i64, &'a Row>,
    pub tax: &'a BTreeMap<i64, &'a Row>,
    pub relationships: &'a HashMap<i64, Vec<&'a Row>>,
    pub options: &'a OptionsMap<'a>,
}
fn public(row: &Row) -> bool {
    row.text("post_status") == "publish" && row.get("post_password").is_some_and(|s| s.is_empty())
}
fn segment(value: &str) -> Option<&str> {
    if value.is_empty() || value.len() > 768 {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(value)
        .decode_utf8()
        .ok()?;
    decoded
        .chars()
        .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
        .then_some(value)
}
fn safe_root(path: &str) -> bool {
    let Some(root) = path.split('/').next() else {
        return false;
    };
    let decoded = percent_encoding::percent_decode_str(root)
        .decode_utf8_lossy()
        .to_ascii_lowercase();
    !decoded.is_empty()
        && !matches!(
            decoded.as_str(),
            "wp-admin"
                | "wp-content"
                | "wp-includes"
                | "wp-json"
                | "feed"
                | "robots"
                | "sitemap"
                | "author"
                | "category"
                | "tag"
        )
}
fn local_stamp(row: &Row) -> Option<&str> {
    let local = row.text("post_date");
    if local.len() != 19 || !local.is_ascii() || local.starts_with("0000") {
        return None;
    }
    let date = NaiveDateTime::parse_from_str(local, "%Y-%m-%d %H:%M:%S").ok()?;
    (date.format("%Y-%m-%d %H:%M:%S").to_string() == local).then_some(local)
}

impl Source<'_> {
    fn page_path(&self, mut id: i64) -> Option<String> {
        let mut parts = vec![];
        let mut seen = HashSet::new();
        while id != 0 {
            if parts.len() >= 64 || !seen.insert(id) {
                return None;
            }
            let page = *self.posts.get(&id)?;
            if page.text("post_type") != "page"
                || !public(page)
                || !page.contains_key("post_parent")
            {
                return None;
            }
            parts.push(segment(page.text("post_name"))?);
            id = page.optional_id("post_parent").ok()?;
        }
        parts.reverse();
        Some(parts.join("/"))
    }
    fn category(&self, id: i64, parents: &HashMap<i64, Option<i64>>) -> Option<String> {
        let mut first = None;
        for assignment in self.relationships.get(&id)? {
            let row = *self.tax.get(&assignment.id("term_taxonomy_id").ok()?)?;
            if row.text("taxonomy") == "category" {
                let term = row.id("term_id").ok()?;
                first = Some(first.map_or(term, |old: i64| old.min(term)));
            }
        }
        // Core defaults to just the default category slug if the post
        // has no categories. Missing relationship data is *not* proof.
        let Some(mut id) = first else {
            let default = self.options.get("default_category")?.parse().ok()?;
            parents.get(&default).copied().flatten()?;
            return Some(segment(self.terms.get(&default)?.text("slug"))?.to_owned());
        };
        let mut parts = vec![];
        let mut seen = HashSet::new();
        while id != 0 {
            if parts.len() >= 64 || !seen.insert(id) {
                return None;
            }
            parts.push(segment(self.terms.get(&id)?.text("slug"))?);
            id = parents.get(&id).copied().flatten()?;
        }
        parts.reverse();
        Some(parts.join("/"))
    }
    fn post_path(
        &self,
        id: i64,
        row: &Row,
        pattern: &str,
        parents: &HashMap<i64, Option<i64>>,
    ) -> Option<String> {
        let mut out = String::new();
        let stamp = local_stamp(row);
        for part in pattern.trim_matches('/').split('/') {
            if !out.is_empty() {
                out.push('/');
            }
            match part {
                "%year%" => out.push_str(&stamp?[..4]),
                "%monthnum%" => out.push_str(&stamp?[5..7]),
                "%day%" => out.push_str(&stamp?[8..10]),
                "%hour%" => out.push_str(&stamp?[11..13]),
                "%minute%" => out.push_str(&stamp?[14..16]),
                "%second%" => out.push_str(&stamp?[17..19]),
                "%post_id%" => out.push_str(&id.to_string()),
                "%postname%" => out.push_str(segment(row.text("post_name"))?),
                "%author%" => {
                    let user = self.authors.get(&row.id("post_author").ok()?)?;
                    out.push_str(segment(user.text("user_nicename"))?);
                }
                "%category%" => out.push_str(&self.category(id, parents)?),
                literal => out.push_str(segment(literal)?),
            }
            if out.len() > 4096 {
                return None;
            }
        }
        Some(out)
    }
    pub(super) fn index(self, source: &str, report: &mut Report) -> Result<BTreeMap<i64, String>> {
        let pattern = self
            .options
            .get("permalink_structure")
            .copied()
            .unwrap_or("");
        if pattern.is_empty() || permalink::validate(pattern).is_err() {
            return Err(Fault::bad(
                "Source permalink reconstruction requires a supported non-empty permalink_structure. Omit --source-permalinks to retain numeric-only mapping.",
            ));
        }
        let suffix = if pattern.ends_with('/') { "/" } else { "" };
        let front = if self.options.get("show_on_front") == Some(&"page") {
            self.options
                .get("page_on_front")
                .and_then(|n| n.parse().ok())
                .unwrap_or(0)
        } else {
            0
        };
        let mut parents = HashMap::new();
        for row in self
            .tax
            .values()
            .filter(|r| r.text("taxonomy") == "category")
        {
            let id = row.id("term_id")?;
            let parent = row
                .get("parent")
                .and_then(|_| row.optional_id("parent").ok());
            parents
                .entry(id)
                .and_modify(|old| *old = None)
                .or_insert(parent);
        }
        let mut result = BTreeMap::new();
        let mut bytes = 0;
        for (&id, &row) in self.posts {
            if !public(row) {
                continue;
            }
            let path = match row.text("post_type") {
                "page" if id == front => {
                    report.source_front_pages_skipped += 1;
                    continue;
                }
                "page" => self.page_path(id),
                "post" => self.post_path(id, row, pattern, &parents),
                _ => continue,
            };
            let Some(path) = path.filter(|s| safe_root(s) && s.len() + source.len() + 2 <= 4096)
            else {
                report.source_permalinks_unavailable += 1;
                continue;
            };
            let url = format!("{source}/{path}{suffix}");
            bytes += url.len();
            if bytes > 16 * 1024 * 1024 {
                return Err(Fault::bad(
                    "Source permalink index exceeds 16 MiB. Omit --source-permalinks or split the import.",
                ));
            }
            result.insert(id, url);
        }
        report.source_permalinks_indexed = result.len();
        Ok(result)
    }
}
