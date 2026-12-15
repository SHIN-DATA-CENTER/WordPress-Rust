mod common;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::db;

async fn account(site: &Site, admin: &Client, name: &str, role: &str) -> Client {
    let password = wordpress_rust::auth::random();
    site.api(admin,"POST","users",json!({"username":name,"email":format!("{name}@example.test"),"password":password,"roles":[role]})).await.expect(201);
    site.login(name, &password).await
}
#[tokio::test]
async fn role_boundaries_nonce_revocation_and_public_profiles() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let who = site
        .api(&admin, "GET", "users/me?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(who["roles"][0], "administrator");
    assert_eq!(who["email"], "admin@example.test");
    let mut no_nonce = admin.clone();
    no_nonce.nonce.clear();
    site.api(&no_nonce, "GET", "users/me", Value::Null)
        .await
        .expect(401);
    site.api(&no_nonce, "POST", "posts", json!({"title":"No nonce"}))
        .await
        .expect(403);
    site.request(
        &admin,
        "POST",
        "/wp-json/wp/v2/posts",
        &[
            ("origin", "https://elsewhere.example.test"),
            ("content-type", "application/json"),
        ],
        b"{}".to_vec(),
    )
    .await
    .expect(403);
    site.api(&admin, "POST", "users/1", json!({"roles":["subscriber"]}))
        .await
        .expect(409);
    let subscriber = account(&site, &admin, "reader", "subscriber").await;
    let contributor = account(&site, &admin, "helper", "contributor").await;
    let author = account(&site, &admin, "writer", "author").await;
    let editor = account(&site, &admin, "reviewer", "editor").await;
    site.api(&subscriber, "POST", "posts", json!({"title":"Draft"}))
        .await
        .expect(403);
    site.api(&subscriber, "POST", "users/me", json!({"roles":["editor"]}))
        .await
        .expect(403);
    site.api(
        &contributor,
        "POST",
        "posts",
        json!({"title":"Draft","status":"publish"}),
    )
    .await
    .expect(403);
    site.api(
        &contributor,
        "POST",
        "posts",
        json!({"title":"Draft","status":"pending"}),
    )
    .await
    .expect(201);
    site.api(&author, "POST", "posts/1", json!({"title":"Not mine"}))
        .await
        .expect(403);
    site.api(&author, "POST", "pages", json!({"title":"Page"}))
        .await
        .expect(403);
    site.api(&editor, "POST", "posts/1", json!({"status":"publish"}))
        .await
        .expect(200);
    site.api(&editor, "POST", "settings", json!({"title":"Disallowed"}))
        .await
        .expect(403);
    site.api(&editor, "POST", "users", json!({}))
        .await
        .expect(403);
    site.api(
        &editor,
        "POST",
        "pages",
        json!({"title":"Page","status":"publish"}),
    )
    .await
    .expect(201);
    site.api(
        &author,
        "POST",
        "posts",
        json!({"title":"Author post","status":"publish"}),
    )
    .await
    .expect(201);
    let profile = site
        .api(&guest, "GET", "users/4", Value::Null)
        .await
        .expect(200)
        .json();
    for key in ["email", "username", "user_pass", "roles"] {
        assert!(profile.get(key).is_none())
    }
    let key = site
        .api(
            &author,
            "POST",
            "users/me/application-passwords",
            json!({"name":"Preview client"}),
        )
        .await
        .expect(201)
        .json();
    let basic = Client {
        basic: format!(
            "Basic {}",
            STANDARD.encode(format!("writer:{}", key["password"].as_str().unwrap()))
        ),
        ..Default::default()
    };
    site.api(&basic, "GET", "users/me", Value::Null)
        .await
        .expect(200);
    site.api(
        &basic,
        "POST",
        "users/me/application-passwords",
        json!({"name":"Nested"}),
    )
    .await
    .expect(403);
    let keys = site
        .api(
            &author,
            "GET",
            "users/me/application-passwords",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert!(keys[0].get("password").is_none());
    let revoke = format!(
        "users/me/application-passwords/{}",
        key["uuid"].as_str().unwrap()
    );
    site.api(&author, "DELETE", &revoke, Value::Null)
        .await
        .expect(200);
    site.api(&basic, "GET", "users/me", Value::Null)
        .await
        .expect(401);
    site.api(&admin, "POST", "users/4", json!({"roles":["subscriber"]}))
        .await
        .expect(200);
    site.api(&author, "GET", "users/me", Value::Null)
        .await
        .expect(401);
    site.request(&admin, "POST", "/wp-login.php?action=logout", &[], vec![])
        .await
        .expect(303);
    site.api(&admin, "GET", "settings", Value::Null)
        .await
        .expect(401);
}
#[tokio::test]
async fn publishing_status_filters_revisions_and_rollback() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let draft = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"One","content":"Early","excerpt":"Intro"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(draft["status"], "draft");
    assert_eq!(draft["categories"], json!([1]));
    site.api(&guest, "GET", "posts/1", Value::Null)
        .await
        .expect(404);
    site.api(&guest, "GET", "posts?status=draft", Value::Null)
        .await
        .expect(401);
    assert_eq!(
        site.api(&guest, "GET", "posts", Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    site.api(
        &admin,
        "POST",
        "posts/1/autosaves",
        json!({"content":"Working"}),
    )
    .await
    .expect(201);
    site.api(
        &admin,
        "POST",
        "posts/1/autosaves",
        json!({"content":"Updated working"}),
    )
    .await
    .expect(201);
    let copies = site
        .api(&admin, "GET", "posts/1/autosaves", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(copies.as_array().unwrap().len(), 1);
    let published = site
        .api(
            &admin,
            "PATCH",
            "posts/1",
            json!({"status":"publish","content":{"raw":"Current"},"version":1}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(published["content"]["raw"], "Current");
    assert_eq!(published["version"], 2);
    site.api(
        &admin,
        "POST",
        "posts/1",
        json!({"title":"Conflict","version":1}),
    )
    .await
    .expect(409);
    site.api(
        &admin,
        "POST",
        "posts/1",
        json!({"title":"Rolled back","categories":[9999]}),
    )
    .await
    .expect(400);
    let revisions = site
        .api(&admin, "GET", "posts/1/revisions", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(revisions.as_array().unwrap().len(), 1);
    assert_eq!(revisions[0]["content"]["raw"], "Early");
    site.api(&guest, "GET", "posts/1/revisions", Value::Null)
        .await
        .expect(401);
    let restored = site
        .api(
            &admin,
            "POST",
            &format!("posts/1/revisions/{}/restore", revisions[0]["id"]),
            json!({}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(restored["title"]["raw"], "One");
    assert_eq!(restored["content"]["raw"], "Early");
    let future = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Later","status":"publish","date_gmt":"2099-01-01T00:00:00Z"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(future["status"], "future");
    site.visit("/later/").await.expect(404);
    let db = site.db();
    assert_eq!(db::cron(&db).unwrap(), 0);
    db.execute(
        "UPDATE wp_posts SET post_date=datetime('now','-1 second') WHERE ID=2",
        [],
    )
    .unwrap();
    assert_eq!(db::cron(&db).unwrap(), 1);
    assert_eq!(db::cron(&db).unwrap(), 0);
    site.visit("/later/").await.expect(200);
    let page = site
        .api(
            &guest,
            "GET",
            "posts?per_page=1&page=2&orderby=id&order=asc&_fields=id,title.rendered",
            Value::Null,
        )
        .await;
    assert_eq!(page.expect(200).headers["x-wp-total"], "2");
    assert_eq!(page.headers["x-wp-totalpages"], "2");
    assert_eq!(page.json(), json!([{"id":2,"title":{"rendered":"Later"}}]));
    site.api(&guest, "GET", "posts?per_page=101", Value::Null)
        .await
        .expect(400);
    site.api(&guest, "GET", "posts?per_page=1&page=3", Value::Null)
        .await
        .expect(400);
    let hidden = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Secret","status":"private"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(hidden["status"], "private");
    site.visit("/?p=3").await.expect(404);
    site.api(&admin, "DELETE", "posts/1", Value::Null)
        .await
        .expect(200);
    site.api(&guest, "GET", "posts/1", Value::Null)
        .await
        .expect(404);
    site.api(&admin, "POST", "posts/1", json!({"status":"draft"}))
        .await
        .expect(200);
    let gone = site
        .api(&admin, "DELETE", "posts/1?force=true", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(gone["deleted"], true);
    site.api(&admin, "GET", "posts/1?context=edit", Value::Null)
        .await
        .expect(404);
}
#[tokio::test]
async fn taxonomy_search_feed_moderation_and_settings() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let cat = site
        .api(
            &admin,
            "POST",
            "categories",
            json!({"name":"Notes","parent":1}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(cat["id"], 2);
    site.api(&admin, "POST", "categories/1", json!({"parent":2}))
        .await
        .expect(400);
    site.api(&admin, "POST", "tags", json!({"name":"Books"}))
        .await
        .expect(201);
    site.api(&admin,"POST","posts",json!({"title":"Story & text","content":"First\n\nSecond","status":"publish","categories":[2],"tags":[3]})).await.expect(201);
    let list = site
        .api(
            &guest,
            "GET",
            "posts?categories=2&tags=3&_embed=1",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(list[0]["_embedded"]["wp:term"][0][0]["name"], "Notes");
    assert!(list[0]["_embedded"]["author"][0].get("email").is_none());
    let search = site
        .api(&guest, "GET", "search?search=second", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(search[0]["id"], 1);
    for url in ["/feed/", "/feed/atom/", "/wp-sitemap.xml"] {
        let text = site.visit(url).await.expect(200).text();
        roxmltree::Document::parse(&text).unwrap();
    }
    for url in [
        "/category/notes/",
        "/tag/books/",
        "/author/admin/",
        "/?s=story",
    ] {
        assert!(
            site.visit(url)
                .await
                .expect(200)
                .text()
                .contains("Story &amp; text")
        )
    }
    let form = b"comment_post_ID=1&author=Reader&email=reader%40example.test&comment=First+reply";
    site.request(
        &guest,
        "POST",
        "/wp-comments-post.php",
        &[("content-type", "application/x-www-form-urlencoded")],
        form.to_vec(),
    )
    .await
    .expect(303);
    assert_eq!(
        site.api(&guest, "GET", "comments", Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    let queue = site
        .api(
            &admin,
            "GET",
            "comments?context=edit&status=hold",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(queue[0]["author_email"], "reader@example.test");
    site.api(&admin, "POST", "comments/1", json!({"status":"approved"}))
        .await
        .expect(200);
    assert!(
        site.visit("/story-text/")
            .await
            .expect(200)
            .text()
            .contains("First reply")
    );
    assert!(
        site.api(&guest, "GET", "comments/1", Value::Null)
            .await
            .expect(200)
            .json()
            .get("author_email")
            .is_none()
    );
    site.api(&admin, "DELETE", "categories/1?force=true", Value::Null)
        .await
        .expect(403);
    site.api(&admin, "DELETE", "categories/2?force=true", Value::Null)
        .await
        .expect(200);
    assert_eq!(
        site.api(&guest, "GET", "posts/1", Value::Null)
            .await
            .expect(200)
            .json()["categories"],
        json!([1])
    );
    site.api(
        &admin,
        "POST",
        "pages",
        json!({"title":"Home","content":"At home","status":"publish"}),
    )
    .await
    .expect(201);
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"show_on_front":"page","page_on_front":2,"blog_public":false}),
    )
    .await
    .expect(200);
    assert!(site.visit("/").await.expect(200).text().contains("At home"));
    assert!(
        site.visit("/robots.txt")
            .await
            .text()
            .contains("Disallow: /")
    );
    site.visit("/wp-sitemap.xml").await.expect(404);
}
#[tokio::test]
async fn real_image_variants_and_attachments() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbImage::new(640, 480)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let url = "/wp-json/wp/v2/media?alt_text=Sample";
    let headers = [
        ("content-type", "image/png"),
        ("content-disposition", "attachment; filename=\"test.png\""),
    ];
    site.request(&guest, "POST", url, &headers, png.clone())
        .await
        .expect(401);
    site.request(
        &admin,
        "POST",
        url,
        &[("content-type", "image/jpeg"), headers[1]],
        png.clone(),
    )
    .await
    .expect(400);
    let upload = site
        .request(&admin, "POST", url, &headers, png)
        .await
        .expect(201)
        .json();
    assert_eq!(upload["media_details"]["width"], 640);
    assert_eq!(upload["alt_text"], "Sample");
    let small = upload["media_details"]["sizes"]["thumbnail"]["source_url"]
        .as_str()
        .unwrap()
        .strip_prefix(common::BASE)
        .unwrap();
    let raw = site.visit(small).await;
    raw.expect(200);
    assert_eq!(raw.headers["content-type"], "image/png");
    assert_eq!(image::load_from_memory(&raw.bytes).unwrap().width(), 150);
    site.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Image","status":"publish","featured_media":1}),
    )
    .await
    .expect(201);
    assert!(
        site.visit("/image/")
            .await
            .expect(200)
            .text()
            .contains("alt=\"Sample\"")
    );
    site.api(&admin, "DELETE", "media/1?force=true", Value::Null)
        .await
        .expect(200);
    site.visit(small).await.expect(404);
    assert_eq!(
        site.api(&guest, "GET", "posts/2", Value::Null)
            .await
            .expect(200)
            .json()["featured_media"],
        0
    );
}

#[tokio::test]
async fn only_own_working_copy_can_be_recovered_and_committed_once() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let editor = account(&site, &admin, "second", "editor").await;
    site.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Public","status":"publish","content":"Old"}),
    )
    .await
    .expect(201);
    let autosaves = "posts/1/autosaves";
    let first = site
        .api(
            &admin,
            "POST",
            autosaves,
            json!({"content":"Admin draft","version":1,"autosave_id":0}),
        )
        .await
        .expect(201)
        .json();
    let id = first["id"].as_i64().unwrap();
    let copy = format!("{autosaves}/{id}");
    assert_eq!(
        site.api(&editor, "GET", autosaves, Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    site.api(&editor, "GET", &copy, Value::Null)
        .await
        .expect(404);
    site.api(&editor, "DELETE", &copy, Value::Null)
        .await
        .expect(404);
    site.api(
        &editor,
        "POST",
        autosaves,
        json!({"content":"Editor's own draft","version":1,"autosave_id":0}),
    )
    .await
    .expect(201);
    for route in ["posts/1", autosaves] {
        site.api(
            &admin,
            "POST",
            route,
            json!({"content":"Stale write","version":1,"autosave_id":0}),
        )
        .await
        .expect(409);
    }
    site.api(
        &admin,
        "POST",
        "posts/1",
        json!({"content":"Invalid","autosave_id":id,"categories":[919]}),
    )
    .await
    .expect(400);
    assert_eq!(
        site.api(&admin, "GET", &copy, Value::Null)
            .await
            .expect(200)
            .json()["content"]["raw"],
        "Admin draft"
    );
    assert!(
        site.visit("/public/")
            .await
            .expect(200)
            .text()
            .contains("Old")
    );
    site.api(
        &admin,
        "POST",
        "posts/1",
        json!({"content":"Admin draft","version":1,"autosave_id":id}),
    )
    .await
    .expect(200);
    assert_eq!(
        site.api(&admin, "GET", autosaves, Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    let other = site
        .api(&editor, "GET", autosaves, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(other[0]["content"]["raw"], "Editor's own draft");
    site.api(
        &editor,
        "POST",
        autosaves,
        json!({"content":"Stale","version":1}),
    )
    .await
    .expect(409);
    let past = site
        .api(&admin, "GET", "posts/1/revisions", Value::Null)
        .await
        .expect(200)
        .json();
    site.api(
        &admin,
        "POST",
        &format!("posts/1/revisions/{}/restore", past[0]["id"]),
        json!({"version":1}),
    )
    .await
    .expect(409);
    assert!(
        site.visit("/public/")
            .await
            .expect(200)
            .text()
            .contains("Admin draft")
    );
}

#[tokio::test]
async fn menus_patterns_and_primary_navigation_follow_publication() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let author = account(&site, &admin, "person", "author").await;
    let editor = account(&site, &admin, "editor", "editor").await;
    for kind in ["wp_navigation", "wp_block"] {
        for endpoint in ["edit.php", "post-new.php"] {
            let url = format!("/wp-admin/{endpoint}?post_type={kind}");
            site.request(&author, "GET", &url, &[], vec![])
                .await
                .expect(403);
            let pane = site
                .request(&editor, "GET", &url, &[], vec![])
                .await
                .expect(200)
                .text();
            assert!(pane.contains(">Patterns</a>") && pane.contains(">Navigation</a>"));
        }
    }
    site.api(
        &editor,
        "POST",
        "pages",
        json!({"title":"Old heading","status":"publish"}),
    )
    .await
    .expect(201);
    site.api(
        &editor,
        "POST",
        "pages",
        json!({"title":"Second page","status":"publish"}),
    )
    .await
    .expect(201);
    let content = r#"<!-- wp:home-link /--><!-- wp:navigation-link {"id":1,"kind":"post-type","type":"page"} /-->"#;
    site.api(
        &editor,
        "POST",
        "navigation",
        json!({"title":"Header","content":content}),
    )
    .await
    .expect(201);
    site.api(&admin, "POST", "settings", json!({"primary_navigation":3}))
        .await
        .expect(400);
    site.api(&editor, "POST", "navigation/3", json!({"status":"publish"}))
        .await
        .expect(200);
    site.api(&editor, "POST", "settings", json!({"primary_navigation":3}))
        .await
        .expect(403);
    site.api(&admin, "POST", "settings", json!({"primary_navigation":3}))
        .await
        .expect(200);
    site.api(
        &editor,
        "POST",
        "blocks",
        json!({"title":"Shared","content":"<p>Reusable text</p>","status":"publish"}),
    )
    .await
    .expect(201);
    site.api(
        &editor,
        "POST",
        "posts",
        json!({"title":"Article","content":r#"<!-- wp:block {"ref":4} /-->"#,"status":"publish"}),
    )
    .await
    .expect(201);
    site.reset_server();
    let html = site.visit("/article/").await.expect(200).text();
    assert!(
        html.contains("Reusable text")
            && html.contains("Old heading")
            && !html.contains("Second page")
    );
    site.api(
        &editor,
        "POST",
        "pages/1",
        json!({"title":"Updated","slug":"latest-url"}),
    )
    .await
    .expect(200);
    site.api(
        &editor,
        "POST",
        "blocks/4",
        json!({"content":"<p>Updated pattern</p>"}),
    )
    .await
    .expect(200);
    let html = site.visit("/article/").await.expect(200).text();
    assert!(
        html.contains("Updated pattern")
            && html.contains("latest-url")
            && !html.contains("Old heading")
    );
    site.api(&editor, "POST", "pages/1", json!({"status":"draft"}))
        .await
        .expect(200);
    assert!(
        !site
            .visit("/")
            .await
            .expect(200)
            .text()
            .contains("latest-url")
    );
    site.api(&editor, "DELETE", "navigation/3", Value::Null)
        .await
        .expect(200);
    assert!(
        site.visit("/")
            .await
            .expect(200)
            .text()
            .contains("Second page")
    );
    assert_eq!(
        site.api(&admin, "GET", "settings", Value::Null)
            .await
            .expect(200)
            .json()["primary_navigation"],
        0
    );
}
