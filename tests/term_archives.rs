mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::db;

async fn create(s: &Site, admin: &Client, route: &str, data: Value) -> Value {
    s.api(admin, "POST", route, data).await.expect(201).json()
}
async fn category(s: &Site, a: &Client, slug: &str, parent: i64) -> i64 {
    create(
        s,
        a,
        "categories",
        json!({"slug":slug,"name":slug,"parent":parent}),
    )
    .await["id"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn ancestry_is_consistent_in_posts_rest_blocks_navigation_feeds_and_maps() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let top = category(&site, &admin, "weather", 0).await;
    let mid = category(&site, &admin, "winter", top).await;
    let leaf = category(&site, &admin, "snow", mid).await;
    let other = category(&site, &admin, "rain", top).await;
    db::set(&site.db(), "permalink_structure", "/%category%/%postname%/").unwrap();
    let body = format!(
        r#"<!-- wp:post-terms {{"term":"category"}} /-->
<!-- wp:categories /-->
<!-- wp:navigation --><!-- wp:navigation-link {{"kind":"taxonomy","type":"category","label":"Editor link","id":{leaf}}} /--><!-- /wp:navigation -->"#
    );
    let post = create(
        &site,
        &admin,
        "posts",
        json!({"title":"Fresh powder","content":body,"status":"publish","categories":[leaf]}),
    )
    .await;
    let permalink = "/weather/winter/snow/fresh-powder/";
    assert_eq!(post["link"], format!("{BASE}{permalink}"));
    let path = "/category/weather/winter/snow/";
    let full = format!("{BASE}{path}");
    let item = site
        .visit(&format!("/wp-json/wp/v2/categories/{leaf}"))
        .await
        .expect(200)
        .json();
    assert_eq!(item["link"], full);
    let content = post["content"]["rendered"].as_str().unwrap();
    assert!(content.matches(&full).count() >= 3, "{content}");
    let single = site.visit(permalink).await.expect(200).text();
    assert!(single.contains(&format!("class=\"term\" href=\"{path}\"")));
    create(
        &site,
        &admin,
        "posts",
        json!({"title":"Cloud cover","status":"publish","categories":[other]}),
    )
    .await;
    create(
        &site,
        &admin,
        "posts",
        json!({"title":"Future assignment","status":"draft","categories":[leaf]}),
    )
    .await;
    for uri in [
        path,
        "/category/snow/",
        "/?category_name=weather%2Fwinter%2Fsnow",
        "/category/weather/winter/",
        "/category/weather/winter/feed/",
        "/category/weather/winter/snow/feed/atom/",
        "/?feed=rss2&category_name=weather%2Fwinter",
    ] {
        let result = site.visit(uri).await.expect(200).text();
        assert!(
            result.contains("Fresh powder")
                && !result.contains("Cloud cover")
                && !result.contains("Future assignment"),
            "{uri}"
        );
    }
    let direct = site
        .visit(&format!("/wp-json/wp/v2/posts?categories={top}"))
        .await
        .expect(200)
        .json();
    assert_eq!(direct, json!([]));
    for uri in [
        "/category/weather/",
        "/category/weather/feed/",
        &format!("/?cat={top}"),
    ] {
        let result = site.visit(uri).await.expect(200).text();
        assert!(
            result.contains("Fresh powder") && result.contains("Cloud cover"),
            "{uri}"
        );
    }
    let sitemap = site
        .visit("/wp-sitemap-taxonomies-category-1.xml")
        .await
        .expect(200)
        .text();
    assert!(sitemap.contains(&full));
    for uri in [
        "/category/weather/snow/",
        "/category/rain/winter/snow/",
        "/category/other/snow/feed/",
        "/?category_name=wrong%2Fsnow",
        "/?feed=rss2&category_name=wrong%2Fsnow",
    ] {
        site.visit(uri).await.expect(404);
    }
}

#[tokio::test]
async fn archive_paging_keeps_descendants_and_query_aliases_scoped() {
    let s = Site::new(true);
    let a = s.admin().await;
    let top = category(&s, &a, "directory", 0).await;
    let middle = category(&s, &a, "stations", top).await;
    let leaf = category(&s, &a, "ports", middle).await;
    for i in 1..=3 {
        create(
            &s,
            &a,
            "posts",
            json!({"title":format!("Berth {i}"),"status":"publish","categories":[leaf]}),
        )
        .await;
    }
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Other section","status":"publish"}),
    )
    .await;
    let db = s.db();
    db::set(&db, "posts_per_page", "1").unwrap();
    db::set(&db, "posts_per_rss", "1").unwrap();
    let first = s.visit(&format!("/?cat={middle}")).await.expect(200).text();
    assert!(first.contains("href=\"/category/directory/stations/?paged=2\""));
    let page = s
        .visit("/category/directory/stations/page/2/")
        .await
        .expect(200)
        .text();
    assert_eq!(
        page,
        s.visit("/category/directory/stations/?paged=2")
            .await
            .expect(200)
            .text()
    );
    assert!(page.contains("Berth 2") && !page.contains("Other section"));
    assert!(
        s.visit("/category/directory/stations/page/2/feed/")
            .await
            .expect(200)
            .text()
            .contains("Berth 2")
    );
    s.visit("/category/directory/page/4/").await.expect(404);
    s.visit("/category/stations/page/0/").await.expect(404);
    // A real term named page with a numeric child beats a suffix.
    let page = category(&s, &a, "page", top).await;
    let numeric = category(&s, &a, "2", page).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Numeric category","status":"publish","categories":[numeric]}),
    )
    .await;
    let content = s
        .visit("/category/directory/page/2/")
        .await
        .expect(200)
        .text();
    assert!(content.contains("Numeric category") && !content.contains("Berth 2"));
}

