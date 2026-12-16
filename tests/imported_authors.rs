mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use std::process::Command;
use wordpress_rust::{accounts, auth, data::Data, db, mysql, users, wxr};

const SOURCE: &str = "https://old.example.test";
fn run(site: &Site, args: &[&str], ok: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .current_dir(site.temp.path())
        .env("WP_DATA_DIR", site.temp.path())
        .env("WP_LISTEN", "127.0.0.1:0")
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .env_remove("WP_SETUP_KEY")
        .arg("user")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        result.status.success(),
        ok,
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for stream in [&result.stdout, &result.stderr] {
        let text = String::from_utf8_lossy(stream);
        for omitted in [
            "@example.test",
            "Private draft text",
            "Secret canary",
            "$argon2",
            "!disabled-wxr",
            "ignored-key",
        ] {
            assert!(
                !text.contains(omitted),
                "unexpected private detail: {omitted}"
            );
        }
    }
    if ok {
        serde_json::from_slice(&result.stdout).unwrap()
    } else {
        assert!(result.stdout.is_empty());
        Value::Null
    }
}

fn add_native(site: &Site, login: &str, role: &str) -> String {
    let password = auth::random();
    let mut d = Data::default();
    d.set("username", login);
    d.set("email", format!("{login}@example.test"));
    d.set("password", password.clone());
    d.set("role", role);
    users::create(&site.db(), &d).unwrap();
    password
}
fn owner(site: &Site, id: i64) -> i64 {
    site.db()
        .query_row("SELECT post_author FROM wp_posts WHERE ID=?", [id], |r| {
            r.get(0)
        })
        .unwrap()
}
fn wxr_document(id: i64) -> String {
    format!(
        r#"<rss xmlns:wp="http://wordpress.org/export/1.2/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
    <wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>{SOURCE}/</wp:base_blog_url>
    <wp:author><wp:author_id>8</wp:author_id><wp:author_login>legacy</wp:author_login><wp:author_email>admin@example.test</wp:author_email><wp:author_display_name>Secret canary</wp:author_display_name></wp:author>
    <item><title>Entry {id}</title><dc:creator>legacy</dc:creator><wp:post_id>{id}</wp:post_id>
    <wp:post_type>post</wp:post_type><wp:status>publish</wp:status><wp:post_name>article-{id}</wp:post_name>
    <content:encoded>Story {id}</content:encoded></item>
    <item><title>Draft</title><dc:creator>legacy</dc:creator><wp:post_id>99</wp:post_id>
    <wp:post_type>post</wp:post_type><wp:status>draft</wp:status><wp:post_name>draft</wp:post_name>
    <content:encoded>Private draft text</content:encoded></item></channel></rss>"#
    )
}
fn imported() -> Site {
    let site = Site::new(true);
    wxr::import(&site.db(), BASE, &wxr_document(10), None, false).unwrap();
    assert_eq!(owner(&site, 10), 2);
    site
}

