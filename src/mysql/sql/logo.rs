//! Projection only: never retain a theme modification array, activate a
//! source stylesheet, or infer an attachment from the destination's IDs.
use super::{Fields, Row};
use crate::mysql::widgets::data;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Source {
    sheet: Option<String>,
    ambiguous: bool,
    explicit: bool,
    // A missing key is distinct from an invalid or ambiguous document.
    choices: BTreeMap<String, Result<Option<String>, ()>>,
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

impl Source {
    pub(super) fn visit(&mut self, row: &Row) {
        let value = row.text("option_value");
        match row.text("option_name") {
            "site_logo" => self.explicit = true,
            "stylesheet" => {
                if self.sheet.is_some() || !valid_name(value) {
                    self.ambiguous = true;
                } else {
                    self.sheet = Some(value.to_owned());
                }
            }
            name => {
                if let Some(theme) = name.strip_prefix("theme_mods_")
                    && valid_name(theme)
                {
                    if self.choices.len() >= 512 {
                        self.ambiguous = true;
                        return;
                    }
                    self.choices
                        .entry(theme.to_owned())
                        .and_modify(|v| *v = Err(()))
                        .or_insert_with(|| data::logo(value).map(|id| id.map(str::to_owned)));
                }
            }
        }
    }
    pub(super) fn resolve(mut self) -> Option<String> {
        if self.explicit || self.choices.is_empty() {
            return None;
        }
        if self.ambiguous {
            return Some(String::new());
        }
        // Absence of a stylesheet cannot establish an active source theme.
        self.choices
            .remove(&self.sheet?)?
            .unwrap_or_else(|()| Some(String::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(values: &[(&str, &str)]) -> Option<String> {
        let mut collected = Source::default();
        for (name, value) in values {
            collected.visit(&Row::from([
                ("option_name", name.to_string()),
                ("option_value", value.to_string()),
            ]));
        }
        collected.resolve()
    }

    #[test]
    fn isolated_scalar_lookup_requires_one_active_source_and_respects_an_explicit_zero() {
        let current = ("stylesheet", "Child_2025");
        let row = (
            "theme_mods_Child_2025",
            r#"a:2:{s:3:"字";s:3:"和";s:11:"custom_logo";i:72;}"#,
        );
        let inactive = ("theme_mods_parent", r#"a:1:{s:11:"custom_logo";i:6;}"#);
        assert_eq!(review(&[row, inactive, current]).as_deref(), Some("72"));
        assert_eq!(review(&[current, row, ("site_logo", "0")]), None);
        assert_eq!(review(&[("site_logo", ""), current, row]), None);
        assert_eq!(review(&[current, inactive]), None);
        assert_eq!(review(&[row, inactive]), None);
        assert_eq!(review(&[current, row, row]).as_deref(), Some(""));
        assert_eq!(
            review(&[row, current, ("stylesheet", "parent"), inactive]).as_deref(),
            Some("")
        );
        assert_eq!(review(&[current, (row.0, "a:0:{}")]), None);
        for raw in [
            r#"a:1:{s:11:"custom_logo";b:1;}"#,
            r#"a:1:{s:11:"custom_logo";s:2:"06";}"#,
            r#"a:1:{s:11:"custom_logo";i:-1;}"#,
            r#"a:2:{s:11:"custom_logo";i:6;s:11:"custom_logo";i:3;}"#,
            r#"a:1:{s:11:"custom_logo";i:6;}extra"#,
            r#"a:1:{s:11:"custom_logo";a:0:{}}"#,
            r#"a:1:{s:11:"custom_logo";N;}"#,
        ] {
            assert_eq!(review(&[current, (row.0, raw)]).as_deref(), Some(""));
        }
    }
}