#[tokio::test]
async fn unicode_paths_reparent_cleanly_and_a_dangling_import_keeps_only_the_leaf_alias() {
    let s = Site::new(true);
    let a = s.admin().await;
    let first = category(&s, &a, "日本", 0).await;
    let second = category(&s, &a, "islands", 0).await;
    let leaf = category(&s, &a, "海", first).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Wave report","status":"publish","categories":[leaf]}),
    )
    .await;
    let url = format!("/wp-json/wp/v2/categories/{leaf}");
    let initial = "/category/%E6%97%A5%E6%9C%AC/%E6%B5%B7/";
    assert_eq!(
        s.visit(&url).await.expect(200).json()["link"],
        format!("{BASE}{initial}")
    );
    assert!(
        s.visit(initial)
            .await
            .expect(200)
            .text()
            .contains("Wave report")
    );
    let edited = s
        .api(
            &a,
            "POST",
            &format!("categories/{leaf}"),
            json!({"parent":second}),
        )
        .await
        .expect(200)
        .json();
    let path = "/category/islands/%E6%B5%B7/";
    assert_eq!(edited["link"], format!("{BASE}{path}"));
    s.visit(initial).await.expect(404);
    s.visit(path).await.expect(200);
    s.db()
        .execute(
            "UPDATE wp_term_taxonomy SET parent=99999 WHERE term_id=?",
            [second],
        )
        .unwrap();
    let flat = "/category/%E6%B5%B7/";
    assert_eq!(
        s.visit(&url).await.expect(200).json()["link"],
        format!("{BASE}{flat}")
    );
    s.visit(flat).await.expect(200);
    s.visit(path).await.expect(404);
}

