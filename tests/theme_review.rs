mod common;
use common::Site;
use serde_json::{Value, json};
use std::{fs, path::Path};
use wordpress_rust::{
    auth, db,
    themes::{self, Package},
};

const START: &str = include_str!("../themes/dist/fieldnotes.wpr.json");
fn command(s: &Site, op: &str, target: &str, flags: &[&str]) -> bool {
    let args: Vec<_> = std::iter::once(op)
        .chain([target])
        .chain(flags.iter().copied())
        .map(str::to_owned)
        .collect();
    themes::command(&s.db(), &args).is_ok()
}
#[test]
fn normalized_identity_ignores_wire_spacing_but_never_script_changes() {
    let raw: Value = serde_json::from_str(START).unwrap();
    let package = Package::parse(START).unwrap();
    let review = package.review().unwrap();
    assert_eq!(
        review["revision"],
        Package::parse(&raw.to_string()).unwrap().review().unwrap()["revision"]
    );
    assert_eq!(
        review["browser_script"]["sha256"],
        auth::digest(raw["script"].as_str().unwrap())
    );
    assert_eq!(review["patterns"][0]["name"], "fieldnotes/field-report");
    assert_eq!(review["patterns"][0]["placeholders"], 0);
    assert!(review.get("script").is_none() && review.get("style").is_none());
    let mut update = raw.clone();
    update["script"] = json!("/* Different build. No code execution during review. */");
    let after = Package::parse(&update.to_string())
        .unwrap()
        .review()
        .unwrap();
    assert_ne!(review["revision"], after["revision"]);
    assert_ne!(review["browser_script"], after["browser_script"]);
    assert_eq!(review["stylesheet"], after["stylesheet"]);
    assert!(!after.to_string().contains("Different build."));
}

#[test]
fn checked_replacement_and_activation_preserve_rollback_on_mismatch() {
    let s = Site::new(true);
    let base = s.temp.path().join("fieldnotes.wpr.json");
    fs::write(&base, START).unwrap();
    let file = base.to_str().unwrap();
    let get = || {
        Package::from_review_file(&base).unwrap().review().unwrap()["revision"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = get();
    let one = ["--expect-revision", &first];
    assert!(command(&s, "install", file, &one));
    assert!(command(&s, "activate", "fieldnotes", &one));
    let mut alt: Value = serde_json::from_str(START).unwrap();
    alt["version"] = json!("2.0");
    fs::write(&base, alt.to_string()).unwrap();
    let second = get();
    let two = ["--expect-revision", &second];
    assert!(!command(
        &s,
        "install",
        file,
        &["--replace", "--expect-revision", &first]
    ));
    assert!(!command(&s, "install", file, &two));
    assert_eq!(
        db::opt(&s.db(), "wpr_theme_backup:fieldnotes", "").unwrap(),
        ""
    );
    assert!(command(&s, "activate", "paper", &[]));
    assert!(command(
        &s,
        "install",
        file,
        &["--expect-revision", &second, "--replace"]
    ));
    assert!(!command(&s, "activate", "fieldnotes", &one));
    assert_eq!(themes::active(&s.db()).unwrap().slug, "paper");
    assert!(command(&s, "activate", "fieldnotes", &two));
    assert!(command(&s, "rollback", "fieldnotes", &[]));
    assert!(command(&s, "activate", "fieldnotes", &one));
    for args in [
        vec!["--expect-revision"],
        vec!["--expect-revision", "short"],
        vec!["--unexpected"],
        vec!["--replace", "--replace"],
        vec!["--expect-revision", &first, "--expect-revision", &first],
    ] {
        assert!(!command(&s, "install", file, &args));
        assert!(!command(&s, "activate", "fieldnotes", &args));
    }
    assert!(!command(&s, "activate", "paper", &one));
    assert!(command(&s, "activate", "fieldnotes", &one));
}

#[test]
fn review_requires_a_direct_regular_file_and_never_uses_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("theme.wpr.json");
    let sub = dir.path().join("scripts");
    fs::create_dir(&sub).unwrap();
    fs::write(&base, START).unwrap();
    assert!(Package::from_review_file(&base).is_ok());
    assert!(Package::from_review_file(dir.path()).is_err());
    assert!(Package::from_review_file(&sub.join(Path::new("../theme.wpr.json"))).is_err());
    #[cfg(unix)]
    {
        let alias = dir.path().join("alias.wpr.json");
        std::os::unix::fs::symlink(&base, &alias).unwrap();
        assert!(Package::from_review_file(&alias).is_err());
    }
}
