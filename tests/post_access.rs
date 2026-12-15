mod common;
use common::{BASE, Client, Site};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;
use wordpress_rust::{db, wxr};

async fn unlock(site: &Site, post: i64, password: &str) -> common::Reply {
    site.request(
        &Client::default(),
        "POST",
        "/wp-login.php?action=postpass",
        &[("content-type", "application/json")],
        json!({"post_id":post,"post_password":password})
            .to_string()
            .into_bytes(),
    )
    .await
}

#[tokio::test]
async fn protected_article_is_scoped_to_one_grant_and_hidden_in_derivatives() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let visitor = Client::default();
    let key = "test-only-secret-post";
    let post=site.api(&admin,"POST","posts",json!({"title":"Journal","status":"publish","content":"private-paragraph","excerpt":"private-summary","password":key,"comment_status":"open"})).await;
    let j = post.expect(201).json();
    let id = j["id"].as_i64().unwrap();
    let path = j["link"].as_str().unwrap().strip_prefix(BASE).unwrap();
    let route = format!("posts/{id}");
    let second=site.api(&admin,"POST","pages",json!({"title":"Other page","status":"publish","content":"protected-page","password":key})).await.expect(201).json();
    let other_path = second["link"].as_str().unwrap().strip_prefix(BASE).unwrap();
    site.api(&admin,"POST","posts",json!({"title":"Front","status":"publish","content":"<!-- wp:latest-comments /--><!-- wp:latest-posts {\"displayPostContent\":true} /-->"})).await.expect(201);
    let comment = site
        .api(
            &admin,
            "POST",
            "comments",
            json!({"content":"private-discussion","post":id}),
        )
        .await
        .expect(201)
        .json();
    let comment_path = format!("comments/{}", comment["id"]);
    let locked = site
        .api(&visitor, "GET", &route, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(locked["content"], json!({"protected":true,"rendered":""}));
    assert_eq!(locked["excerpt"], json!({"protected":true,"rendered":""}));
    for url in [
        "/",
        "/feed/",
        "/feed/atom/",
        path,
        "/wp-json/wp/v2/posts?_embed=1",
        "/wp-json/wp/v2/comments",
        "/front/",
    ] {
        let html = site.visit(url).await;
        html.expect(200);
        for secret in [
            key,
            "private-paragraph",
            "private-summary",
            "private-discussion",
        ] {
            assert!(!html.text().contains(secret), "disclosed content at {url}");
        }
    }
    assert!(site.visit(path).await.text().contains("action=postpass"));
    site.api(&visitor, "GET", &comment_path, Value::Null)
        .await
        .expect(404);
    site.api(&visitor,"POST","comments",json!({"post":id,"content":"Shouldn't be accepted","author_name":"Test","author_email":"x@example.test"})).await.expect(401);
    site.request(&visitor,"POST","/wp-comments-post.php",&[("content-type","application/json")],json!({"comment_post_ID":id,"author":"Test","email":"x@example.test","comment":"Not accepted"}).to_string().into_bytes()).await.expect(403);
    assert_eq!(
        site.visit("/wp-json/wp/v2/search?search=private-paragraph")
            .await
            .expect(200)
            .json(),
        json!([])
    );
    let owner = site
        .api(&admin, "GET", &format!("{route}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(owner["content"]["raw"], "private-paragraph");
    assert!(!owner.to_string().contains(key));
    let failed = unlock(&site, id, "another-test-key").await;
    failed.expect(403);
    assert!(!failed.headers.contains_key("set-cookie"));
    let response = unlock(&site, id, key).await;
    response.expect(303);
    let cookie = response.headers["set-cookie"].to_str().unwrap();
    assert!(
        cookie.contains("HttpOnly; SameSite=Lax")
            && cookie.contains("Max-Age=3600")
            && !cookie.contains(key)
    );
    let visitor = Client {
        cookie: cookie.split(';').next().unwrap().to_owned(),
        ..Default::default()
    };
    let page = site
        .request(&visitor, "GET", path, &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(page.contains("private-paragraph") && page.contains("private-discussion"));
    assert!(
        !site
            .request(&visitor, "GET", other_path, &[], vec![])
            .await
            .expect(200)
            .text()
            .contains("protected-page")
    );
    let api = site
        .api(&visitor, "GET", &route, Value::Null)
        .await
        .expect(200)
        .json();
    assert!(
        api["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("private-paragraph")
    );
    assert!(api["content"]["raw"].is_null());
    site.api(&visitor, "GET", &comment_path, Value::Null)
        .await
        .expect(200);
    let export = wxr::export(&site.db(), BASE).unwrap();
    assert!(!export.contains(key) && !export.contains("$argon2"));
    assert_eq!(export.matches("<wp:status>private</wp:status>").count(), 2);
    site.api(&admin, "POST", &route, json!({"sticky":true}))
        .await
        .expect(400);
    site.api(&admin, "POST", &route, json!({"status":"private"}))
        .await
        .expect(400);
    site.api(
        &admin,
        "POST",
        &route,
        json!({"password":"new-test-only-secret-post"}),
    )
    .await
    .expect(200);
    assert!(
        site.request(&visitor, "GET", path, &[], vec![])
            .await
            .expect(200)
            .text()
            .contains("action=postpass")
    );
    site.api(&admin, "POST", &route, json!({"password":""}))
        .await
        .expect(200);
    assert!(
        site.visit(path)
            .await
            .expect(200)
            .text()
            .contains("private-paragraph")
    );
}

#[test]
fn upgrade_is_explicit_and_backs_up_the_previous_schema_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite");
    let backup = dir.path().join("before.sqlite");
    let used = dir.path().join("in-use.sqlite");
    let old = Connection::open(&path).unwrap();
    old.execute_batch(include_str!("../src/schema.sql"))
        .unwrap();
    old.execute(
        "INSERT INTO wp_options(option_name,option_value) VALUES('blogname','Original')",
        [],
    )
    .unwrap();
    drop(old);
    assert!(db::open(&path, false).is_err());
    fs::write(&used, b"untouched").unwrap();
    assert!(db::upgrade(&path, &used).is_err());
    assert_eq!(fs::read(used).unwrap(), b"untouched");
    db::upgrade(&path, &backup).unwrap();
    let version = |db: &Connection| {
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let current = db::open(&path, false).unwrap();
    let saved = Connection::open(&backup).unwrap();
    assert_eq!((version(&saved), version(&current)), (1, 3));
    for conn in [&current, &saved] {
        assert_eq!(db::opt(conn, "blogname", "").unwrap(), "Original");
    }
    assert!(saved.prepare("SELECT * FROM post_passwords").is_err());
    assert!(current.prepare("SELECT * FROM post_passwords").is_ok());
    assert!(db::upgrade(&path, &dir.path().join("other.sqlite")).is_err());
    assert!(!dir.path().join("other.sqlite").exists());
}
