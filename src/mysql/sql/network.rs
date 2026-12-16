//! Explicit selection of one public blog from a standard Multisite data dump.
//! Global users aren't a membership list: project only authors and commenters
//! referenced by the selected site's rows, never its other login records.
use super::{Dump, Fields, ROW_LIMIT, Reader, SCHEMA, project};
use crate::error::{Fault, Result};
use std::collections::BTreeSet;

const BLOGS: &str = "blog_id site_id domain path registered last_updated public archived mature spam deleted lang_id";
const PEOPLE: &str = "id user_login user_pass user_nicename user_email user_url user_registered user_activation_key user_status display_name spam deleted";

#[derive(Clone, Copy)]
pub(super) enum Scope<'a> {
    Site { base: &'a str, id: u32 },
    Users(&'a BTreeSet<i64>),
}
impl Scope<'_> {
    pub(super) fn schema(self, prefix: &str, table: &str) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Site { base, .. } if table.strip_prefix(base) == Some("blogs") => {
                Some(("blogs", BLOGS))
            }
            Self::Site { .. } => {
                let suffix = table.strip_prefix(prefix)?;
                SCHEMA
                    .iter()
                    .copied()
                    .find(|(kind, _)| *kind == suffix && *kind != "users")
            }
            Self::Users(_) if table.strip_prefix(prefix) == Some("users") => {
                Some(("users", PEOPLE))
            }
            Self::Users(_) => None,
        }
    }

    // Full-column INSERTs may put the ID last. Scan only its literal and
    // replay the tuple only on a match, so unselected labels stay out of memory.
    pub(super) fn selected(
        self,
        r: &mut Reader<'_>,
        name: &str,
        columns: &[Option<&str>],
    ) -> Result<bool> {
        let key = match (self, name) {
            (Self::Site { .. }, "blogs") => "blog_id",
            (Self::Users(_), "users") => "id",
            _ => return Ok(true),
        };
        let bookmark = r.at;
        let mut value = None;
        for (i, column) in columns.iter().enumerate() {
            if i > 0 {
                r.expect(b',')?;
            }
            let keep = *column == Some(key);
            let raw = r.literal(keep)?;
            if keep {
                value = raw.parse::<i64>().ok().filter(|id| *id > 0);
            }
        }
        let id = value.ok_or_else(|| Fault::bad("Multisite rows require a positive ID."))?;
        let retain = match self {
            Self::Site { id: blog, .. } => id == i64::from(blog),
            Self::Users(ids) => ids.contains(&id),
        };
        if retain {
            r.at = bookmark
        }
        Ok(retain)
    }
}

// A dump with the global directory is still a network dump when someone
// passes a blog-specific table prefix instead of the requested base prefix.
pub(super) fn directory(prefix: &str, table: &str) -> bool {
    let Some(base) = table.strip_suffix("blogs").filter(|s| !s.is_empty()) else {
        return false;
    };
    prefix == base
        || prefix
            .strip_prefix(base)
            .and_then(|suffix| suffix.strip_suffix('_'))
            .is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|ch| ch.is_ascii_digit())
            })
}

fn blog_error() -> Fault {
    Fault::bad(
        "Choose one active public blog with complete flags and matching domain, path, home and siteurl. Nonstandard networks need separate review.",
    )
}
fn identity_error() -> Fault {
    Fault::bad(
        "A selected byline or comment owner does not map to one active, distinct shared identity.",
    )
}
fn validate_site(dump: &Dump, blog: u32) -> Result<()> {
    let [row] = dump.rows("blogs") else {
        return Err(blog_error());
    };
    if row.id("blog_id")? != i64::from(blog)
        || row.text("site_id") != "1"
        || row.text("public") != "1"
        || ["archived", "mature", "spam", "deleted"]
            .iter()
            .any(|key| row.text(key) != "0")
    {
        return Err(blog_error());
    }
    let (opts, source) = super::super::source_options(dump, None)?;
    let path = row.text("path");
    let domain = row.text("domain");
    if !path.starts_with('/')
        || !path.ends_with('/')
        || path.contains("//")
        || domain.is_empty()
        || domain.contains(['/', '?', '#', '@', '\\'])
        || !matches!(opts.get("blog_public"), None | Some(&"1"))
        || ["home", "siteurl"].iter().any(|name| {
            opts.get(name)
                .is_none_or(|v| v.trim_end_matches('/') != source)
        })
        || source
            .chars()
            .any(|v| v.is_whitespace() || v.is_control() || v == '\\')
    {
        return Err(blog_error());
    }
    let url = url::Url::parse(source).map_err(|_| blog_error())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().trim_end_matches('/') != source
        || !source
            .split_once("://")
            .is_some_and(|(_, s)| s == format!("{}{}", domain, path.trim_end_matches('/')))
    {
        return Err(blog_error());
    }
    Ok(())
}

