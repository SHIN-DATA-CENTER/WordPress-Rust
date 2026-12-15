//! Read two narrow, inert forms used by bundled block patterns. No function
//! calls, arbitrary expressions, links, or query evaluation are performed.
use super::{Analyzer, LazyLock, Regex, esc};

static CREDIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?is)^\s*(s?printf)\s*\(\s*(?:/\*[^*]*\*/\s*)?esc_html__\s*\(\s*'([^'\\%<>]{0,100}%s[^'\\%<>]{0,100})'\s*,\s*'[a-z0-9_-]+'\s*\)\s*,\s*'<a href="'\s*\.\s*esc_url\s*\(\s*__\s*\(\s*'https://wordpress\.org/?'\s*,\s*'[a-z0-9_-]+'\s*\)\s*\)\s*\.\s*'" rel="nofollow">WordPress</a>'\s*\)\s*;?\s*$"#
).unwrap()
});

// A narrow extension for older patterns such as Twenty Twenty-Two's 404:
// match only a *whole*, quoted-string-to-quoted-string interpolation. The
// result must still match the complete literal array grammar below.
fn project_labels(metadata: &str) -> Option<String> {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"'\s*\.\s*(?:esc_html__\s*\(\s*'([^'"\\<>{}\r\n]{1,200})'\s*,\s*'[a-z0-9_-]+'\s*\)|esc_html_x\s*\(\s*'([^'"\\<>{}\r\n]{1,200})'\s*,\s*'[^'\\]*'\s*,\s*'[a-z0-9_-]+'\s*\)|esc_html\s*\(\s*_x\s*\(\s*'([^'"\\<>{}\r\n]{1,200})'\s*,\s*'[^'\\]*'\s*,\s*'[a-z0-9_-]+'\s*\)\s*\))\s*\.\s*'"#
    ).unwrap()
    });
    let (head, content) = metadata.rsplit_once("'content'")?;
    let mut n = 0;
    let body = LABEL.replace_all(content, |caps: &regex::Captures| {
        n += 1;
        caps.iter()
            .skip(1)
            .flatten()
            .map(|m| esc(m.as_str()))
            .collect::<String>()
    });
    if !(1..=16).contains(&n) {
        return None;
    }
    Some(format!("{head}'content'{body}"))
}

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
        // Only the recognized attribution or static escaped labels are allowed.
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
        let rewritten;
        let cap = if let Some(cap) = CONTENT.captures(metadata) {
            cap
        } else {
            rewritten = project_labels(metadata)?;
            let labels = CONTENT.captures(&rewritten)?;
            if labels.get(2).is_some() {
                return None;
            }
            self.limit("Static labels from an array pattern are kept in the source language, without executing translation functions.");
            labels
        };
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
