mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::wxr;
const MODE: &str = "wp_pattern_sync_status";

#[tokio::test]
async fn independent_patterns_return_top_level_state_and_preserve_existing_copies() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let content = "<!-- wp:paragraph --><p>First copy</p><!-- /wp:paragraph -->";
    let row = s
        .api(
            &admin,
            "POST",
            "blocks",
            json!({"status":"publish","title":"Snapshot","content":content,
       "meta":{"wp_pattern_sync_status":"unsynced"}}),
        )
        .await
        .expect(201)
        .json();
    let id = row["id"].as_i64().unwrap();
    let uri = format!("blocks/{id}");
    assert_eq!(row[MODE], "unsynced");
    assert!(row["meta"].get(MODE).is_none());
    let route = format!(
        "{uri}?context=edit&_fields=id,status,wp_pattern_sync_status,wpr_pattern_sync_unavailable,content.raw"
    );
    let selected = s
        .api(&admin, "GET", &route, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(selected["content"]["raw"], content);
    assert_eq!(selected[MODE], "unsynced");
    assert!(selected.get("title").is_none());
    let anonymous = s.api(&Client::default(), "GET", &route, Value::Null).await;
    assert!(matches!(anonymous.status, 401 | 403 | 404));
    let copy = selected["content"]["raw"].as_str().unwrap();
    let article = s
        .api(
            &admin,
            "POST",
            "posts",
            json!({"status":"publish","title":"News","content":copy}),
        )
        .await
        .expect(201)
        .json();
    let changed=s.api(&admin,"POST",&uri,json!({"version":row["version"],"content":"Later copy","meta":{"wp_pattern_sync_status":"partial"}})).await.expect(200).json();
    assert_eq!(changed[MODE], "partial");
    let public = s
        .visit(
            article["link"]
                .as_str()
                .unwrap()
                .strip_prefix(BASE)
                .unwrap(),
        )
        .await
        .expect(200)
        .text();
    assert!(public.contains("First copy") && !public.contains("Later copy"));
    let reset = s
        .api(
            &admin,
            "POST",
            &uri,
            json!({"version":changed["version"],"meta":{"wp_pattern_sync_status":null}}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(reset[MODE], "");
    s.api(
        &admin,
        "POST",
        &uri,
        json!({"title":"Not saved","meta":{"wp_pattern_sync_status":"unexpected"}}),
    )
    .await
    .expect(400);
    let after = s
        .api(&admin, "GET", &format!("{uri}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(after["title"]["raw"], "Snapshot");
    assert_eq!(after["version"], reset["version"]);
    s.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Not a pattern","meta":{"wp_pattern_sync_status":"unsynced"}}),
    )
    .await
    .expect(400);
}
#[tokio::test]
async fn imported_modes_roundtrip_and_ambiguous_source_data_is_never_reinterpreted() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let xml = r#"<rss version="2.0" xmlns:wp="http://wordpress.org/export/1.2/" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
    <wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>https://patterns.example.test</wp:base_blog_url>
    <item><title>Collection</title><wp:post_type>wp_block</wp:post_type><wp:post_id>23</wp:post_id>
    <wp:status>publish</wp:status><wp:post_name>collection</wp:post_name><content:encoded>Any text</content:encoded>
    <wp:postmeta><wp:meta_key>wp_pattern_sync_status</wp:meta_key><wp:meta_value>unsynced</wp:meta_value></wp:postmeta>
    </item></channel></rss>"#;
    wxr::import(&site.db(), BASE, xml, None, false).unwrap();
    let view = "blocks/23?context=edit";
    assert_eq!(
        site.api(&admin, "GET", view, Value::Null)
            .await
            .expect(200)
            .json()[MODE],
        "unsynced"
    );
    let exported = wxr::export(&site.db(), BASE).unwrap();
    let fresh = Site::new(true);
    wxr::import(&fresh.db(), BASE, &exported, None, false).unwrap();
    let local = fresh.admin().await;
    assert_eq!(
        fresh
            .api(&local, "GET", view, Value::Null)
            .await
            .expect(200)
            .json()[MODE],
        "unsynced"
    );
    site.db()
        .execute(
            "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(23,?,'partial')",
            [MODE],
        )
        .unwrap();
    let conflict = site
        .api(&admin, "GET", view, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(conflict["wpr_pattern_sync_unavailable"], true);
    assert!(conflict[MODE].is_null());
    site.api(
        &admin,
        "POST",
        "blocks/23",
        json!({"meta":{"wp_pattern_sync_status":null}}),
    )
    .await
    .expect(409);
    site.api(
        &admin,
        "POST",
        "blocks/23",
        json!({"title":"Still editable"}),
    )
    .await
    .expect(200);
    assert_eq!(
        site.db()
            .query_row(
                "SELECT COUNT(*) FROM wp_postmeta WHERE post_id=23 AND meta_key=?",
                [MODE],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );
}
