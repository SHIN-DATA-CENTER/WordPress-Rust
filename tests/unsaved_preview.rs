mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::path::Path;
use wordpress_rust::{
    theme_convert::{Options, analyze},
    themes,
};
const ROUTE: &str = "/wp-admin/post-preview.php";

async fn preview(s: &Site, a: &Client, body: Value) -> common::Reply {
    s.request(
        a,
        "POST",
        ROUTE,
        &[("content-type", "application/json")],
        serde_json::to_vec(&body).unwrap(),
    )
    .await
}

#[tokio::test]
async fn unsaved_changes_use_the_active_theme_without_exposing_a_revision_or_changing_public_output()
 {
    let s = Site::new(false);
    let a = s.admin().await;
    let db = s.db();
    let package = analyze(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("wp-content/themes/ipsum"),
        &Options::default(),
    )
    .unwrap();
    let theme = themes::Package::parse(&package.package).unwrap();
    theme.install(&db, false).unwrap();
    themes::activate(&db, &theme.slug).unwrap();
    let stored = s
        .api(&a, "GET", "pages/2?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    let copy=s.api(&a,"POST","pages/2/autosaves",json!({"title":"Working copy","content":"Saved working copy","version":stored["version"]})).await.expect(201).json();
    let version = || {
        db.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let prior = version();
    let body = json!({"post_type":"page","id":2,"version":stored["version"],"title":"Preview <only>",
        "content":"<!-- wp:paragraph --><p>Unpublished text</p><!-- /wp:paragraph -->","template":"page-no-title"});
    let result = preview(&s, &a, body.clone()).await;
    result.expect(200);
    let html = result.text();
    for expected in [
        "Unsaved preview",
        "Unpublished text",
        "Preview &lt;only&gt;",
        "data-post-template=\"page-no-title\"",
        "data-hide-post-title",
        "/assets/themes/",
    ] {
        assert!(html.contains(expected), "missing {expected}");
    }
    assert!(!html.contains("<script") && !html.contains("Saved working copy"));
    assert!(!html.contains(&a.nonce));
    assert_eq!(result.headers["cache-control"], "private, no-store");
    assert_eq!(result.headers["referrer-policy"], "no-referrer");
    assert!(
        result.headers["x-robots-tag"]
            .to_str()
            .unwrap()
            .contains("noindex")
    );
    assert!(
        result.headers["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("script-src 'none'")
    );
    assert_eq!(prior, version());
    assert_eq!(
        s.api(&a, "GET", "pages/2?context=edit", Value::Null)
            .await
            .expect(200)
            .json(),
        stored
    );
    assert_eq!(
        s.api(&a, "GET", "pages/2/autosaves", Value::Null)
            .await
            .expect(200)
            .json(),
        json!([copy])
    );
    for route in ["/sample-page/", "/wp-json/wp/v2/pages/2", "/", "/feed/"] {
        assert!(
            !s.visit(route)
                .await
                .expect(200)
                .text()
                .contains("Unpublished text")
        );
    }
    s.api(&a, "POST", "pages/2", json!({"title":"Other editor"}))
        .await
        .expect(200);
    preview(&s, &a, body).await.expect(409);
}

#[tokio::test]
async fn new_article_form_preview_is_read_only_and_requires_the_correct_role_and_nonce() {
    let s = Site::new(true);
    let a = s.admin().await;
    let db = s.db();
    let body =
        json!({"post_type":"post","id":0,"version":0,"title":"New","content":"Never stored"});
    let guest = Client::default();
    s.visit(ROUTE).await.expect(404);
    preview(&s, &guest, body.clone()).await.expect(401);
    let session = Client {
        cookie: a.cookie.clone(),
        ..Client::default()
    };
    preview(&s, &session, body.clone()).await.expect(403);
    db.execute("UPDATE wp_users SET role='contributor' WHERE ID=1", [])
        .unwrap();
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("id", "0")
        .append_pair("version", "0")
        .append_pair("post_type", "post")
        .append_pair("title", "New")
        .append_pair("_wpnonce", &a.nonce)
        .append_pair("content", "Never stored & quoted")
        .finish();
    let response = s
        .request(
            &session,
            "POST",
            ROUTE,
            &[("content-type", "application/x-www-form-urlencoded")],
            form.into_bytes(),
        )
        .await;
    assert!(
        response
            .expect(200)
            .text()
            .contains("Never stored &amp; quoted")
    );
    let mut forbidden = body.clone();
    forbidden["post_type"] = json!("page");
    preview(&s, &a, forbidden).await.expect(403);
    for field in [
        "password",
        "slug",
        "post_status",
        "author",
        "meta",
        "categories",
        "featured_media",
        "autosave_id",
    ] {
        let mut mixed = body.clone();
        mixed[field] = json!("not a text change");
        preview(&s, &a, mixed).await.expect(400);
    }
    for (field, value) in [
        ("post_type", json!("wp_block")),
        ("template", json!("unavailable")),
        ("content", json!(null)),
        ("title", json!("X".repeat(4097))),
    ] {
        let mut invalid = body.clone();
        invalid[field] = value;
        preview(&s, &a, invalid).await.expect(400);
    }
    db.execute("UPDATE wp_users SET role='subscriber' WHERE ID=1", [])
        .unwrap();
    preview(&s, &a, body).await.expect(403);
    for table in ["wp_posts", "revisions", "wp_postmeta"] {
        assert_eq!(
            db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[tokio::test]
async fn current_article_permissions_and_page_breaks_are_checked_before_rendering() {
    let s = Site::new(false);
    let a = s.admin().await;
    let db = s.db();
    let mut body = json!({"post_type":"post","id":1,"version":1,"title":"Revised","content":"First section<!--nextpage-->Later section","page":2});
    let page = preview(&s, &a, body.clone()).await.expect(200).text();
    assert!(!page.contains("First section") && page.contains("Later section"));
    body["page"] = json!(3);
    preview(&s, &a, body.clone()).await.expect(404);
    db.execute("UPDATE wp_users SET role='contributor' WHERE ID=1", [])
        .unwrap();
    preview(&s, &a, body).await.expect(403);
}
