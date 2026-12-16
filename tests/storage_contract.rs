//! Offline single-site operator drill, native storage and contention.
//! All accounts, URLs and credentials are synthetic; no external services.
mod common;
use common::{BASE, Site};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use wordpress_rust::{db, web::App};

fn command(root: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"));
    cmd.args(args)
        .current_dir(root)
        .env("WP_DATA_DIR", root)
        .env("WP_ORIGIN", BASE)
        .env("WP_SITE", "")
        .env("WP_LISTEN", "127.0.0.1:8787")
        .env_remove("WP_SETUP_KEY")
        .env_remove("WP_RECOVERY_OUTBOX");
    // Verification and recovery are truly offline: these settings must not be read.
    if matches!(
        args.first(),
        Some(&"verify-backup") | Some(&"restore-backup")
    ) {
        cmd.env("WP_DATA_DIR", root.join("not-a-site"))
            .env("WP_SITE", "bad/slug")
            .env("WP_ORIGIN", "invalid")
            .env("WP_LISTEN", "invalid");
    }
    cmd.output().unwrap()
}

fn run(root: &Path, args: &[&str]) -> String {
    let result = command(root, args);
    assert!(
        result.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

fn report(root: &Path, args: &[&str]) -> Value {
    let output = run(root, args);
    for private in [
        "private-note",
        "admin@example.test",
        "private-key",
        "reset_secret",
        "operator-token",
        "main.sqlite",
    ] {
        assert!(!output.contains(private), "{private}");
    }
    serde_json::from_str(&output).unwrap()
}

fn refuse(root: &Path, args: &[&str]) {
    let result = command(root, args);
    assert!(!result.status.success(), "unexpected success: {args:?}");
    assert!(result.stdout.is_empty());
}

fn sum(path: &Path) -> String {
    hex::encode(Sha256::digest(fs::read(path).unwrap()))
}

fn count(db: &Connection, table: &str) -> u64 {
    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[tokio::test]
async fn approved_restore_preserves_content_and_expires_only_the_new_copys_grants() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let post = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({
                "title":"Reading list 🌙","slug":"reading","status":"publish","content":"日本の本"
            }),
        )
        .await
        .expect(201)
        .json();
    let page = site
        .api(
            &admin,
            "POST",
            "pages",
            json!({
                "title":"Hidden","slug":"unshared","status":"private","content":"private-note"
            }),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(
        (post["id"].as_i64(), page["id"].as_i64()),
        (Some(1), Some(2))
    );
    let root = site.temp.path();
    let name = "作業 #1 %2f.sqlite";
    let file = root.join(name);
    {
        let db = site.db();
        db.execute_batch("INSERT INTO app_passwords(uuid,user_id,name,token_hash) VALUES('sample',1,'Local test','private-key');
            INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES (1,'_wpr_reset_hash','reset_secret'),(1,'_wpr_reset_until','9999999999'),(1,'_wpr_network_operator','1'),(1,'locale','ja');
            INSERT INTO post_passwords(post_id,password_hash) VALUES(2,'disabled');
            INSERT INTO post_grants(token_hash,post_id,expires) VALUES('operator-token',2,9999999999);
            INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(2,'custom_entry','private-note');
            CREATE TABLE wxr_objects(source TEXT NOT NULL,kind TEXT NOT NULL,external_id TEXT NOT NULL,local_id INT NOT NULL);
            INSERT INTO wxr_objects VALUES('https://site.example.test','post','9405',1);").unwrap();
    }
    // Pending personal-data consent belongs to a verified session,
    // not to every new copy of the site's content.
    let privacy = "/wp-admin/privacy-requests.php";
    let mut data = json!({"operation":"request","action":"export"});
    for status in [201, 200] {
        let response = site
            .request(
                &admin,
                "POST",
                privacy,
                &[("content-type", "application/json")],
                serde_json::to_vec(&data).unwrap(),
            )
            .await
            .expect(status)
            .json();
        data = json!({"operation":"confirm","action":"export","request_id":response["request_id"]});
    }
    let queue = ["privacy", "requests", "--operator", "1"];
    assert_eq!(report(root, &queue)["requests"][0]["state"], "confirmed");
    let saved = run(root, &["backup", name]);
    let digest = sum(&file);
    assert!(saved.contains(&digest));
    let verify = report(
        root,
        &["verify-backup", name, "--expect", &digest.to_uppercase()],
    );
    assert_eq!(verify["read_only"], true);
    assert_eq!(verify["snapshot"]["schema"], db::SCHEMA_VERSION);
    assert_eq!(verify["snapshot"]["sha256"], digest);
    assert_eq!(verify["snapshot"]["root_site"], true);
    assert_eq!(verify["snapshot"]["catalog"]["posts"], 2);
    assert_eq!(
        verify["snapshot"]["expire_on_restore"],
        json!({"sessions":1,"application_passwords":1,"post_grants":1,"reset_markers":2,"network_roles":1,"network_memberships":0})
    );
    let destination = "復元 1";
    let path = root.join(destination);
    let plan = report(root, &["restore-backup", name, destination]);
    assert_eq!(
        plan,
        report(root, &["restore-backup", name, destination, "--dry-run"])
    );
    let hash = plan["plan_sha256"].as_str().unwrap();
    assert_eq!(hash.len(), 64);
    assert_eq!(plan["dry_run"], true);
    assert_eq!(plan["source"], verify["snapshot"]);
    refuse(
        root,
        &["restore-backup", name, destination, "--apply", "wrong"],
    );
    refuse(root, &["restore-backup", name, "other", "--apply", hash]);
    assert!(!path.exists() && !root.join("other").exists());
    let outcome = report(
        root,
        &["restore-backup", name, destination, "--apply", hash],
    );
    assert_eq!(outcome["dry_run"], false);
    assert_eq!(outcome["restored"]["catalog"], plan["source"]["catalog"]);
    assert_ne!(outcome["restored"]["sha256"], digest);
    assert_eq!(
        outcome["restored"]["sha256"],
        sum(&path.join("main.sqlite"))
    );
    assert!(
        outcome["restored"]["expire_on_restore"]
            .as_object()
            .unwrap()
            .values()
            .all(|v| v == 0)
    );
    assert!(!root.join("not-a-site").exists());
    assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
    assert_eq!(sum(&file), digest);
    assert_eq!(report(root, &["verify-backup", name]), verify);
    assert_eq!(count(&site.db(), "sessions"), 1);
    refuse(
        root,
        &["restore-backup", name, destination, "--apply", hash],
    );
    assert_eq!(
        outcome["restored"]["sha256"],
        sum(&path.join("main.sqlite"))
    );
    assert!(run(&path, &["check"]).contains("Database OK"));
    assert_eq!(report(root, &queue)["requests"][0]["state"], "confirmed");
    assert_eq!(report(&path, &queue)["requests"], json!([]));
    let db = db::open(&path.join("main.sqlite"), false).unwrap();
    assert_eq!(count(&db, "post_passwords"), 1);
    assert_eq!(count(&db, "wxr_objects"), 1);
    assert_eq!(
        count(
            &db,
            "wp_usermeta WHERE meta_key='locale' AND meta_value='ja'"
        ),
        1
    );
    assert_eq!(count(&db, "wp_postmeta WHERE meta_value='private-note'"), 1);
    drop(db);
    // A clean router reopens the recovered directory, not the live source.
    site.router = App::new(path, BASE, None).unwrap().router();
    assert!(
        site.visit("/reading/")
            .await
            .expect(200)
            .text()
            .contains("日本の本")
    );
    site.visit("/unshared/").await.expect(404);
    let denied = site.api(&admin, "GET", "users/me", Value::Null).await;
    assert!(matches!(denied.status, 401 | 403));
    let fresh = site.admin().await;
    let history = site
        .request(&fresh, "GET", privacy, &[], vec![])
        .await
        .expect(200)
        .json();
    assert_eq!(history["requests"][0]["state"], "expired");
    assert_eq!(
        site.api(&fresh, "GET", "users/me", Value::Null)
            .await
            .expect(200)
            .json()["id"],
        1
    );
    assert!(
        site.api(&fresh, "GET", "pages/2?context=edit", Value::Null)
            .await
            .expect(200)
            .text()
            .contains("private-note")
    );
    assert_eq!(sum(&file), digest);
}

#[test]
fn verification_refuses_incomplete_stale_or_ambiguous_inputs() {
    let site = Site::new(true);
    let dir = site.temp.path();
    let name = "closed.sqlite";
    run(dir, &["backup", name]);
    let hash = sum(&dir.join(name));
    refuse(dir, &["backup", name]);
    refuse(dir, &["backup", "extra", "argument"]);
    refuse(dir, &["backup", "../elsewhere"]);
    refuse(dir, &["verify-backup", name, "--expect", &"0".repeat(64)]);
    refuse(dir, &["verify-backup", name, "--bogus"]);
    refuse(dir, &["restore-backup", name, "unused", "--apply"]);
    refuse(
        dir,
        &["restore-backup", name, "unused", "--dry-run", "extra"],
    );
    refuse(dir, &["restore-backup", name, ".."]);
    assert!(!dir.join("extra").exists() && !dir.join("unused").exists());
    let plan = report(dir, &["restore-backup", name, "new"]);
    let reviewed = plan["plan_sha256"].as_str().unwrap();
    for suffix in ["-wal", "-shm", "-journal"] {
        let other = format!("open{suffix}");
        let copy = dir.join(&other);
        fs::copy(dir.join(name), &copy).unwrap();
        let sentinel = dir.join(format!("{other}{suffix}"));
        fs::write(&sentinel, b"busy").unwrap();
        refuse(dir, &["verify-backup", &other]);
        refuse(dir, &["restore-backup", &other, "new"]);
        assert_eq!(sum(&copy), hash);
        assert_eq!(fs::read(sentinel).unwrap(), b"busy");
    }
    fs::write(dir.join("reserve-journal"), b"busy").unwrap();
    refuse(dir, &["backup", "reserve"]);
    assert!(!dir.join("reserve").exists());
    fs::write(dir.join("partial"), b"incomplete").unwrap();
    refuse(dir, &["verify-backup", "partial"]);
    for (other, sql) in [
        ("old", "PRAGMA user_version=3"),
        ("future", "PRAGMA user_version=999"),
        ("missing", "DROP TABLE media_sizes"),
        ("index", "DROP INDEX post_page_names"),
        ("modified", "ALTER TABLE revisions ADD COLUMN custom TEXT"),
        ("view", "CREATE VIEW extra AS SELECT 1"),
        (
            "orphan",
            "PRAGMA foreign_keys=OFF; INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(99,'note','not a member')",
        ),
    ] {
        let copy = dir.join(other);
        fs::copy(dir.join(name), &copy).unwrap();
        Connection::open(&copy).unwrap().execute_batch(sql).unwrap();
        let before = sum(&copy);
        refuse(dir, &["verify-backup", other]);
        refuse(dir, &["restore-backup", other, "new"]);
        assert_eq!(sum(&copy), before);
    }
    assert_eq!(sum(&dir.join(name)), hash);
    let db = Connection::open(dir.join(name)).unwrap();
    db::set(&db, "blogname", "different").unwrap();
    drop(db);
    refuse(dir, &["restore-backup", name, "new", "--apply", reviewed]);
    refuse(dir, &["verify-backup", name, "--expect", &hash]);
    assert_ne!(
        report(dir, &["restore-backup", name, "new"])["plan_sha256"],
        reviewed
    );
    assert!(!dir.join("new").exists());
}

#[test]
fn archived_sites_or_subsites_cannot_be_silently_promoted_to_a_root() {
    let site = Site::new(true);
    let root = site.temp.path();
    db::set(&site.db(), "_wpr_network_archived", "1").unwrap();
    run(root, &["backup", "archived"]);
    assert_eq!(
        report(root, &["verify-backup", "archived"])["snapshot"]["archived"],
        true
    );
    refuse(root, &["restore-backup", "archived", "new"]);
    let db = site.db();
    db::set(&db, "_wpr_network_archived", "0").unwrap();
    for key in ["home", "siteurl"] {
        db::set(&db, key, &format!("{BASE}/sites/second")).unwrap();
    }
    drop(db);
    run(root, &["backup", "subsite"]);
    assert_eq!(
        report(root, &["verify-backup", "subsite"])["snapshot"]["root_site"],
        false
    );
    refuse(root, &["restore-backup", "subsite", "new"]);
    assert!(!root.join("new").exists());
}

#[test]
fn online_backup_excludes_incomplete_writes_and_rollback_is_consistent() {
    let site = Site::new(true);
    let source = site.db();
    let root = site.temp.path();
    source.execute_batch("INSERT INTO wp_posts(ID,post_type,post_author,post_name,post_title) VALUES (6,'post',1,'minutes','committed');
        BEGIN IMMEDIATE;
        UPDATE wp_posts SET post_title='not committed' WHERE ID=6;
        INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(6,'private','uncommitted');").unwrap();
    run(root, &["backup", "consistent"]);
    let copy = Connection::open(root.join("consistent")).unwrap();
    assert_eq!(count(&copy, "wp_posts WHERE post_title='committed'"), 1);
    assert_eq!(count(&copy, "wp_postmeta WHERE meta_key='private'"), 0);
    assert_eq!(
        count(&source, "wp_posts WHERE post_title='not committed'"),
        1
    );
    assert_eq!(count(&source, "wp_postmeta WHERE meta_key='private'"), 1);
    drop(copy);
    // Closing a writer without COMMIT must not leave a half-change.
    drop(source);
    let reopened = site.db();
    assert_eq!(count(&reopened, "wp_posts WHERE post_title='committed'"), 1);
    assert_eq!(count(&reopened, "wp_postmeta WHERE meta_key='private'"), 0);
    assert!(
        !reopened
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .exists([])
            .unwrap()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn competing_versioned_writes_commit_exactly_once_and_reopen_coherently() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let initial = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"初版","slug":"journal","content":"initial","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let before = count(&site.db(), "revisions WHERE post_id=1");
    assert_eq!(initial["id"], 1);
    // Parallel requests share a version but update two fields as one operation.
    let attempts =
        futures_util::future::join_all((0..6).map(|n| {
            site.api(
        &admin,"POST","posts/1",
        json!({"title":format!("新稿 {n}"),"content":format!("from writer {n}"),"version":1})
    )
        }))
        .await;
    let mut winner = None;
    for (index, attempt) in attempts.iter().enumerate() {
        if attempt.status == 200 {
            assert!(winner.replace(index).is_none())
        } else {
            attempt.expect(409);
        }
    }
    let winner = winner.unwrap();
    site.reset_server();
    let after = site
        .api(&admin, "GET", "posts/1?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(after["title"]["raw"], format!("新稿 {winner}"));
    assert_eq!(after["content"]["raw"], format!("from writer {winner}"));
    assert_eq!(after["version"], 2);
    assert_eq!(count(&site.db(), "revisions WHERE post_id=1"), before + 1);
    assert!(
        site.visit("/journal/")
            .await
            .expect(200)
            .text()
            .contains(&format!("from writer {winner}"))
    );
}

#[test]
fn upgrading_v3_reports_and_persists_the_current_schema_without_overwriting_prior_state() {
    let site = Site::new(true);
    let dir = site.temp.path();
    let db = site.db();
    db.execute_batch("ALTER TABLE revisions DROP COLUMN footnotes; PRAGMA user_version=3;")
        .unwrap();
    drop(db);
    refuse(dir, &["check"]);
    let output = run(dir, &["upgrade-db", "prior-v3"]);
    assert!(output.contains(&format!("version {}.", db::SCHEMA_VERSION)));
    let prior = Connection::open(dir.join("prior-v3")).unwrap();
    let version = |db: &Connection| {
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(
        (version(&prior), version(&site.db())),
        (3, db::SCHEMA_VERSION)
    );
    assert!(prior.prepare("SELECT footnotes FROM revisions").is_err());
    drop(prior);
    refuse(dir, &["verify-backup", "prior-v3"]);
    run(dir, &["backup", "current"]);
    assert_eq!(
        report(dir, &["verify-backup", "current"])["snapshot"]["schema"],
        db::SCHEMA_VERSION
    );
}

#[cfg(unix)]
#[test]
fn local_only_private_mode_and_no_symlink_traversal() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let site = Site::new(true);
    let root = site.temp.path();
    run(root, &["backup", "closed.db"]);
    let path = root.join("closed.db");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    symlink(&path, root.join("linked.db")).unwrap();
    symlink(root, root.join("linked-dir")).unwrap();
    refuse(root, &["verify-backup", "linked.db"]);
    refuse(root, &["backup", "linked-dir/new.db"]);
    refuse(root, &["restore-backup", "closed.db", "linked-dir/new"]);
    let plan = report(root, &["restore-backup", "closed.db", "local"]);
    run(
        root,
        &[
            "restore-backup",
            "closed.db",
            "local",
            "--apply",
            plan["plan_sha256"].as_str().unwrap(),
        ],
    );
    for name in ["local", "local/main.sqlite"] {
        assert_eq!(
            fs::metadata(root.join(name)).unwrap().permissions().mode() & 0o077,
            0
        );
    }
}