#[tokio::test]
async fn explicit_byline_snapshot_preserves_credentials_urls_and_future_import_isolation() {
    let site = imported();
    let admin = site.admin().await;
    let password = add_native(&site, "verified", "author");
    let writer = site.login("verified", &password).await;
    let db = site.db();
    db::set(&db, "permalink_structure", "/stories/%author%/%postname%/").unwrap();
    let users_before = || {
        db.prepare("SELECT ID,user_login,user_pass,user_email,role FROM wp_users ORDER BY ID")
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    let original = users_before();
    site.visit("/stories/legacy/article-10/").await.expect(200);
    let list = run(&site, &["imported-authors", SOURCE], true);
    assert_eq!(list["authors"][0]["local_id"], 2);
    assert_eq!(list["authors"][0]["owned_entries"], 2);
    assert_eq!(list["authors"][0]["disabled_subscriber"], true);
    let dry = run(&site, &["reassign-import", SOURCE, "2", "3"], true);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["eligible"], 1);
    assert_eq!(dry["skipped"], 1);
    assert_eq!(dry["changed"], 0);
    assert_eq!(owner(&site, 10), 2);
    let digest = dry["plan_sha256"].as_str().unwrap();
    run(
        &site,
        &[
            "reassign-import",
            SOURCE,
            "2",
            "3",
            "--include-nonpublic",
            "--apply",
            digest,
        ],
        false,
    );
    run(
        &site,
        &["reassign-import", SOURCE, "2", "1", "--apply", digest],
        false,
    );
    let apply = ["reassign-import", SOURCE, "2", "3", "--apply", digest];
    assert_eq!(run(&site, &apply, true)["changed"], 1);
    assert_eq!(owner(&site, 10), 3);
    assert_eq!(owner(&site, 99), 2);
    assert_eq!(original, users_before());
    assert_eq!(
        site.visit("/stories/legacy/article-10/")
            .await
            .expect(301)
            .headers["location"],
        format!("{BASE}/stories/verified/article-10/")
    );
    site.visit("/stories/verified/article-10/")
        .await
        .expect(200);
    site.api(
        &writer,
        "POST",
        "posts/10",
        json!({"title":"My imported article"}),
    )
    .await
    .expect(200);
    site.api(
        &admin,
        "POST",
        "posts/10",
        json!({"title":"Stale editor","version":1}),
    )
    .await
    .expect(409);
    run(&site, &apply, false);
    let report = wxr::import(&db, BASE, &wxr_document(11), None, false).unwrap();
    assert_eq!(report.created, 1);
    assert_eq!(owner(&site, 11), 2);
    assert_eq!(owner(&site, 10), 3);
    let private = run(
        &site,
        &[
            "reassign-import",
            SOURCE,
            "2",
            "3",
            "--include-nonpublic",
            "--dry-run",
        ],
        true,
    );
    assert_eq!(private["eligible"], 2);
    run(
        &site,
        &[
            "reassign-import",
            SOURCE,
            "2",
            "3",
            "--include-nonpublic",
            "--apply",
            private["plan_sha256"].as_str().unwrap(),
        ],
        true,
    );
    assert_eq!(owner(&site, 99), 3);
    site.visit("/?p=99").await.expect(404);
    assert_eq!(users_before(), original);
}

#[test]
fn changed_entries_and_unverified_or_missing_identities_are_not_transferred() {
    let site = imported();
    add_native(&site, "reader", "subscriber");
    let plan = run(
        &site,
        &["reassign-import", SOURCE, "2", "1", "--dry-run"],
        true,
    );
    let apply = [
        "reassign-import",
        SOURCE,
        "2",
        "1",
        "--apply",
        plan["plan_sha256"].as_str().unwrap(),
    ];
    let db = site.db();
    db.execute(
        "UPDATE wp_posts SET post_title='edited elsewhere' WHERE ID=10",
        [],
    )
    .unwrap();
    run(&site, &apply, false);
    run(&site, &["reassign-import", SOURCE, "2", "3"], false);
    run(&site, &["reassign-import", SOURCE, "1", "2"], false);
    run(
        &site,
        &[
            "reassign-import",
            "https://different.example.test",
            "2",
            "1",
        ],
        false,
    );
    run(
        &site,
        &["reassign-import", SOURCE, "2", "1", "--apply", "no"],
        false,
    );
    let placeholder = users::get(&db, 2).unwrap();
    assert!(accounts::issue_reset(&db, &placeholder.login).is_err());
    // Existing installations may still contain a pending operator reset.
    // Reassignment must reject that old state even though new resets are refused.
    db.execute("INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(2,'_wpr_reset_hash','legacy-test-state')",[]).unwrap();
    run(&site, &["reassign-import", SOURCE, "2", "1"], false);
    assert_eq!(owner(&site, 10), 2);
    assert_eq!(owner(&site, 99), 2);
}

