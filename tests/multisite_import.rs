mod common;
use common::{BASE, Site};
use serde_json::Value;
use std::{fs, path::Path, process::Command};
use wordpress_rust::db;

const INPUT: &str = include_str!("fixtures/multisite-selection.sql");

fn command(s: &Site, cmd: &str, file: &Path, flags: &[&str], success: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"));
    child
        .env("WP_DATA_DIR", s.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .env_remove("WP_SETUP_KEY")
        .arg(cmd);
    if cmd != "import-mysql" {
        child.arg("mysql");
    }
    let output = child
        .arg(file)
        .args(["--prefix", "lab_"])
        .args(flags)
        .output()
        .unwrap();
    let out = String::from_utf8(output.stdout).unwrap();
    let err = String::from_utf8(output.stderr).unwrap();
    for sentinel in [
        "discard-global",
        "Only main",
        "Garden reader",
        "Garden author",
        "not-a-person",
        "not-a-password",
        "Private inventory",
        "never-selected",
        "not for import",
        "no-mail",
        "Not shared",
    ] {
        assert!(!out.contains(sentinel) && !err.contains(sentinel));
    }
    assert_eq!(
        output.status.success(),
        success,
        "{cmd} {flags:?}: {err}, {out}"
    );
    if success {
        serde_json::from_str(&out).unwrap()
    } else {
        assert!(out.is_empty());
        Value::Null
    }
}
fn write(s: &Site, input: &str) -> std::path::PathBuf {
    let p = s.temp.path().join("selected.sql");
    fs::write(&p, input).unwrap();
    p
}
fn count(s: &Site, sql: &str) -> i64 {
    s.db().query_row(sql, [], |r| r.get(0)).unwrap()
}
fn clean(s: &Site) {
    assert_eq!(count(s, "SELECT COUNT(*) FROM wp_users"), 1);
    assert_eq!(count(s, "SELECT COUNT(*) FROM wp_posts"), 0);
    assert_eq!(
        count(
            s,
            "SELECT COUNT(*) FROM sqlite_schema WHERE name='wxr_objects'"
        ),
        0
    );
}
fn proof(item: &Value) -> &str {
    let token = item["blog_plan_sha256"].as_str().unwrap();
    assert_eq!(token.len(), 64);
    token
}

#[tokio::test]
async fn a_reviewed_blog_uses_only_referenced_local_bylines_and_retries_safely() {
    let s = Site::new(true);
    let file = write(&s, INPUT);
    let args = ["--blog-id", "3", "--settings", "--source-permalinks"];
    let preview = command(&s, "import-mysql", &file, &args, true);
    assert_eq!(preview["network_referenced_users"], 2);
    assert_eq!(preview["content"]["dry_run"], true);
    assert_eq!(preview["content"]["authors_disabled"], 2);
    assert_eq!(preview["content"]["created"], 2);
    assert_eq!(preview["content"]["publish_status"], 1);
    assert_eq!(preview["content"]["comments_created"], 1);
    assert_eq!(
        proof(&preview),
        proof(&command(
            &s,
            "import-mysql",
            &file,
            &[&args[..], &["--dry-run"]].concat(),
            true
        ))
    );
    clean(&s);
    let apply = [&args[..], &["--apply-blog", proof(&preview)]].concat();
    let other = Site::new(true);
    command(&other, "import-mysql", &file, &apply, false);
    clean(&other);
    command(
        &s,
        "import-mysql",
        &file,
        &["--blog-id", "1", "--apply-blog", proof(&preview)],
        false,
    );
    command(
        &s,
        "import-mysql",
        &file,
        &["--blog-id", "3", "--apply-blog", proof(&preview)],
        false,
    );
    write(&s, &INPUT.replace("Garden notice", "New title"));
    command(&s, "import-mysql", &file, &apply, false);
    clean(&s);
    write(&s, INPUT);
    let done = command(&s, "import-mysql", &file, &apply, true);
    assert_eq!(proof(&done), proof(&preview));
    assert_eq!(done["content"]["dry_run"], false);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM wp_users"), 3);
    assert_eq!(
        count(
            &s,
            "SELECT COUNT(*) FROM wp_users WHERE role='subscriber' AND user_pass='!disabled-wxr'"
        ),
        2
    );
    assert_eq!(
        count(
            &s,
            "SELECT COUNT(*) FROM wp_usermeta WHERE meta_key='wxr_email' AND meta_value<>''"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT COUNT(*) FROM wp_usermeta WHERE meta_key LIKE '%capabilities'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT COUNT(*) FROM wp_comments c JOIN wp_users u ON u.ID=c.user_id WHERE u.display_name='Garden reader'"
        ),
        1
    );
    assert_eq!(
        count(
            &s,
            "SELECT COUNT(*) FROM wp_posts p JOIN wp_users u ON u.ID=p.post_author WHERE u.display_name='Garden author'"
        ),
        2
    );
    assert_eq!(db::opt(&s.db(), "blogname", "").unwrap(), "Garden journal");
    let page = s.visit("/notice/").await.expect(200).text();
    assert!(
        page.contains("Garden news")
            && page.contains("Garden author")
            && !page.contains("Root content only")
    );
    s.visit("/seeds/").await.expect(404);
    let audit = command(
        &s,
        "audit-import",
        &file,
        &[&args[..], &["--public-paths", "--strict"]].concat(),
        true,
    );
    assert_eq!(audit["needs_review"], false);
    assert_eq!(audit["mysql"]["network_referenced_users"], 2);
    let retry = command(&s, "import-mysql", &file, &["--blog-id", "3"], true);
    assert_eq!(retry["content"]["skipped_existing"], 2);
    assert_eq!(retry["content"]["created"], 0);
    command(
        &s,
        "import-mysql",
        &file,
        &["--blog-id", "3", "--apply-blog", proof(&retry)],
        true,
    );
    assert_eq!(count(&s, "SELECT COUNT(*) FROM wp_users"), 3);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM wp_comments"), 1);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM wp_posts"), 2);
    let redirects = command(
        &s,
        "import-redirects",
        &file,
        &["--blog-id", "3", "--dry-run"],
        true,
    );
    assert_eq!(redirects["dry_run"], true);
    let comments = command(
        &s,
        "import-comments",
        &file,
        &["--blog-id", "3", "--dry-run"],
        true,
    );
    assert_eq!(comments["counts"]["existing"], 1);
    assert_eq!(comments["counts"]["to_moderate"], 0);
}

