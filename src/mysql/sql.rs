//! A bounded reader of *data literals*, not an SQL interpreter. No source text
//! is ever passed to SQLite or to a shell. See docs/MYSQL-IMPORT.md.
mod capture;
pub use capture::capture_query;
mod logo;
pub(super) mod network;
use crate::{
    error::{Fault, Result},
    plugin_inventory::Mysql,
};
use std::collections::{BTreeMap, HashSet};

const ROW_LIMIT: usize = 200_000;
pub(super) const FILE_LIMIT: u64 = 64 * 1024 * 1024;
pub(super) type Row = BTreeMap<&'static str, String>;
pub(super) trait Fields {
    fn text(&self, key: &str) -> &str;
    fn id(&self, key: &str) -> Result<i64>;
    fn optional_id(&self, key: &str) -> Result<i64>;
}
impl Fields for Row {
    fn text(&self, key: &str) -> &str {
        self.get(key).map(String::as_str).unwrap_or_default()
    }
    fn id(&self, key: &str) -> Result<i64> {
        self.text(key)
            .parse::<i64>()
            .ok()
            .filter(|id| *id > 0 && *id < i64::MAX / 2)
            .ok_or_else(|| Fault::bad(format!("Missing or invalid {key} in dump.")))
    }
    fn optional_id(&self, key: &str) -> Result<i64> {
        if matches!(self.text(key), "" | "0") {
            Ok(0)
        } else {
            self.id(key)
        }
    }
}
// Physical column order in WordPress 7.2 wp-admin/includes/schema.php.
// Prefer --complete-insert so custom columns and older field order are unambiguous.
const SCHEMA: &[(&str, &str)] = &[
    (
        "posts",
        "id post_author post_date post_date_gmt post_content post_title post_excerpt post_status comment_status ping_status post_password post_name to_ping pinged post_modified post_modified_gmt post_content_filtered post_parent guid menu_order post_type post_mime_type comment_count",
    ),
    ("postmeta", "meta_id post_id meta_key meta_value"),
    (
        "users",
        "id user_login user_pass user_nicename user_email user_url user_registered user_activation_key user_status display_name",
    ),
    ("terms", "term_id name slug term_group"),
    (
        "term_taxonomy",
        "term_taxonomy_id term_id taxonomy description parent count",
    ),
    (
        "term_relationships",
        "object_id term_taxonomy_id term_order",
    ),
    ("termmeta", "meta_id term_id meta_key meta_value"),
    (
        "comments",
        "comment_id comment_post_id comment_author comment_author_email comment_author_url comment_author_ip comment_date comment_date_gmt comment_content comment_karma comment_approved comment_agent comment_type comment_parent user_id",
    ),
    ("commentmeta", "meta_id comment_id meta_key meta_value"),
    ("options", "option_id option_name option_value autoload"),
];