#[test]
fn only_exact_import_records_move_and_a_batch_failure_rolls_everything_back() {
    let site = imported();
    let db = site.db();
    wxr::import(&db, BASE, &wxr_document(11), None, false).unwrap();
    db.execute("INSERT INTO wp_posts(post_author,post_type,post_name,post_status) VALUES(2,'post','local','publish')",[]).unwrap();
    let local = db.last_insert_rowid();
    let plan = run(&site, &["reassign-import", SOURCE, "2", "1"], true);
    let apply = [
        "reassign-import",
        SOURCE,
        "2",
        "1",
        "--apply",
        plan["plan_sha256"].as_str().unwrap(),
    ];
    assert_eq!(plan["eligible"], 2);
    assert_eq!(plan["skipped"], 2);
    db.execute_batch(
        "CREATE TRIGGER synthetic_abort BEFORE UPDATE OF post_author ON wp_posts
        WHEN OLD.ID=11 BEGIN SELECT RAISE(ABORT,'fixture'); END;",
    )
    .unwrap();
    run(&site, &apply, false);
    assert_eq!(owner(&site, 10), 2);
    assert_eq!(owner(&site, 11), 2);
    db.execute_batch("DROP TRIGGER synthetic_abort;").unwrap();
    run(&site, &apply, true);
    assert_eq!(owner(&site, 10), 1);
    assert_eq!(owner(&site, 11), 1);
    assert_eq!(owner(&site, local), 2);
}

#[test]
fn mysql_imports_preserve_history_and_require_an_editor_for_pages() {
    let site = Site::new(true);
    let db = site.db();
    let input = include_str!("fixtures/wordpress-7.2.sql");
    let options = mysql::Options {
        prefix: Some("lab_"),
        ..Default::default()
    };
    mysql::import(&db, BASE, input, &options).unwrap();
    add_native(&site, "verified", "author");
    let dry = run(&site, &["reassign-import", SOURCE, "2", "3"], true);
    assert_eq!(dry["eligible"], 1);
    assert_eq!(dry["records"][1]["decision"], "skip_requires_editor");
    assert_eq!(dry["records"][4]["decision"], "skip_pending_media");
    let plan = run(&site, &["reassign-import", SOURCE, "2", "1"], true);
    assert_eq!(plan["eligible"], 3);
    run(
        &site,
        &[
            "reassign-import",
            SOURCE,
            "2",
            "1",
            "--apply",
            plan["plan_sha256"].as_str().unwrap(),
        ],
        true,
    );
    assert_eq!(owner(&site, 2), 1);
    assert_eq!(owner(&site, 3), 2);
    assert_eq!(owner(&site, 4), 1);
    assert_eq!(owner(&site, 6), 2);
    assert_eq!(
        db.query_row("SELECT author FROM revisions WHERE post_id=4", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        mysql::import(&db, BASE, input, &options)
            .unwrap()
            .content
            .created,
        0
    );
    assert_eq!(owner(&site, 4), 1);
}

#[tokio::test]
async fn imported_bylines_remain_read_only_without_losing_public_attribution() {
    let s = imported();
    let admin = s.admin().await;
    let placeholder = users::get(&s.db(), 2).unwrap();
    let row = s
        .api(&admin, "GET", "users/2?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(row["wpr_account_kind"], "imported_author");
    assert_eq!(row["roles"], json!(["subscriber"]));
    let public = s.visit("/wp-json/wp/v2/users/2").await.expect(200).json();
    assert!(public.get("wpr_account_kind").is_none() && public.get("email").is_none());
    assert_eq!(
        s.api(&admin, "OPTIONS", "users/2", Value::Null)
            .await
            .expect(200)
            .headers["allow"],
        "GET"
    );
    for patch in [
        json!({"roles":["author"]}),
        json!({"name":"Different writer"}),
        json!({"password":auth::random()}),
    ] {
        s.api(&admin, "POST", "users/2", patch).await.expect(403);
    }
    s.api(
        &admin,
        "DELETE",
        "users/2?force=true&reassign=1",
        Value::Null,
    )
    .await
    .expect(403);
    run(&s, &["reset-link", &placeholder.login], false);
    let result = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .current_dir(s.temp.path())
        .env("WP_DATA_DIR", s.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .env("WP_USER_PASSWORD", auth::random())
        .args(["user", "set-password", &placeholder.login])
        .output()
        .unwrap();
    assert!(!result.status.success() && result.stdout.is_empty());
    assert_eq!(owner(&s, 10), 2);
    assert_eq!(
        run(&s, &["imported-authors", SOURCE], true)["authors"][0]["disabled_subscriber"],
        true
    );
}