#[tokio::test]
async fn configurable_category_and_tag_bases_keep_default_aliases_and_encoded_paths() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let top = category(&s, &a, "field", 0).await;
    let leaf = category(&s, &a, "notes", top).await;
    let tag = create(&s, &a, "tags", json!({"name":"Blue"})).await["id"]
        .as_i64()
        .unwrap();
    create(&s,&a,"posts",json!({"title":"Observatory","content":"<!-- wp:post-terms /-->","status":"publish","categories":[leaf],"tags":[tag]})).await;
    let saved = s
        .api(
            &a,
            "POST",
            "settings",
            json!({"category_base":"/library/%E5%88%86%E9%A1%9E/","tag_base":"library/labels"}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(saved["category_base"], "library/分類");
    assert_eq!(saved["tag_base"], "library/labels");
    s.reset_server();
    let new = "/library/%E5%88%86%E9%A1%9E/field/notes/";
    let current = s
        .visit(&format!("/wp-json/wp/v2/categories/{leaf}"))
        .await
        .expect(200)
        .json();
    assert_eq!(current["link"], format!("{BASE}{new}"));
    for path in [
        new,
        "/library/%E5%88%86%E9%A1%9E/field/feed/",
        "/library/labels/blue/",
        "/library/labels/blue/feed/atom/",
        "/category/notes/",
        "/category/field/notes/",
        "/tag/blue/",
    ] {
        assert!(
            s.visit(path)
                .await
                .expect(200)
                .text()
                .contains("Observatory"),
            "{path}"
        );
    }
    assert!(
        s.visit("/wp-sitemap-taxonomies-category-1.xml")
            .await
            .expect(200)
            .text()
            .contains(new)
    );
    assert!(
        s.visit("/observatory/")
            .await
            .expect(200)
            .text()
            .contains(new)
    );
    let page = create(
        &s,
        &a,
        "pages",
        json!({"title":"Library","status":"publish"}),
    )
    .await;
    assert_eq!(page["slug"], "library-2");
    let swap = s
        .api(
            &a,
            "POST",
            "settings",
            json!({"category_base":"library/labels","tag_base":"library/分類"}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(swap["category_base"], "library/labels");
    s.visit("/library/labels/field/notes/").await.expect(200);
    let reset = s
        .api(
            &a,
            "POST",
            "settings",
            json!({"category_base":"","tag_base":""}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(reset["category_base"], "");
    assert_eq!(reset["tag_base"], "");
    assert_eq!(
        s.visit(&format!("/wp-json/wp/v2/categories/{leaf}"))
            .await
            .expect(200)
            .json()["link"],
        format!("{BASE}/category/field/notes/")
    );
}

#[tokio::test]
async fn archive_settings_reject_collisions_and_roll_back_all_fields() {
    let s = Site::new(false);
    let a = s.admin().await;
    s.api(
        &Client::default(),
        "POST",
        "settings",
        json!({"category_base":"areas"}),
    )
    .await
    .expect(401);
    for value in [
        "wp-admin",
        "feed",
        "calendar/feed",
        "2027",
        "one/two/three/four/five",
        "http://example.test/library",
        "tag",
        "//news",
        "a%2Fb",
        "article?section=news",
    ] {
        s.api(&a, "POST", "settings", json!({"category_base":value}))
            .await
            .expect(400);
    }
    for fields in [
        json!({"title":"Do not save","category_base":"sample-page"}),
        json!({"title":"Do not save","category_base":"areas","tag_base":"areas/west"}),
        json!({"title":"Do not save","category_base":"news","permalink_structure":"/news/%postname%/"}),
    ] {
        s.api(&a, "POST", "settings", fields).await.expect(409);
    }
    let unchanged = s
        .api(&a, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(unchanged["category_base"], "");
    assert_eq!(unchanged["title"], "Testing & Notes");
    s.api(&a, "POST", "settings", json!({"tag_base":"genre"}))
        .await
        .expect(200);
    let manifest = include_bytes!("../docs/examples/library.json");
    assert!(wordpress_rust::extensions::install(&s.db(), manifest).is_err());
    s.api(&a, "POST", "settings", json!({"tag_base":""}))
        .await
        .expect(200);
    wordpress_rust::extensions::install(&s.db(), manifest).unwrap();
    s.api(&a, "POST", "settings", json!({"category_base":"genre"}))
        .await
        .expect(409);
}

#[tokio::test]
async fn mysql_opt_in_import_preserves_valid_bases_and_reports_unsafe_or_overlapping_ones() {
    use wordpress_rust::mysql::{self, Options};
    let fixture = include_str!("fixtures/wordpress-7.2.sql");
    let data = |category: &str, tag: &str| {
        fixture.replace(
            "(1,'home',",
            &format!(
                "(14,'category_base','{category}','yes'),(15,'tag_base','{tag}','yes'),(1,'home',"
            ),
        )
    };
    let mut options = Options {
        prefix: Some("lab_"),
        settings: true,
        dry_run: true,
        ..Default::default()
    };
    let s = Site::new(true);
    let db = s.db();
    let dump = data("library/topics", "library/labels");
    let dry = mysql::import(&db, BASE, &dump, &options).unwrap();
    assert!(dry.applied_settings.iter().any(|v| v == "category_base"));
    assert_eq!(db::opt(&db, "category_base", "").unwrap(), "");
    options.dry_run = false;
    let report = mysql::import(&db, BASE, &dump, &options).unwrap();
    assert!(report.unsupported_settings.is_empty());
    for url in [
        "/library/topics/culture/books/",
        "/library/labels/review/",
        "/library/topics/culture/feed/",
    ] {
        s.visit(url).await.expect(200);
    }
    for (category, tag, expected) in [
        ("home", "books", vec!["category_base", "tag_base"]),
        ("topics", "topics/local", vec!["category_base", "tag_base"]),
        ("wp-json", "labels", vec!["category_base"]),
    ] {
        let trial = Site::new(true);
        let candidate = trial.db();
        let report = mysql::import(&candidate, BASE, &data(category, tag), &options).unwrap();
        assert_eq!(report.unsupported_settings, expected);
        assert_eq!(db::opt(&candidate, "category_base", "").unwrap(), "");
        trial.visit("/category/culture/books/").await.expect(200);
    }
}
