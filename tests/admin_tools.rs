mod common;

use common::{Client, Reply, Site};
use serde_json::{Value, json};

const IMPORT: &str = "/wp-admin/import.php";
const EXPORT: &str = "/wp-admin/export.php";
const XML: &str = include_str!("fixtures/wordpress-7.2.xml");

async fn send(s: &Site, a: &Client, route: &str, body: Value) -> Reply {
    s.request(
        a,
        "POST",
        route,
        &[("content-type", "application/json")],
        serde_json::to_vec(&body).unwrap(),
    )
    .await
}
fn count(s: &Site) -> usize {
    s.db()
        .query_row("SELECT count(*) FROM wp_posts", [], |r| r.get(0))
        .unwrap()
}
fn preview(xml: &str) -> Value {
    json!({"intent":"review","xml":xml})
}
fn apply(s: &Site, response: &Value, xml: &str) -> Value {
    json!({"intent":"apply","receipt":response["receipt"],"acknowledge":true,"current_password":s.password,"xml":xml})
}
fn download(s: &Site) -> Value {
    json!({"intent":"download","acknowledge":true,"current_password":s.password})
}

#[tokio::test]
async fn tools_require_an_interactive_administrator_and_header_nonce() {
    let s = Site::new(true);
    let a = s.admin().await;
    for path in ["/wp-admin/tools.php", IMPORT, EXPORT] {
        let html = s
            .request(&a, "GET", path, &[], vec![])
            .await
            .expect(200)
            .text();
        assert!(html.contains("data-page=\"tools\""));
        assert!(html.contains(">Tools</a>"));
        assert!(!html.contains("<?xml"));
        s.visit(path).await.expect(303);
    }
    s.api(&a, "POST", "settings", json!({"language":"ja"}))
        .await
        .expect(200);
    let html = s
        .request(&a, "GET", IMPORT, &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(html.contains(">ツール</a>") && html.contains("data-tools-catalog="));
    assert!(html.contains("インポート") && html.contains("エクスポート"));
    send(&s, &Client::default(), IMPORT, preview(XML))
        .await
        .expect(401);
    let no_nonce = Client {
        cookie: a.cookie.clone(),
        ..Client::default()
    };
    send(
        &s,
        &no_nonce,
        IMPORT,
        json!({"intent":"review","xml":XML,"_wpnonce":a.nonce}),
    )
    .await
    .expect(403);
    send(&s, &a, "/wp-admin/import.php?apply=true", preview(XML))
        .await
        .expect(403);
    s.request(
        &a,
        "POST",
        IMPORT,
        &[
            ("origin", "https://different.test"),
            ("content-type", "application/json"),
        ],
        serde_json::to_vec(&preview(XML)).unwrap(),
    )
    .await
    .expect(403);
    send(
        &s,
        &a,
        EXPORT,
        json!({"intent":"download","current_password":s.password}),
    )
    .await
    .expect(403);
    send(
        &s,
        &a,
        EXPORT,
        json!({"intent":"download","acknowledge":true,"current_password":"no"}),
    )
    .await
    .expect(403);
    s.db()
        .execute(
            "UPDATE wp_users SET role='editor' WHERE user_login='admin'",
            [],
        )
        .unwrap();
    for path in [IMPORT, EXPORT] {
        s.request(&a, "GET", path, &[], vec![]).await.expect(403);
        send(
            &s,
            &a,
            path,
            if path == IMPORT {
                preview(XML)
            } else {
                download(&s)
            },
        )
        .await
        .expect(403);
    }
    assert_eq!(count(&s), 0);
}

#[tokio::test]
async fn admin_preview_is_a_rollback_then_one_reviewed_commit_and_a_round_trip_download() {
    let s = Site::new(true);
    let a = s.admin().await;
    let p = send(&s, &a, IMPORT, preview(XML)).await.expect(200).json();
    assert_eq!(p["applied"], false);
    assert_eq!(p["sha256"], wordpress_rust::auth::digest(XML));
    assert_eq!(p["counts"]["created"], 6);
    assert_eq!(p["counts"]["publish_status"], 3);
    assert_eq!(p["counts"]["pending_attachments"], 1);
    assert_eq!(p["counts"]["comments_created"], 2);
    assert_eq!(p["expires_in"], 600);
    assert!(!p.to_string().contains("日本語"));
    assert_eq!(count(&s), 0);
    let body = apply(&s, &p, XML);
    let done = send(&s, &a, IMPORT, body.clone()).await.expect(200).json();
    assert_eq!(done["applied"], true);
    assert_eq!(done["counts"], p["counts"]);
    assert!(done.get("receipt").is_none());
    assert_eq!(count(&s), 6);
    send(&s, &a, IMPORT, body).await.expect(409);
    let again = send(&s, &a, IMPORT, preview(XML)).await.expect(200).json();
    assert_eq!(again["counts"]["created"], 0);
    assert_eq!(again["counts"]["skipped_existing"], 6);
    let download = send(&s, &a, EXPORT, download(&s)).await;
    download.expect(200);
    assert_eq!(
        download.headers["content-type"],
        "application/xml; charset=utf-8"
    );
    assert_eq!(download.headers["cache-control"], "private, no-store");
    assert_eq!(
        download.headers["content-disposition"],
        r#"attachment; filename="wordpress-export.xml""#
    );
    let xml = download.text();
    assert!(xml.contains("日本語") && xml.contains("<wp:wxr_version>1.2</wp:wxr_version>"));
    for secret in [&s.password, &a.nonce, &a.cookie] {
        assert!(!xml.contains(secret));
    }
    let dst = Site::new(true);
    let b = dst.admin().await;
    let d = send(&dst, &b, IMPORT, preview(&xml))
        .await
        .expect(200)
        .json();
    let result = send(&dst, &b, IMPORT, apply(&dst, &d, &xml))
        .await
        .expect(200)
        .json();
    assert_eq!(result["counts"]["comments_created"], 2);
    let page = dst.visit("/?p=1").await.expect(200).text();
    assert!(page.contains("日本語"));
}

#[tokio::test]
async fn review_is_bound_to_this_site_session_file_and_the_reviewed_counts() {
    let s = Site::new(true);
    let a = s.admin().await;
    let b = s.admin().await;
    let p = send(&s, &a, IMPORT, preview(XML)).await.expect(200).json();
    send(&s, &b, IMPORT, apply(&s, &p, XML)).await.expect(409);
    let mut body = apply(&s, &p, XML);
    body["acknowledge"] = json!(false);
    send(&s, &a, IMPORT, body).await.expect(403);
    let mut body = apply(&s, &p, XML);
    body["current_password"] = json!("no");
    send(&s, &a, IMPORT, body).await.expect(403);
    send(
        &s,
        &a,
        IMPORT,
        apply(&s, &p, &XML.replace("Parent", "Changed")),
    )
    .await
    .expect(409);
    assert_eq!(count(&s), 0);
    let p = send(&s, &a, IMPORT, preview(XML)).await.expect(200).json();
    let q = send(&s, &a, IMPORT, preview(XML)).await.expect(200).json();
    send(&s, &a, IMPORT, apply(&s, &p, XML)).await.expect(409);
    // Commit another session's import between preview and apply.
    let other = send(&s, &b, IMPORT, preview(XML)).await.expect(200).json();
    send(&s, &b, IMPORT, apply(&s, &other, XML))
        .await
        .expect(200);
    send(&s, &a, IMPORT, apply(&s, &q, XML)).await.expect(409);
    assert_eq!(count(&s), 6);
}

#[tokio::test]
async fn oversized_or_invalid_files_never_echo_content_or_create_records() {
    let s = Site::new(true);
    let a = s.admin().await;
    for bad in [
        "<private-synthetic-note>".to_string(),
        format!("{XML}{}", " ".repeat(1_048_576)),
        XML.replace("<wp:post_id>9", "<wp:post_id>7"),
    ] {
        let reply = send(&s, &a, IMPORT, preview(&bad)).await;
        reply.expect(400);
        assert!(!reply.text().contains("private-synthetic-note"));
        assert_eq!(count(&s), 0);
    }
}
