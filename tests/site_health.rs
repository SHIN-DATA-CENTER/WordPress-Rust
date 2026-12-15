mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use std::{
    io::Cursor,
    process::{Command, Output},
};
use wordpress_rust::{data::Data, db};

const PAGE: &str = "/wp-admin/site-health.php";
fn run(s: &Site, key: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", s.temp.path())
        .env("WP_SITE", key)
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SETUP_KEY")
        .env_remove("WP_LISTEN")
        .arg("site-health")
        .args(args)
        .output()
        .unwrap()
}
fn report(out: &Output, success: bool) -> Value {
    assert_eq!(
        out.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn affected(report: &Value, test: &str) -> i64 {
    report["tests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["test"] == test)
        .unwrap()["affected"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn admin_only_reports_use_the_account_locale_and_work_without_browser_scripts() {
    let s = Site::new(false);
    let a = s.admin().await;
    let info = format!("{PAGE}?tab=debug");
    for path in [PAGE, &info] {
        s.visit(path).await.expect(303);
    }
    let page = s.request(&a, "GET", PAGE, &[], vec![]).await;
    page.expect(200);
    assert!(
        page.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    let html = page.text();
    assert!(html.contains("Site Health") && html.contains("Passed checks"));
    assert!(!html.contains("<script") && !html.contains("Loading…"));
    s.request(&a, "GET", &format!("{PAGE}?tab=unexpected"), &[], vec![])
        .await
        .expect(400);
    s.request(&a, "POST", PAGE, &[], vec![]).await.expect(404);
    let conn = s.db();
    db::set(&conn, "WPLANG", "ja").unwrap();
    db::set(&conn, "stylesheet", "not-installed").unwrap();
    let translated = s
        .request(&a, "GET", PAGE, &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(translated.contains("サイトヘルス") && translated.contains("代替テーマ"));
    assert!(!translated.contains("not-installed"));
    let detail = s
        .request(&a, "GET", &info, &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(
        detail.contains("このサイトの構成") && detail.contains("公開済みの固定ページ</th><td>1")
    );
    assert!(!detail.contains("admin@example.test"));
    conn.execute("UPDATE wp_users SET role='editor' WHERE ID=1", [])
        .unwrap();
    for path in [PAGE, &info] {
        s.request(&a, "GET", path, &[], vec![]).await.expect(403);
    }
    assert!(
        !s.request(&a, "GET", "/wp-admin/", &[], vec![])
            .await
            .expect(200)
            .text()
            .contains("site-health.php")
    );
}

#[test]
fn strict_mode_signals_overdue_or_broken_configuration_without_publishing_anything() {
    let s = Site::new(false);
    let good = report(&run(&s, "", &["--strict"]), true);
    assert_eq!(good["status"], "good");
    assert_eq!(good["tests"].as_array().unwrap().len(), 8);
    assert_eq!(good["info"]["posts"], 1);
    let conn = s.db();
    db::set(&conn, "show_on_front", "page").unwrap();
    db::set(&conn, "page_on_front", "2").unwrap();
    db::set(&conn, "page_for_posts", "2").unwrap();
    db::set(&conn, "siteurl", "https://private-origin.invalid/").unwrap();
    conn.execute("UPDATE wp_posts SET post_status='future',post_title='PRIVATE_TITLE',post_date=datetime('now','-10 minutes') WHERE ID=1",[]).unwrap();
    let version = || {
        conn.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    let out = run(&s, "", &["--strict"]);
    let bad = report(&out, false);
    assert_eq!(bad["status"], "critical");
    assert_eq!(affected(&bad, "site_url"), 1);
    assert_eq!(affected(&bad, "front_pages"), 1);
    assert_eq!(affected(&bad, "scheduled_events"), 1);
    assert_eq!(report(&run(&s, "", &[]), true), bad);
    assert_eq!(before, version());
    assert_eq!(bad["info"]["posts"], 0);
    let message = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for secret in [
        "private-origin",
        "PRIVATE_TITLE",
        "admin@example.test",
        "main.sqlite",
        &s.password,
        s.temp.path().to_str().unwrap(),
    ] {
        assert!(!message.contains(secret));
    }
    db::set(&conn, "siteurl", BASE).unwrap();
    db::set(&conn, "page_for_posts", "0").unwrap();
    conn.execute(
        "UPDATE wp_posts SET post_date=datetime('now','-1 minute') WHERE ID=1",
        [],
    )
    .unwrap();
    assert_eq!(report(&run(&s, "", &["--strict"]), true)["status"], "good");
    assert!(!run(&s, "", &["--repair"]).status.success());
}

#[tokio::test]
async fn image_repair_clears_only_the_related_recommendation_and_counts_images_once() {
    let s = Site::new(false);
    let a = s.admin().await;
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(720, 310)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let image = s
        .request(
            &a,
            "POST",
            "/wp-json/wp/v2/media",
            &[
                ("content-type", "image/png"),
                ("content-disposition", "attachment; filename=flag.png"),
            ],
            png.into_inner(),
        )
        .await
        .expect(201)
        .json();
    let id = image["id"].as_i64().unwrap();
    let conn = s.db();
    assert_eq!(
        conn.execute("DELETE FROM media_sizes WHERE attachment=?", [id])
            .unwrap(),
        2
    );
    conn.execute_batch("INSERT INTO wp_posts(ID,post_author,post_type,post_status,post_name) VALUES(201,1,'attachment','private','pending');
        INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(201,'_wpr_pending_attachment','https://do-not-fetch.invalid/original.jpg');
        UPDATE wp_posts SET featured_media=201 WHERE ID=1;").unwrap();
    let pending = report(&run(&s, "", &["--strict"]), true);
    assert_eq!(pending["status"], "recommended");
    assert!(!pending.to_string().contains("do-not-fetch"));
    for check in ["featured_images", "pending_imports", "image_sizes"] {
        assert_eq!(affected(&pending, check), 1, "{check}");
    }
    assert_eq!(affected(&pending, "public_originals"), 0);
    s.api(
        &a,
        "POST",
        &format!("media/{id}/post-process"),
        json!({"action":"create-image-subsizes"}),
    )
    .await
    .expect(200);
    let after = report(&run(&s, "", &[]), true);
    assert_eq!(affected(&after, "image_sizes"), 0);
    assert_eq!(affected(&after, "pending_imports"), 1);
    conn.execute("INSERT INTO wp_posts(post_author,post_type,post_status,post_name) VALUES(1,'attachment','inherit','incomplete')",[]).unwrap();
    assert_eq!(
        affected(
            &report(&run(&s, "", &["--strict"]), false),
            "public_originals"
        ),
        1
    );
}

#[test]
fn isolated_site_selection_never_falls_back_to_the_network_root() {
    let s = Site::new(false);
    let mut d = Data::default();
    for (k, v) in [
        ("user", "owner"),
        ("title", "Isolated"),
        ("email", "site@example.test"),
        ("empty", "1"),
    ] {
        d.set(k, v);
    }
    let path = s.temp.path().join("site-journal.sqlite");
    db::install(&path, &format!("{BASE}/sites/journal"), &d, &s.password).unwrap();
    let separate = report(&run(&s, "journal", &["--strict"]), true);
    assert_eq!(separate["status"], "good");
    assert_eq!(separate["info"]["posts"], 0);
    assert_eq!(report(&run(&s, "", &[]), true)["info"]["posts"], 1);
    db::set(
        &db::open(&path, false).unwrap(),
        "_wpr_network_archived",
        "1",
    )
    .unwrap();
    for key in ["journal", "missing", "../"] {
        let refused = run(&s, key, &[]);
        assert!(!refused.status.success() && refused.stdout.is_empty());
    }
    assert!(!s.temp.path().join("site-missing.sqlite").exists());
}
