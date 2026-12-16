//! Compile only pinned core SVGs and literal catalog fields. This does not
//! execute PHP, process an upload or perform runtime filesystem discovery.
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const ROOT: &str = "wp-includes/images/icon-library";
const MANIFEST: &str = "wp-includes/assets/icon-library-manifest.php";
// SHA-256 over the LF-normalized full 7.2 manifest, then the 91 public
// SVGs in manifest order. Review a new release before changing the digest.
const PIN: &str = "6bd4b85355feaa810f1a80a2575c1969449ef4a4aa6d9122e42cdd3540060b53";

fn literal(path: &str) -> String {
    assert!(fs::symlink_metadata(path).unwrap().is_file());
    super::read(path).replace("\r\n", "\n")
}

fn field<'a>(record: &'a str, name: &str) -> Option<&'a str> {
    record
        .lines()
        .filter_map(|line| line.split_once("=>"))
        .find(|(key, _)| key.trim() == name)
        .map(|(_, value)| {
            value
                .trim()
                .strip_suffix(',')
                .expect("literal manifest field")
        })
}

pub(super) fn compile(out: &Path) {
    for dir in [
        "wp-includes",
        "wp-includes/assets",
        "wp-includes/images",
        ROOT,
    ] {
        assert!(fs::symlink_metadata(dir).unwrap().is_dir());
    }
    let manifest = literal(MANIFEST);
    let mut digest = Sha256::new();
    digest.update(manifest.as_bytes());
    let mut public = Vec::new();
    let (_, entries) = manifest.split_once("\nreturn array(\n").unwrap();
    for record in entries
        .trim_end()
        .strip_suffix("\n);")
        .unwrap()
        .split("\n\t),")
    {
        let record = record.trim();
        if record.is_empty() {
            continue;
        }
        match field(record, "'collections'").unwrap() {
            "array( 'core-admin' )" => continue,
            "array( 'core' )" | "array( 'core', 'core-admin' )" => {}
            _ => panic!("Unexpected WordPress icon collection"),
        }
        let name = record
            .lines()
            .next()
            .unwrap()
            .split_once("=>")
            .unwrap()
            .0
            .trim()
            .trim_matches('\'');
        assert!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        );
        assert_eq!(
            field(record, "'filePath'").unwrap(),
            format!("'{name}.svg'")
        );
        let label = field(record, "'label'")
            .unwrap()
            .strip_prefix("_x( '")
            .unwrap()
            .strip_suffix("', 'icon label' )")
            .unwrap();
        let keywords: Vec<_> = field(record, "'keywords'")
            .map(|list| {
                list.strip_prefix("array( _x( '")
                    .unwrap()
                    .strip_suffix("', 'icon keyword' ) )")
                    .unwrap()
                    .split("', 'icon keyword' ), _x( '")
                    .collect()
            })
            .unwrap_or_default();
        let svg = literal(&format!("{ROOT}/{name}.svg"));
        digest.update(svg.as_bytes());
        public.push(json!({"name":format!("core/{name}"),"collection":"core","label":label,"keywords":keywords,"content":svg}));
    }
    assert_eq!(public.len(), 91);
    assert_eq!(
        format!("{:x}", digest.finalize()),
        PIN,
        "Pinned icon catalog changed"
    );
    fs::write(out.join("icons.json"), serde_json::to_vec(&public).unwrap()).unwrap();
}
