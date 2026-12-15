//! These commands must never open a site, run the candidate or inspect the working directory.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .current_dir(root)
        .env("WP_DATA_DIR", root.join("never-create"))
        .env("WP_ORIGIN", "invalid")
        .env("WP_LISTEN", "invalid")
        .env("WP_SETUP_KEY", "invalid")
        .env("WP_ADMIN_PASSWORD", "dummy-private-setting-not-to-export")
        .args(args)
        .output()
        .unwrap()
}
fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn offline_version_and_usage_do_not_require_a_site() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let build = success(run(root, &["version"]));
    assert_eq!(build["wordpress_reference"], "7.2");
    assert_eq!(build["php_runtime"], false);
    assert!(
        build["target"]
            .as_str()
            .unwrap()
            .contains(std::env::consts::ARCH)
    );
    for args in [
        &["version", "folder"][..],
        &["verify-runtime"],
        &["package-runtime", "one", "two"],
        &["package-runtime", "../invalid"],
    ] {
        assert!(!run(root, args).status.success());
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn package_is_a_fixed_allowlist_and_verifies_against_a_trusted_build() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    for secret in [
        ".env",
        "wp-config.php",
        "site.sqlite",
        "untrusted.wpr.json",
        "backup.sql",
    ] {
        fs::write(root.join(secret), b"not a package input").unwrap();
    }
    let package = root.join("runtime");
    let prepare = || run(root, &["package-runtime", "runtime"]);
    let verify = || run(root, &["verify-runtime", "runtime"]);
    let summary = success(prepare());
    assert_eq!(summary["verified"], true);
    assert_eq!(summary["files"], 7);
    assert_eq!(success(verify()), summary);
    assert!(!prepare().status.success());
    assert!(!root.join("never-create").exists());
    let manifest_path = package.join("manifest.json");
    let bytes = fs::read(&manifest_path).unwrap();
    assert_eq!(
        summary["manifest_sha256"],
        hex::encode(Sha256::digest(&bytes))
    );
    let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(manifest["build"], summary["build"]);
    assert_eq!(manifest["files"].as_object().unwrap().len(), 6);
    assert!(!String::from_utf8_lossy(&bytes).contains("dummy-private-setting-not-to-export"));
    let binary = summary["executable"].as_str().unwrap();
    let mut names = vec![
        binary,
        "Cargo.lock",
        "license.txt",
        "RUNTIME.md",
        "fieldnotes.wpr.json",
        "afterhours.wpr.json",
        "manifest.json",
    ];
    names.sort();
    let mut listing: Vec<_> = fs::read_dir(&package)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    listing.sort();
    assert_eq!(names, listing);
    for name in names.into_iter().filter(|&n| n != "manifest.json") {
        let data = fs::read(package.join(name)).unwrap();
        let digest = hex::encode(Sha256::digest(&data));
        assert_eq!(manifest["files"][name]["sha256"], digest);
        assert_eq!(manifest["files"][name]["bytes"], data.len());
        if name == binary {
            assert_eq!(
                data,
                fs::read(env!("CARGO_BIN_EXE_wordpress-rust")).unwrap()
            );
        }
    }
    fs::create_dir(package.join("extra")).unwrap();
    assert!(!verify().status.success());
    fs::remove_dir(package.join("extra")).unwrap();
    let readme = package.join("RUNTIME.md");
    let original = fs::read(&readme).unwrap();
    let mut altered = original.clone();
    altered[0] ^= 1;
    fs::write(&readme, &altered).unwrap();
    assert!(!verify().status.success());
    // Re-hashing the edited file inside an edited manifest does not establish trust.
    manifest["files"]["RUNTIME.md"]["sha256"] =
        Value::String(hex::encode(Sha256::digest(&altered)));
    let mut forged = serde_json::to_vec_pretty(&manifest).unwrap();
    forged.push(b'\n');
    fs::write(&manifest_path, forged).unwrap();
    assert!(!verify().status.success());
    fs::write(&readme, original).unwrap();
    assert!(!verify().status.success());
    fs::write(&manifest_path, bytes).unwrap();
    fs::rename(package.join(binary), root.join("outside")).unwrap();
    assert!(!verify().status.success());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("outside"), package.join(binary)).unwrap();
        assert!(!verify().status.success());
        std::os::unix::fs::symlink(&package, root.join("alias")).unwrap();
        assert!(
            !run(root, &["package-runtime", "alias/second"])
                .status
                .success()
        );
    }
}
