//! Small, deterministic ZIP32 writer for portable theme projections only.
//! Nothing is extracted to disk. The fixed path list excludes arbitrary files.
use crate::error::{Fault, Result};
use flate2::Crc;
use std::collections::BTreeMap;

fn shorts(dst: &mut Vec<u8>, values: &[u16]) {
    for v in values {
        dst.extend_from_slice(&v.to_le_bytes());
    }
}
fn longs(dst: &mut Vec<u8>, values: &[u32]) {
    for v in values {
        dst.extend_from_slice(&v.to_le_bytes());
    }
}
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
    let count = files.len() as u16;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (key, body) in files {
        if !allowed(&key) || body.len() > 1024 * 1024 {
            return Err(Fault::conflict("Invalid theme archive entry."));
        }
        // A fixed prefix avoids Windows device names and native slug collisions.
        let path = format!("wpr-{slug}/{key}");
        if path.len() > 160
            || out.len() + central.len() + body.len() + 2 * path.len() + 76 + 22 > 4 * 1024 * 1024
        {
            return Err(Fault::conflict("Theme archive exceeds its size limit."));
        }
        let offset = out.len() as u32;
        let size = body.len() as u32;
        let mut crc = Crc::new();
        crc.update(body.as_bytes());
        // Version 2.0, UTF-8, STORE, fixed DOS timestamp 1980-01-01.
        let mut fields = Vec::with_capacity(26);
        shorts(&mut fields, &[20, 0x0800, 0, 0, 0x21]);
        longs(&mut fields, &[crc.sum(), size, size]);
        shorts(&mut fields, &[path.len() as u16, 0]);
        longs(&mut out, &[0x04034b50]);
        out.extend_from_slice(&fields);
        out.extend_from_slice(path.as_bytes());
        out.extend_from_slice(body.as_bytes());
        longs(&mut central, &[0x02014b50]);
        shorts(&mut central, &[20]);
        central.extend_from_slice(&fields);
        shorts(&mut central, &[0, 0, 0]);
        longs(&mut central, &[0, offset]);
        central.extend_from_slice(path.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    longs(&mut out, &[0x06054b50]);
    shorts(&mut out, &[0, 0, count, count]);
    longs(&mut out, &[central.len() as u32, start]);
    shorts(&mut out, &[0]);
    Ok(out)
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
