//! Whitelist and budget for portable theme projections only.
use crate::error::{Fault, Result};
use std::collections::BTreeMap;

fn allowed(key: &str) -> bool {
    matches!(
        key,
        "style.css"
            | "theme.json"
            | "license.txt"
            | "NOTICE.txt"
            | "wpr-export.json"
            | "parts/header.html"
            | "parts/footer.html"
    ) || key
        .strip_prefix("templates/")
        .and_then(|name| name.strip_suffix(".html"))
        .is_some_and(|name| crate::layouts::supported(false, name))
}
pub(super) fn build(slug: &str, files: BTreeMap<String, String>) -> Result<Vec<u8>> {
    if !super::super::valid_slug(slug) || !(1..=32).contains(&files.len()) {
        return Err(Fault::conflict("Invalid theme archive."));
    }
    if files
        .iter()
        .any(|(key, body)| !allowed(key) || body.len() > 1024 * 1024)
    {
        return Err(Fault::conflict("Invalid theme archive entry."));
    }
    // The fixed prefix prevents Windows device-name and native slug collisions.
    crate::archive::store(
        files
            .iter()
            .map(|(key, body)| (format!("wpr-{slug}/{key}"), body.as_bytes())),
        4 * 1024 * 1024,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_paths_and_bounded_files_only() {
        for key in [
            "../x",
            "templates/../header.html",
            "parts/index.html",
            "templates/index.html/extra",
            "style.php",
            "templates/front.html",
            "data.json",
        ] {
            assert!(build("paper", BTreeMap::from([(key.into(), String::new())])).is_err());
        }
        for slug in ["", "../site", "a/b", r"c:\folder", "a.", "name "] {
            assert!(build(slug, BTreeMap::from([("style.css".into(), String::new())])).is_err());
        }
        let one_mib = "a".repeat(1024 * 1024);
        assert!(
            build(
                "paper",
                BTreeMap::from([("style.css".into(), format!("{one_mib}!"))])
            )
            .is_err()
        );
        let too_big = ["style.css", "theme.json", "NOTICE.txt", "license.txt"]
            .into_iter()
            .map(|s| (s.to_string(), one_mib.clone()))
            .collect();
        assert!(build("paper", too_big).is_err());
    }
}
