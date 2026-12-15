//! Read two narrow, inert forms used by bundled block patterns. No function
//! calls, arbitrary expressions, links, or query evaluation are performed.
use super::{Analyzer, LazyLock, Regex, esc};

static CREDIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?is)^\s*(s?printf)\s*\(\s*(?:/\*[^*]*\*/\s*)?esc_html__\s*\(\s*'([^'\\%<>]{0,100}%s[^'\\%<>]{0,100})'\s*,\s*'[a-z0-9_-]+'\s*\)\s*,\s*'<a href="'\s*\.\s*esc_url\s*\(\s*__\s*\(\s*'https://wordpress\.org/?'\s*,\s*'[a-z0-9_-]+'\s*\)\s*\)\s*\.\s*'" rel="nofollow">WordPress</a>'\s*\)\s*;?\s*$"#
).unwrap()
});

impl Analyzer {
    pub(super) fn credit(&mut self, raw: &str, function: &str) -> Option<String> {
        let captures = CREDIT.captures(raw)?;
        if &captures[1] != function {
            return None;
        }
        self.limit("A literal WordPress credit is preserved as plain text. Review attribution and wording for the Rust runtime.");
        Some(esc(&captures[2].replace("%s", "WordPress")))
    }

    pub(super) fn legacy_pattern(&mut self, raw: &str) -> Option<String> {
        // Only an array with plain metadata and a literal final content field.
        // The only permitted interpolation is a recognized attribution above.
        static CONTENT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r#"(?s)^return\s+array\s*\(\s*(?:'[a-zA-Z0-9_-]+'\s*=>\s*(?:true|false|'[^'\\]*'|__\s*\(\s*'[^'\\]*'\s*,\s*'[a-z0-9_-]+'\s*\)|array\s*\(\s*'[^'\\]*'(?:\s*,\s*'[^'\\]*')*\s*\))\s*,\s*)*'content'\s*=>\s*'([^'\\]*)'\s*(?:\.\s*(sprintf\s*\(.*?\))\s*\.\s*'([^'\\]*)'\s*)?,?\s*\)\s*;\s*(?:\?>\s*)?$"#
        ).unwrap()
        });
        let metadata = raw.trim_start().strip_prefix("<?php")?.trim_start();
        let metadata = if let Some(comment) = metadata.strip_prefix("/*") {
            comment.split_once("*/")?.1.trim_start()
        } else {
            metadata
        };
        let cap = CONTENT.captures(metadata)?;
        let mut value = cap[1].to_owned();
        if let Some(expr) = cap.get(2) {
            value.push_str(&self.credit(expr.as_str(), "sprintf")?);
            value.push_str(&cap[3]);
        }
        if value.contains("<?") || !value.contains("<!-- wp:") {
            return None;
        }
        self.limit("A legacy inc/patterns array contributed static block markup only. Registration, metadata and PHP logic were not executed.");
        Some(value)
    }
}
