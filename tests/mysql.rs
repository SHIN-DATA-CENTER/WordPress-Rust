mod common;
use common::*;
use serde_json::Value;
use std::process::Command;
use wordpress_rust::{
    db,
    mysql::{self, Options},
    posts, terms,
};

const FIXTURE: &str = include_str!("fixtures/wordpress-7.2.sql");
fn count(s: &Site, stmt: &str) -> i64 {
    s.db().query_row(stmt, [], |r| r.get(0)).unwrap()
}
#[tokio::test]
async fn cli_import_rolls_back_then_preserves_relationships_and_serves_the_new_site() {
    let site = Site::new(true);
    let root = site.temp.path();
    let file = root.join("data.sql");
    std::fs::write(&file, FIXTURE).unwrap();
    let uploads = root.join("uploads");
    std::fs::create_dir_all(uploads.join("2026/11")).unwrap();
    image::RgbImage::new(120, 80)
        .save(uploads.join("2026/11/cover.png"))
        .unwrap();
    let run = |dry: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"));
        cmd.env("WP_DATA_DIR", root)
            .env("WP_ORIGIN", BASE)
            .env_remove("WP_SITE")
            .arg("import-mysql")
            .arg(&file)
            .args(["--prefix", "lab_", "--settings", "--uploads"])
            .arg(&uploads);
        if dry {
            cmd.arg("--dry-run");
        }
        let result = cmd.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let dry = run(true);
    assert_eq!(dry["content"]["created"], 5);
    assert_eq!(dry["content"]["dry_run"], true);
    assert_eq!(dry["content"]["images_created"], 1);
    assert_eq!(dry["revisions"], 1);
    assert_eq!(count(&site, "SELECT COUNT(*) FROM wp_posts"), 0);
    assert_eq!(count(&site, "SELECT COUNT(*) FROM revisions"), 0);
    assert_eq!(
        db::opt(&site.db(), "blogname", "").unwrap(),
        "Testing & Notes"
    );
    let imported = run(false);
    assert_eq!(imported["content"]["protected_made_private"], 1);
    assert_eq!(imported["content"]["comments_created"], 2);
    assert_eq!(imported["ignored_inserts"], 2);
    assert_eq!(imported["ignored_transient_posts"], 1);
    assert_eq!(imported["discarded_options"], 2);
    assert_eq!(imported["unsupported_settings"], serde_json::json!([]));
    assert_eq!(
        count(
            &site,
            "SELECT COUNT(*) FROM wp_users WHERE user_pass='!disabled-wxr' AND role='subscriber'"
        ),
        1
    );
    assert_eq!(
        count(
            &site,
            "SELECT COUNT(*) FROM wp_comments WHERE comment_parent<>0 AND user_id IS NOT NULL"
        ),
        1
    );
    let db = site.db();
    assert_eq!(db::opt(&db, "home", "").unwrap(), BASE);
    assert_eq!(db::opt(&db, "users_can_register", "").unwrap(), "0");
    assert_eq!(db::opt(&db, "blogname", "").unwrap(), "テスト移行 & Notes");
    assert_eq!(db::opt(&db, "posts_per_page", "").unwrap(), "23");
    assert_eq!(db::opt(&db, "posts_per_rss", "").unwrap(), "5");
    assert_eq!(db::opt(&db, "rss_use_excerpt", "").unwrap(), "1");
    let term = terms::by_slug(&db, "category", "books").unwrap().unwrap();
    assert_eq!(
        db::opt(&db, "default_category", "").unwrap(),
        term.to_string()
    );
    assert_eq!(terms::relationships(&db, 4, "category").unwrap(), [term]);
    let p = posts::by_id(&db, 4).unwrap();
    assert!(
        p.sticky
            && p.content.contains("Alice's bookshelf.")
            && p.content
                .contains("127.0.0.1:8787/wp-content/uploads/cover-")
    );
    assert_eq!(p.featured, 6);
    let home = site.visit("/").await.expect(200).text();
    assert!(home.contains("Imported pattern") && home.contains("本棚"));
    assert!(!home.contains("Hidden text"));
    site.visit("/2026/bookshelf/").await.expect(200);
    site.visit("/2026/protected/").await.expect(404);
    let client = site.admin().await;
    let rev = site
        .api(&client, "GET", "posts/4/revisions", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(rev[0]["title"]["raw"], "Earlier chapter");
    let again = mysql::import(
        &db,
        BASE,
        FIXTURE,
        &Options {
            prefix: Some("lab_"),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(again.skipped_existing_revisions, 1);
    assert_eq!(again.content.skipped_existing, 5);
    assert_eq!(count(&site, "SELECT COUNT(*) FROM wp_posts"), 5);
}
#[tokio::test]
async fn existing_ids_are_never_overwritten_and_pattern_references_follow_their_records() {
    let s = Site::new(false);
    let db = s.db();
    let mut opts = Options {
        settings: true,
        prefix: Some("lab_"),
        ..Default::default()
    };
    assert!(mysql::import(&db, BASE, FIXTURE, &opts).is_err());
    opts.settings = false;
    let r = mysql::import(&db, BASE, FIXTURE, &opts).unwrap();
    assert!(r.content.remapped_block_ids >= 3);
    assert_eq!(r.content.missing_block_ids, 0);
    assert_eq!(posts::by_id(&db, 1).unwrap().slug, "hello-world");
    let pattern = posts::by_slug(&db, "home").unwrap();
    assert!(!pattern.content.contains(r#""ref":1}"#));
    let html = s.visit("/home/").await.expect(200).text();
    assert!(html.contains("Imported pattern"));
    assert!(!html.contains("Welcome to WordPress."));
}
#[test]
fn a_malformed_or_incomplete_dump_does_not_partially_modify_the_site() {
    let s = Site::new(true);
    let db = s.db();
    let opt = Options {
        prefix: Some("lab_"),
        ..Default::default()
    };
    for dump in [
        FIXTURE.replace("post_password", "other_column"),
        FIXTURE.replace(
            "07:00:00',0,'https://old.example.test/?page_id=2",
            "07:00:00',2,'https://old.example.test/?page_id=2",
        ),
        format!("{FIXTURE} INSERT INTO lab_posts (ID) VALUES (1),"),
    ] {
        assert!(mysql::import(&db, BASE, &dump, &opt).is_err());
        assert_eq!(count(&s, "SELECT COUNT(*) FROM wp_posts"), 0);
        assert_eq!(count(&s, "SELECT COUNT(*) FROM wp_users"), 1);
    }
}
