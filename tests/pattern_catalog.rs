mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::db;

const INDEX: &str = "block-patterns/patterns";
const CATEGORIES: &str = "block-patterns/categories";

#[tokio::test]
async fn local_pattern_discovery_is_read_only_and_follows_editor_permissions() {
    let s = Site::new(false);
    let guest = Client::default();
    let admin = s.admin().await;
    let pwd = wordpress_rust::auth::random();
    s.api(&admin,"POST","users",json!({"username":"reader","email":"reader@example.test","password":pwd,"roles":["subscriber"]})).await.expect(201);
    let reader = s.login("reader", &pwd).await;
    let pwd = wordpress_rust::auth::random();
    s.api(&admin,"POST","users",json!({"username":"writer","email":"writer@example.test","password":pwd,"roles":["contributor"]})).await.expect(201);
    let writer = s.login("writer", &pwd).await;
    let help = s
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    for endpoint in [INDEX, CATEGORIES] {
        s.api(&guest, "GET", endpoint, Value::Null)
            .await
            .expect(401);
        s.api(&reader, "GET", endpoint, Value::Null)
            .await
            .expect(403);
        s.api(&writer, "GET", endpoint, Value::Null)
            .await
            .expect(200);
        let info = s.api(&writer, "OPTIONS", endpoint, Value::Null).await;
        assert_eq!(info.expect(200).headers["allow"], "GET");
        assert_eq!(info.json(), help["routes"][format!("/wp/v2/{endpoint}")]);
        assert_eq!(
            info.json()["schema"]["properties"]["name"]["type"],
            "string"
        );
        s.api(&admin, "POST", endpoint, json!({})).await.expect(404);
        s.api(
            &admin,
            "GET",
            &format!("{endpoint}?context=unknown"),
            Value::Null,
        )
        .await
        .expect(400);
    }
    for route in [
        "block-patterns",
        "block-patterns/not-registered",
        "block-patterns/categories/1",
    ] {
        s.api(&admin, "GET", route, Value::Null).await.expect(404);
    }
    let standard = s
        .api(
            &writer,
            "GET",
            "block-patterns/patterns?context=edit&_fields=name,title",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(
        standard[0],
        json!({"name":"core/query-standard-posts","title":"Standard"})
    );
    db::set(&s.db(), "WPLANG", "ja").unwrap();
    let ja = s
        .api(
            &writer,
            "GET",
            "block-patterns/patterns?context=embed&_fields=title",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(ja[0], json!({"title":"標準"}));
    let entries = s
        .api(&writer, "GET", CATEGORIES, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(entries[0]["label"], "投稿");
    assert_eq!(entries[0]["name"], "query");
}

#[tokio::test]
async fn the_six_pinned_query_patterns_render_from_copied_content_and_from_named_references() {
    let mut s = Site::new(false);
    let a = s.admin().await;
    for title in [
        "Story A", "Story B", "Story C", "Story D", "Story E", "Story F",
    ] {
        s.api(
            &a,
            "POST",
            "posts",
            json!({"title":title,"content":format!("Paragraph for {title}"),"status":"publish"}),
        )
        .await
        .expect(201);
    }
    s.api(
        &a,
        "POST",
        "posts",
        json!({"title":"Draft article","content":"Draft body","status":"draft"}),
    )
    .await
    .expect(201);
    s.api(&a,"POST","posts",json!({"title":"Protected article","content":"Protected body","status":"publish","password":wordpress_rust::auth::random()})).await.expect(201);
    let page = s
        .api(
            &a,
            "POST",
            "pages",
            json!({"title":"Registry","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let id = page["id"].as_i64().unwrap();
    let patterns = s
        .api(&a, "GET", INDEX, Value::Null)
        .await
        .expect(200)
        .json();
    let patterns = patterns.as_array().unwrap();
    assert_eq!(patterns.len(), 6);
    let registered = include_str!("../wp-includes/block-patterns.php");
    for pattern in patterns {
        let name = pattern["name"].as_str().unwrap();
        let slug = name.strip_prefix("core/").unwrap();
        assert!(registered.contains(&format!("'{slug}'")));
        assert_eq!(pattern["source"], "core");
        assert_eq!(pattern["categories"], json!(["query"]));
        assert_eq!(pattern["block_types"], json!(["core/query"]));
        assert_eq!(pattern["inserter"], true);
        let body = pattern["content"].as_str().unwrap();
        let pinned = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("wp-includes/block-patterns")
                .join(format!("{slug}.php")),
        )
        .unwrap()
        .replace("\r\n", "\n");
        assert!(pinned.contains(body) && body.contains("<!-- wp:query ") && !body.contains("<?"));
        let reference = format!(r#"<!-- wp:pattern {{"slug":"{name}"}} /-->"#);
        let render = |raw: &str| {
            s.db()
                .execute("UPDATE wp_posts SET post_content=? WHERE ID=?", (raw, id))
                .unwrap()
        };
        render(body);
        let copy = s.visit("/registry/").await.expect(200).text();
        render(&reference);
        let named = s.visit("/registry/").await.expect(200).text();
        assert_eq!(named, copy, "Mismatch for {name}");
        assert!(
            named.contains("Story ") && named.contains("wp-block-post-template"),
            "{name}"
        );
        for hidden in [
            "Draft article",
            "Draft body",
            "Protected article",
            "Protected body",
            "<?php",
        ] {
            assert!(!named.contains(hidden), "{name}: {hidden}");
        }
    }
    s.reset_server();
    assert!(
        s.visit("/registry/")
            .await
            .expect(200)
            .text()
            .contains("wp-block-post-template")
    );
    let preview = s
        .api(
            &a,
            "POST",
            "block-renderer/core/pattern",
            json!({"post_id":id,"attributes":{"slug":"core/query-standard-posts"}}),
        )
        .await
        .expect(200)
        .json();
    assert!(
        preview["rendered"]
            .as_str()
            .unwrap()
            .contains("wp-block-post-template")
    );
    let missing = s
        .api(
            &a,
            "POST",
            "block-renderer/core/pattern",
            json!({"post_id":id,"attributes":{"slug":"unknown/site-pattern"}}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(missing["rendered"], "");
}