fn references(dump: &Dump) -> Result<BTreeSet<i64>> {
    let mut ids = BTreeSet::new();
    let mut posts = BTreeSet::new();
    for row in dump.rows("posts") {
        if super::super::transient(row) {
            continue;
        }
        let id = row.id("id")?;
        if row.text("post_type") != "revision" {
            posts.insert(id);
        }
        if !row.contains_key("post_author") {
            return Err(identity_error());
        }
        let user = row.optional_id("post_author")?;
        if user > 0 {
            ids.insert(user);
        }
    }
    for row in dump.rows("comments") {
        if !posts.contains(&row.id("comment_post_id")?) || !row.contains_key("user_id") {
            return Err(Fault::bad(
                "Include all selected comment owners and parent records.",
            ));
        }
        let user = row.optional_id("user_id")?;
        if user > 0 {
            ids.insert(user);
        }
    }
    Ok(ids)
}

pub(in crate::mysql) fn select(
    input: &str,
    base: &str,
    blog: u32,
    links: bool,
    settings: bool,
) -> Result<Dump> {
    let prefix = if blog == 1 {
        base.to_owned()
    } else {
        format!("{base}{blog}_")
    };
    if base.is_empty() || blog == 0 {
        return Err(blog_error());
    }
    let mut local = project(
        input,
        &prefix,
        None,
        false,
        links,
        settings,
        Some(Scope::Site { base, id: blog }),
    )?;
    validate_site(&local, blog)?;
    local.tables.remove("blogs");
    let needed = references(&local)?;
    if !needed.is_empty() {
        let mut global = project(
            input,
            base,
            None,
            false,
            links,
            false,
            Some(Scope::Users(&needed)),
        )?;
        if global.rows + local.rows > ROW_LIMIT {
            return Err(Fault::bad(
                "Dump exceeds the row limit including shared tables.",
            ));
        }
        let users = global.tables.remove("users").unwrap_or_default();
        let mut names = BTreeSet::new();
        let mut found = BTreeSet::new();
        for user in &users {
            let login = user.text("user_login");
            if user.text("spam") != "0"
                || user.text("deleted") != "0"
                || login.trim().is_empty()
                || login.trim() != login
                || !user.contains_key("display_name")
                || !names.insert(login.to_lowercase())
                || !found.insert(user.id("id")?)
            {
                return Err(identity_error());
            }
        }
        if found != needed {
            return Err(identity_error());
        }
        local.tables.insert("users", users);
    }
    local.rows = local.tables.values().map(Vec::len).sum();
    local.network_blog = Some(blog);
    Ok(local)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbered_blog_prefixes_still_require_an_explicit_selection() {
        let input = include_str!("../../../tests/fixtures/multisite-selection.sql");
        assert!(super::super::read(input, "lab_3_").is_err());
        assert!(super::super::read_for_links(input, "lab_3_").is_err());
        assert!(directory("wp_17_", "wp_blogs"));
        assert!(!directory("another_17_", "wp_blogs"));
        assert!(!directory("wp_catalog_", "wp_blogs"));
        assert!(!directory("wp_17_", "wp_17_posts"));
    }
    #[test]
    fn global_order_stays_pinned_to_the_multisite_schema() {
        let source = include_str!("../../../wp-admin/includes/schema.php");
        for (needle, expected) in [
            ("$users_multi_table = \"CREATE TABLE $wpdb->users (", PEOPLE),
            ("$ms_global_tables = \"CREATE TABLE $wpdb->blogs (", BLOGS),
        ] {
            let fields = source
                .split_once(needle)
                .unwrap()
                .1
                .split_once("\n)")
                .unwrap()
                .0
                .lines()
                .filter_map(|line| line.split_whitespace().next())
                .filter(|s| !matches!(*s, "PRIMARY" | "KEY" | "UNIQUE"))
                .map(str::to_ascii_lowercase)
                .collect::<Vec<_>>()
                .join(" ");
            assert_eq!(fields, expected);
        }
    }
}
