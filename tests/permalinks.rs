mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{data::Data, db};
#[tokio::test]
async fn wordpress_style_permalinks_round_trip_across_supported_settings() {
    let wp_settings = include_str!("../wp-admin/options-permalink.php");
    let wp_links = include_str!("../wp-includes/link-template.php");
    let site = Site::new(true);
    let admin = site.admin().await;
    let public = Client::default();
    site.api(
        &admin,
        "POST",
        "categories",
        json!({"name":"Tech","parent":1}),
    )
    .await
    .expect(201);
    let p=site.api(&admin,"POST","posts",json!({"status":"publish","date_gmt":"2026-08-02T03:04:05","title":"An entry","content":"Original story","categories":[2]})).await.expect(201).json();
    let id = p["id"].as_i64().unwrap();
    for (structure, path) in [
        ("", "/?p=1"),
        ("/%postname%/", "/an-entry/"),
        (
            "/%year%/%monthnum%/%day%/%postname%/",
            "/2026/08/02/an-entry/",
        ),
        ("/%year%/%monthnum%/%postname%/", "/2026/08/an-entry/"),
        ("/archives/%post_id%", "/archives/1"),
        (
            "/journal/%author%/%category%/%postname%/",
            "/journal/admin/uncategorized/tech/an-entry/",
        ),
        (
            "/%year%/%hour%/%minute%/%second%/%post_id%/",
            "/2026/03/04/05/1/",
        ),
    ] {
        if structure.ends_with("%postname%/") && !structure.contains("%category%") {
            assert!(wp_settings.contains(structure))
        }
        for token in structure.split('/').filter(|p| p.starts_with('%')) {
            assert!(wp_links.contains(token))
        }
        let settings = site
            .api(
                &admin,
                "POST",
                "settings",
                json!({"permalink_structure":structure}),
            )
            .await
            .expect(200)
            .json();
        assert_eq!(settings["permalink_structure"], structure);
        let post = site
            .api(&public, "GET", &format!("posts/{id}"), Value::Null)
            .await
            .expect(200)
            .json();
        let link = format!("{BASE}{path}");
        assert_eq!(post["link"], link);
        assert!(
            site.visit(path)
                .await
                .expect(200)
                .text()
                .contains("Original story")
        );
        for doc in [
            "/",
            "/feed/",
            "/feed/atom/",
            "/wp-sitemap-posts-post-1.xml",
            "/sitemap.xml",
        ] {
            assert!(
                site.visit(doc).await.expect(200).text().contains(&link),
                "URL {link} absent from {doc}"
            );
        }
    }
    for url in [
        "/2026/",
        "/2026/08/",
        "/2026/08/02/",
        "/?author=1",
        "/?cat=2",
        "/?category_name=tech",
        "/?name=an-entry",
    ] {
        assert!(
            site.visit(url)
                .await
                .expect(200)
                .text()
                .contains("An entry"),
            "{url}"
        );
    }
    site.visit("/2026/02/31/").await.expect(404);
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"permalink_structure":"/wp-admin/%postname%/"}),
    )
    .await
    .expect(400);
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"permalink_structure":"/%postname%/"}),
    )
    .await
    .expect(200);
    site.api(&admin, "POST", "posts/1", json!({"slug":"renamed"}))
        .await
        .expect(200);
    let redirect = site.visit("/an-entry/").await;
    assert_eq!(
        redirect.expect(301).headers["location"],
        format!("{BASE}/renamed/")
    );
    site.api(&admin, "POST", "posts/1", json!({"status":"draft"}))
        .await
        .expect(200);
    site.visit("/an-entry/").await.expect(404);
}
#[tokio::test]
async fn parent_pages_unicode_and_subdirectory_isolation() {
    let site = Site::new(true);
    let admin = site.admin().await;
    site.api(
        &admin,
        "POST",
        "pages",
        json!({"title":"Parent","status":"publish"}),
    )
    .await
    .expect(201);
    let page = site
        .api(
            &admin,
            "POST",
            "pages",
            json!({"title":"日本語","content":"Nested page","parent":1,"status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(
        page["link"],
        format!("{BASE}/parent/%E6%97%A5%E6%9C%AC%E8%AA%9E/")
    );
    site.visit("/parent/%E6%97%A5%E6%9C%AC%E8%AA%9E/")
        .await
        .expect(200);
    site.api(&admin, "POST", "pages/1", json!({"parent":2}))
        .await
        .expect(400);
    let mut d = Data::default();
    d.set("title", "Second site");
    d.set("user", "owner");
    d.set("email", "owner@example.test");
    let path = db::site_path(site.temp.path(), "journal").unwrap();
    db::install(
        &path,
        &format!("{BASE}/sites/journal"),
        &d,
        &wordpress_rust::auth::random(),
    )
    .unwrap();
    assert!(
        site.visit("/sites/journal/")
            .await
            .expect(200)
            .text()
            .contains("Second site")
    );
    assert!(
        site.visit("/sites/journal/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("/sites/journal/feed/")
    );
    site.request(
        &admin,
        "GET",
        "/sites/journal/wp-json/wp/v2/settings",
        &[],
        vec![],
    )
    .await
    .expect(401);
    site.visit("/sites/other/").await.expect(404);
    assert_eq!(db::all_sites(site.temp.path()).unwrap().len(), 2);
    assert!(db::site_path(site.temp.path(), "../invalid").is_err());
}