#[derive(Default)]
pub(super) struct Dump {
    pub tables: BTreeMap<&'static str, Vec<Row>>,
    pub ignored_inserts: usize,
    pub ignored_statements: usize,
    pub discarded_options: usize,
    // Selected, canonical ID; empty means a logo hint failed review.
    pub legacy_logo: Option<String>,
    pub rows: usize,
    pub network_blog: Option<u32>,
}
impl Dump {
    pub fn rows(&self, name: &str) -> &[Row] {
        self.tables.get(name).map(Vec::as_slice).unwrap_or_default()
    }
}
const OPTIONS: &[&str] = &[
    "home",
    "siteurl",
    "blogname",
    "blogdescription",
    "start_of_week",
    "timezone_string",
    "gmt_offset",
    "date_format",
    "time_format",
    "WPLANG",
    "comment_registration",
    "close_comments_for_old_posts",
    "close_comments_days_old",
    "default_comment_status",
    "thread_comments",
    "thread_comments_depth",
    "page_comments",
    "comments_per_page",
    "default_comments_page",
    "comment_order",
    "posts_per_page",
    "posts_per_rss",
    "rss_use_excerpt",
    "use_smilies",
    "thumbnail_crop",
    "thumbnail_size_w",
    "thumbnail_size_h",
    "medium_size_w",
    "medium_size_h",
    "medium_large_size_w",
    "medium_large_size_h",
    "large_size_w",
    "large_size_h",
    "default_post_format",
    "default_category",
    "show_on_front",
    "page_on_front",
    "page_for_posts",
    "wp_page_for_privacy_policy",
    "permalink_structure",
    "category_base",
    "tag_base",
    "blog_public",
    "site_icon",
    "site_logo",
    "sticky_posts",
    "upload_url_path",
];
struct Reader<'a> {
    network: Option<network::Scope<'a>>,
    source_links: bool,
    bytes: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn error(&self) -> Fault {
        Fault::bad(format!(
            "Unsupported SQL dump syntax at byte {}. Use a single UTF-8 data-only dump with complete INSERT statements.",
            self.at
        ))
    }
    fn current(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }
    fn bump(&mut self) -> Result<u8> {
        let ch = self.current().ok_or_else(|| self.error())?;
        self.at += 1;
        Ok(ch)
    }
    fn take(&mut self, ch: u8) -> bool {
        if self.current() == Some(ch) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, ch: u8) -> Result<()> {
        if self.take(ch) {
            Ok(())
        } else {
            Err(self.error())
        }
    }
    fn starts(&self, prefix: &[u8]) -> bool {
        self.bytes[self.at..].starts_with(prefix)
    }
    fn space(&mut self) -> Result<()> {
        loop {
            while self.current().is_some_and(|b| b.is_ascii_whitespace()) {
                self.at += 1;
            }
            if self.starts(b"-- ")
                || self.starts(b"--\t")
                || self.starts(b"--\n")
                || self.starts(b"--\r")
                || self.starts(b"#")
            {
                while self.current().is_some_and(|b| b != b'\n') {
                    self.at += 1;
                }
            } else if self.starts(b"/*") {
                let end = self.bytes[self.at + 2..]
                    .windows(2)
                    .position(|v| v == b"*/")
                    .ok_or_else(|| self.error())?;
                self.at += end + 4;
            } else {
                return Ok(());
            }
        }
    }
    fn word(&mut self) -> Result<String> {
        self.space()?;
        let quoted = self.take(b'`');
        let start = self.at;
        while self
            .current()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
        {
            self.at += 1;
        }
        if self.at == start || self.at - start > 128 {
            return Err(self.error());
        }
        let name = std::str::from_utf8(&self.bytes[start..self.at])
            .map_err(|_| self.error())?
            .to_owned();
        if quoted {
            self.expect(b'`')?;
        }
        self.space()?;
        Ok(name)
    }
    fn quoted(&mut self, retain: bool) -> Result<String> {
        let quote = self.bump()?;
        let mut out = vec![];
        loop {
            let mut ch = self.bump()?;
            if ch == quote {
                if !self.take(quote) {
                    break;
                }
            } else if ch == b'\\' && quote != b'`' {
                ch = match self.bump()? {
                    b'0' => 0,
                    b'b' => 8,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'Z' => 26,
                    ch @ (b'_' | b'%') => {
                        if retain {
                            out.push(b'\\')
                        };
                        ch
                    }
                    other => other,
                };
            }
            if retain {
                if out.len() > 8 * 1024 * 1024 {
                    return Err(self.error());
                }
                out.push(ch);
            }
        }
        String::from_utf8(out).map_err(|_| self.error())
    }
    fn literal(&mut self, retain: bool) -> Result<String> {
        self.space()?;
        let result = match self.current() {
            Some(b'\'') => self.quoted(retain)?,
            Some(b'-' | b'+' | b'0'..=b'9') => {
                let start = self.at;
                while self
                    .current()
                    .is_some_and(|b| b.is_ascii_digit() || b"+-.eE".contains(&b))
                {
                    self.at += 1;
                }
                let raw =
                    std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| self.error())?;
                if raw.len() > 64 || raw.parse::<f64>().is_err() {
                    return Err(self.error());
                }
                if retain { raw.into() } else { String::new() }
            }
            _ => {
                let kw = self.word()?.to_ascii_lowercase();
                match kw.as_str() {
                    "null" => String::new(),
                    "_utf8" | "_utf8mb4" | "_binary" if self.current() == Some(b'\'') => {
                        self.quoted(retain)?
                    }
                    _ => return Err(self.error()),
                }
            }
        };
        self.space()?;
        Ok(result)
    }
    fn skip_statement(&mut self) -> Result<()> {
        loop {
            self.space()?;
            match self.current() {
                Some(b';') => {
                    self.at += 1;
                    return Ok(());
                }
                Some(b'\'' | b'"' | b'`') => {
                    self.quoted(false)?;
                }
                Some(_) => self.at += 1,
                None => return Err(self.error()),
            }
        }
    }
    fn insert(
        &mut self,
        dump: &mut Dump,
        prefix: &str,
        mut inventory: Option<&mut Mysql>,
        widgets: bool,
        mut logos: Option<&mut logo::Source>,
    ) -> Result<()> {
        if !self.word()?.eq_ignore_ascii_case("INTO") {
            return Err(self.error());
        }
        let table = self.word()?;
        let definition = if let Some(view) = self.network {
            view.schema(prefix, &table)
        } else {
            if inventory.is_none() && !widgets && network::directory(prefix, &table) {
                return Err(Fault::bad(
                    "A network directory was found. Explicitly select a public site with --blog-id.",
                ));
            }
            table
                .strip_prefix(prefix)
                .and_then(|n| SCHEMA.iter().find(|(k, _)| *k == n))
                .copied()
        };
        let Some((name, schema)) = definition else {
            dump.ignored_inserts += 1;
            if let Some(info) = inventory {
                match table.strip_prefix(prefix) {
                    Some(
                        "wc_orders"
                        | "wc_order_addresses"
                        | "wc_order_operational_data"
                        | "wc_orders_meta",
                    ) => info.woo_hpos_inserts += 1,
                    Some("usermeta") => info.usermeta_inserts += 1,
                    _ => (),
                }
            }
            return self.skip_statement();
        };
        if widgets && name != "options" {
            return self.skip_statement();
        }
        let defaults = schema.split_ascii_whitespace().collect::<Vec<_>>();
        let mut columns = vec![];
        if self.take(b'(') {
            let mut used = HashSet::new();
            loop {
                let col = self.word()?.to_ascii_lowercase();
                if columns.len() >= 128 || !used.insert(col.clone()) {
                    return Err(self.error());
                }
                columns.push(defaults.iter().copied().find(|s| *s == col));
                if !self.take(b',') {
                    break;
                }
            }
            self.expect(b')')?;
        } else {
            columns.extend(defaults.iter().copied().map(Some));
        }
        if !self.word()?.eq_ignore_ascii_case("VALUES") {
            return Err(self.error());
        }
        loop {
            self.space()?;
            self.expect(b'(')?;
            dump.rows += 1;
            if dump.rows > ROW_LIMIT {
                return Err(Fault::bad("Dump exceeds 200,000 core table rows."));
            }
            if let Some(view) = self.network
                && !view.selected(self, name, &columns)?
            {
                self.expect(b')')?;
                self.space()?;
                if self.take(b',') {
                    continue;
                }
                break;
            }
            let mut row = Row::new();
            for (i, &field) in columns.iter().enumerate() {
                if i != 0 {
                    self.expect(b',')?;
                }
                let keep = match (name, field) {
                    (_, None) => false,
                    ("options", Some("option_value"))
                        if widgets && row.contains_key("option_name") =>
                    {
                        super::widgets::option(row.text("option_name"))
                    }
                    // A separate projection, even for reordered complete inserts:
                    // no accounts, passwords or option values in inventory rows.
                    // Stored markup is read only when the caller selected block comparison.
                    (_, Some(key)) if inventory.is_some() => match name {
                        "posts" => {
                            matches!(key, "id" | "post_type" | "post_status")
                                || key == "post_content"
                                    && inventory.as_ref().is_some_and(|opt| opt.read_blocks)
                        }
                        "postmeta" | "termmeta" | "commentmeta" => matches!(
                            key,
                            "post_id" | "term_id" | "comment_id" | "meta_key" | "meta_value"
                        ),
                        "options" => key == "option_name",
                        _ => false,
                    },
                    ("users", Some(key)) if self.network.is_some() => {
                        matches!(
                            key,
                            "id" | "user_login" | "display_name" | "spam" | "deleted"
                        ) || self.source_links && key == "user_nicename"
                    }
                    ("blogs", Some(key)) => matches!(
                        key,
                        "blog_id"
                            | "site_id"
                            | "domain"
                            | "path"
                            | "public"
                            | "archived"
                            | "spam"
                            | "deleted"
                            | "mature"
                    ),
                    ("users", Some(key)) => {
                        matches!(key, "id" | "user_login" | "user_email" | "display_name")
                            || self.source_links && key == "user_nicename"
                    }
                    ("options", Some(key)) => matches!(key, "option_name" | "option_value"),
                    ("comments", Some("comment_agent" | "comment_author_ip")) => false,
                    ("posts", Some("to_ping" | "pinged" | "post_content_filtered")) => false,
                    _ => true,
                };
                let mut val = self.literal(keep)?;
                if let Some(key) = field.filter(|_| keep) {
                    if key == "post_password" && !val.is_empty() {
                        val = "protected".to_owned();
                    }
                    row.insert(key, val);
                }
            }
            self.expect(b')')?;
            self.space()?;
            let excluded = if widgets {
                !super::widgets::option(row.text("option_name"))
            } else {
                !OPTIONS.contains(&row.text("option_name"))
            };
            if name == "options"
                && let Some(ref mut source) = logos
            {
                source.visit(&row);
            }
            if name == "options" && excluded {
                dump.discarded_options += 1;
                if let Some(info) = inventory.as_deref_mut()
                    && ["acf_", "woocommerce_", "wc_", "wpseo", "yoast_"]
                        .iter()
                        .any(|prefix| row.text("option_name").starts_with(prefix))
                {
                    info.plugin_like_excluded_options += 1;
                }
            } else {
                if row.values().any(|s| {
                    s.bytes()
                        .any(|b| b < 32 && !matches!(b, b'\t' | b'\r' | b'\n'))
                }) {
                    return Err(Fault::bad(
                        "The dump contains binary data in a text column.",
                    ));
                }
                dump.tables.entry(name).or_default().push(row);
            }
            if !self.take(b',') {
                break;
            }
        }
        self.expect(b';')
    }
}
pub(super) fn read(input: &str, prefix: &str) -> Result<Dump> {
    read_mode(input, prefix, None)
}
pub(super) fn read_mode(input: &str, prefix: &str, inventory: Option<&mut Mysql>) -> Result<Dump> {
    project(input, prefix, inventory, false, false, false, None)
}
pub(super) fn read_widgets(input: &str, prefix: &str) -> Result<Dump> {
    project(input, prefix, None, true, false, false, None)
}
pub(super) fn read_for_links(input: &str, prefix: &str) -> Result<Dump> {
    project(input, prefix, None, false, true, false, None)
}
pub(super) fn read_for_settings(input: &str, prefix: &str, links: bool) -> Result<Dump> {
    project(input, prefix, None, false, links, true, None)
}
fn project(
    input: &str,
    prefix: &str,
    mut inventory: Option<&mut Mysql>,
    widgets: bool,
    source_links: bool,
    settings: bool,
    network: Option<network::Scope<'_>>,
) -> Result<Dump> {
    if input.len() as u64 > FILE_LIMIT
        || prefix.is_empty()
        || prefix.len() > 64
        || !prefix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(Fault::bad(
            "Expected at most 64 MiB and an ASCII letter/digit/underscore table prefix.",
        ));
    }
    if (network.is_some() || widgets || inventory.is_some()) && capture::recognized(input) {
        return Err(Fault::bad(
            "A single-site capture cannot supply network, widget or plugin inventory data.",
        ));
    }
    let decoded = capture::unpack(input, prefix)?;
    let input = decoded.as_deref().unwrap_or(input);
    let mut reader = Reader {
        source_links,
        network,
        bytes: input.trim_start_matches('\u{feff}').as_bytes(),
        at: 0,
    };
    let mut dump = Dump::default();
    let mut logos = settings.then(logo::Source::default);
    reader.space()?;
    while reader.current().is_some() {
        if reader.take(b';') {
            reader.space()?;
            continue;
        }
        match reader.word()?.to_ascii_uppercase().as_str() {
            "INSERT" => reader.insert(
                &mut dump,
                prefix,
                inventory.as_deref_mut(),
                widgets,
                logos.as_mut(),
            )?,
            "SET" | "LOCK" | "UNLOCK" | "DROP" | "ALTER" | "CREATE" | "START" | "COMMIT"
            | "BEGIN" => {
                reader.skip_statement()?;
                dump.ignored_statements += 1;
            }
            _ => return Err(reader.error()),
        }
        reader.space()?;
    }
    if !widgets
        && !matches!(network, Some(network::Scope::Users(_)))
        && dump.rows("posts").is_empty()
    {
        return Err(Fault::bad(
            "No WordPress posts found for this table prefix.",
        ));
    }
    dump.legacy_logo = logos.and_then(logo::Source::resolve);
    Ok(dump)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schemas_match_bundled_distribution() {
        let php = include_str!("../../wp-admin/includes/schema.php");
        for (table, schema) in SCHEMA {
            let body = php
                .split_once(&format!("CREATE TABLE $wpdb->{table} ("))
                .unwrap()
                .1
                .split_once("\n)")
                .unwrap()
                .0;
            let actual = body
                .lines()
                .filter_map(|line| line.split_whitespace().next())
                .filter(|col| !matches!(*col, "PRIMARY" | "UNIQUE" | "KEY" | "FULLTEXT"))
                .map(str::to_ascii_lowercase)
                .collect::<Vec<_>>()
                .join(" ");
            assert_eq!(actual, *schema, "{table}");
        }
    }
    #[test]
    fn escaped_values_remain_literal_and_sensitive_columns_are_not_retained() {
        let s = r#"/* MariaDB */ SET NAMES utf8mb4; INSERT INTO `wp_users` VALUES (4,'member','ignored','member','member@example.test','','2026-01-01 00:00:00','ignored',0,'Member');
        INSERT INTO wp_options VALUES (1,'session_tokens','not imported','yes');
        INSERT INTO wp_posts (`ID`,post_title,post_content) VALUES(1,'Alice''s ; book','one\ntwo\\three'),(2,'日本語','&amp;');"#;
        let parsed = read(s, "wp_").unwrap();
        assert_eq!(parsed.rows("posts")[0].text("post_title"), "Alice's ; book");
        assert_eq!(
            parsed.rows("posts")[0].text("post_content"),
            "one\ntwo\\three"
        );
        assert_eq!(parsed.rows("posts")[1].text("post_title"), "日本語");
        assert_eq!(parsed.rows("users")[0].len(), 4);
        assert!(!parsed.rows("users")[0].contains_key("user_nicename"));
        let reviewed = read_for_links(s, "wp_").unwrap();
        let user = &reviewed.rows("users")[0];
        assert_eq!(user.len(), 5);
        assert_eq!(user.text("user_nicename"), "member");
        assert!(!user.contains_key("user_pass") && !user.contains_key("user_activation_key"));
        assert!(parsed.rows("options").is_empty());
        assert!(
            read(
                "INSERT INTO wp_posts (ID,post_title) VALUES (1,concat('a','b'));",
                "wp_"
            )
            .is_err()
        );
        assert!(read("INSERT INTO wp_posts (ID) VALUES (1),", "wp_").is_err());
    }
}