#[tokio::test]
async fn a_main_blog_uses_unadorned_tables_without_copying_the_global_membership() {
    let s = Site::new(true);
    let file = write(&s, INPUT);
    let plan = command(&s, "import-mysql", &file, &["--blog-id", "1"], true);
    assert_eq!(plan["network_referenced_users"], 1);
    clean(&s);
    let done = command(
        &s,
        "import-mysql",
        &file,
        &["--blog-id", "1", "--apply-blog", proof(&plan)],
        true,
    );
    assert_eq!(done["content"]["created"], 1);
    assert_eq!(
        count(
            &s,
            "SELECT COUNT(*) FROM wp_users WHERE display_name='Only main'"
        ),
        1
    );
    assert_eq!(count(&s, "SELECT COUNT(*) FROM wp_users"), 2);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM wp_comments"), 0);
    let page = s.visit("/notice/").await.expect(200).text();
    assert!(page.contains("Root content only") && !page.contains("Garden news"));
}

#[test]
fn incomplete_or_unavailable_directory_entries_never_enable_a_write() {
    let s = Site::new(true);
    let file = write(&s, INPUT);
    for args in [
        vec![],
        vec!["--blog-id", "0"],
        vec!["--blog-id", "03"],
        vec!["--blog-id", "-1"],
        vec!["--blog-id", "9"],
        vec!["--blog-id", "7"],
        vec!["--blog-id", "3", "--blog-id", "1"],
        vec!["--apply-blog", "unreviewed"],
        vec!["--blog-id", "3", "--dry-run", "--apply-blog", "unreviewed"],
        vec![
            "--blog-id",
            "3",
            "--source-url",
            "https://network.example.test/garden",
        ],
    ] {
        command(&s, "import-mysql", &file, &args, false);
    }
    let directory = "(3,1,'network.example.test','/garden/'";
    for (old, new) in [
        (directory, "(7,1,'network.example.test','/garden/'"),
        (directory, "(3,1,'other.example.test','/garden/'"),
        (directory, "(3,1,'network.example.test','/old/'"),
        ("lab_blogs", "lab_notblogs"),
        ("'blog_public','1'", "'blog_public','0'"),
        ("'Garden author',0,0", "'Garden author',1,0"),
        ("'Garden reader',0,0", "'Garden reader',0,1"),
        ("'visitor',12", "'visitor',92"),
        ("'visitor',12", "'GREEN',12"),
        ("'visitor',12", "'visitor',11"),
        ("'visitor',12", "'visitor',12),('Again',0,0,'visitor',12"),
        ("lab_users", "lab_missing"),
        (
            "comment_date_gmt,user_id",
            "comment_date_gmt,missing_column",
        ),
        ("lab_3_posts", "lab_4_posts"),
    ] {
        assert!(INPUT.contains(old));
        write(&s, &INPUT.replace(old, new));
        command(&s, "import-mysql", &file, &["--blog-id", "3"], false);
    }
    clean(&s);
}

#[test]
fn changed_incoming_media_bytes_invalidate_approval_before_the_destination_is_populated() {
    let s = Site::new(true);
    let input=format!("{INPUT}\nINSERT INTO lab_3_posts (ID,post_author,post_name,post_type,post_status,post_password,post_date_gmt,post_title) VALUES
         (17,11,'fern','attachment','inherit','','2025-01-01 00:00:00','Fern');
         INSERT INTO lab_3_postmeta (post_id,meta_key,meta_value) VALUES (17,'_wp_attached_file','fern.png');");
    let file = write(&s, &input);
    let uploads = s.temp.path().join("uploads").join("sites").join("3");
    fs::create_dir_all(&uploads).unwrap();
    let image = uploads.join("fern.png");
    image::RgbImage::new(28, 32).save(&image).unwrap();
    let flags = ["--blog-id", "3", "--uploads", uploads.to_str().unwrap()];
    let plan = command(&s, "import-mysql", &file, &flags, true);
    assert_eq!(plan["content"]["images_created"], 1);
    let approved = [&flags[..], &["--apply-blog", proof(&plan)]].concat();
    image::RgbImage::from_pixel(28, 32, image::Rgb([4, 9, 18]))
        .save(&image)
        .unwrap();
    command(&s, "import-mysql", &file, &approved, false);
    clean(&s);
    let changed = command(&s, "import-mysql", &file, &flags, true);
    assert_ne!(proof(&plan), proof(&changed));
    command(
        &s,
        "import-mysql",
        &file,
        &[&flags[..], &["--apply-blog", proof(&changed)]].concat(),
        true,
    );
    assert_eq!(count(&s, "SELECT COUNT(*) FROM media"), 1);
}
