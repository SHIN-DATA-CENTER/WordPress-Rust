mod common;
use common::*;
use roxmltree::Document;
use serde_json::{Value, json};

async fn create(s: &Site, a: &Client, endpoint: &str, input: Value) -> i64 {
    s.api(a, "POST", endpoint, input).await.expect(201).json()["id"]
        .as_i64()
        .unwrap()
}
fn elements(text: &str, tag: &str) -> Vec<String> {
    Document::parse(text)
        .unwrap()
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == tag)
        .map(|n| n.text().unwrap_or("").to_owned())
        .collect()
}
fn locations(text: &str) -> Vec<String> {
    elements(text, "loc")
}

#[tokio::test]
async fn feed_formats_discovery_subscriptions_and_archive_filters() {
    assert!(include_str!("../wp-includes/feed-rdf.php").contains("rdf:RDF"));
    assert!(include_str!("../wp-includes/feed-rss.php").contains("0.92"));
    assert!(include_str!("../wp-includes/feed-atom.php").contains("http://www.w3.org/2005/Atom"));
    assert!(include_str!("../wp-includes/feed-rss2.php").contains("content:encoded"));
    let s = Site::new(true);
    let a = s.admin().await;
    let cat = create(&s, &a, "categories", json!({"name":"Travel"})).await;
    let tag = create(&s, &a, "tags", json!({"name":"Lakes"})).await;
    create(&s,&a,"posts",json!({"title":"River & Peak","slug":"river","date_gmt":"2026-01-01T01:00:00","content":"Original long text","excerpt":"Short summary","status":"publish","categories":[cat],"tags":[tag]})).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Older news","date_gmt":"2025-03-02T01:00:00","status":"publish"}),
    )
    .await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Draft news","status":"draft"}),
    )
    .await;
    create(&s,&a,"posts",json!({"title":"Private lake","status":"publish","password":"Protected synthetic phrase only"})).await;
    let public = s.visit("/river/").await.expect(200).text();
    assert!(public.contains("/river/feed/") && public.contains("/feed/atom/"));
    for (path, root, node, mime) in [
        ("/feed/", "rss", "item", "application/rss+xml"),
        ("/?feed=rss2", "rss", "item", "application/rss+xml"),
        ("/rss/", "rss", "item", "application/rss+xml"),
        ("/feed/rdf/", "RDF", "item", "application/rdf+xml"),
        ("/feed/atom/", "feed", "entry", "application/atom+xml"),
    ] {
        let res = s.request(&a, "GET", path, &[], vec![]).await;
        let text = res.expect(200).text();
        assert!(
            res.headers["content-type"]
                .to_str()
                .unwrap()
                .starts_with(mime)
        );
        let parsed = Document::parse(&text).unwrap();
        assert_eq!(parsed.root_element().tag_name().name(), root);
        assert_eq!(elements(&text, node).len(), 2);
        assert!(text.contains("River &amp; Peak") && text.contains("Short summary"));
        assert!(!text.contains("Draft news") && !text.contains("Private lake"));
        if path == "/rss/" {
            assert_eq!(parsed.root_element().attribute("version"), Some("0.92"));
        } else {
            assert!(text.contains("Original long text"));
        }
    }
    for path in [
        "/category/travel/feed/",
        "/tag/lakes/feed/atom/",
        "/2026/01/feed/",
        "/?feed=rss2&cat=2",
        "/?feed=atom&tag=lakes",
        "/?feed=rss2&s=River",
        "/search/River/feed/",
    ] {
        let text = s.visit(path).await.expect(200).text();
        Document::parse(&text).unwrap();
        assert!(
            text.contains("River &amp; Peak") && !text.contains("Older news"),
            "{path}"
        );
    }
    let author = s.visit("/author/admin/feed/").await.expect(200).text();
    assert_eq!(elements(&author, "item").len(), 2);
    let first = s.visit("/feed/").await;
    let tag = first.headers["etag"].to_str().unwrap();
    assert_eq!(elements(&first.text(), "category").len(), 3);
    let next = s
        .request(
            &Client::default(),
            "GET",
            "/feed/",
            &[("if-none-match", &format!("W/{tag}"))],
            vec![],
        )
        .await;
    assert!(next.expect(304).bytes.is_empty());
    s.api(
        &a,
        "POST",
        "settings",
        json!({"rss_use_excerpt":true,"posts_per_rss":1}),
    )
    .await
    .expect(200);
    let changed = s
        .request(
            &Client::default(),
            "GET",
            "/feed/",
            &[("if-none-match", tag)],
            vec![],
        )
        .await;
    let text = changed.expect(200).text();
    assert_ne!(changed.headers["etag"], tag);
    assert_eq!(elements(&text, "item").len(), 1);
    assert!(text.contains("Short summary") && !text.contains("Original long text"));
    assert!(
        s.visit("/feed/?paged=2")
            .await
            .expect(200)
            .text()
            .contains("Older news")
    );
    s.visit("/feed/?paged=3").await.expect(404);
    s.visit("/feed/not-a-format/").await.expect(404);
    s.api(&a, "POST", "settings", json!({"posts_per_rss":101}))
        .await
        .expect(400);
}

#[tokio::test]
async fn site_and_per_entry_comment_feeds_are_always_anonymous() {
    assert!(include_str!("../wp-includes/feed-rss2-comments.php").contains("comment"));
    assert!(include_str!("../wp-includes/feed-atom-comments.php").contains("comment"));
    let s = Site::new(true);
    let a = s.admin().await;
    let first = create(&s, &a, "posts", json!({"title":"Trail","status":"publish"})).await;
    let second = create(
        &s,
        &a,
        "posts",
        json!({"title":"Forest","status":"publish"}),
    )
    .await;
    create(
        &s,
        &a,
        "comments",
        json!({"post":first,"content":"Accepted & public"}),
    )
    .await;
    create(
        &s,
        &a,
        "comments",
        json!({"post":first,"content":"Held in moderation","status":"hold"}),
    )
    .await;
    create(
        &s,
        &a,
        "comments",
        json!({"post":second,"content":"Forest response"}),
    )
    .await;
    for path in [
        "/comments/feed/",
        "/comments/feed/atom/",
        "/?feed=comments-rss2",
        "/?feed=comments-atom",
    ] {
        let text = s.visit(path).await.expect(200).text();
        Document::parse(&text).unwrap();
        assert!(text.contains("Accepted") && text.contains("Forest response"));
        assert!(!text.contains("Held in moderation") && !text.contains("admin@example.test"));
    }
    for path in ["/trail/feed/", "/trail/feed/atom/", "/?p=1&feed=rss2"] {
        let text = s.visit(path).await.expect(200).text();
        assert!(
            text.contains("#comment-1")
                && text.contains("Accepted")
                && !text.contains("Forest response")
        );
    }
    s.api(
        &a,
        "POST",
        "posts/1",
        json!({"password":"Protected synthetic post for feed"}),
    )
    .await
    .expect(200);
    let anon = s.request(&a, "GET", "/comments/feed/", &[], vec![]).await;
    assert!(
        anon.expect(200).text().contains("Forest response") && !anon.text().contains("Accepted")
    );
    s.request(&a, "GET", "/trail/feed/", &[], vec![])
        .await
        .expect(404);
    s.request(&a, "GET", "/?p=1&feed=atom", &[], vec![])
        .await
        .expect(404);
    s.visit("/comments/feed/rdf/").await.expect(404);
    s.api(&a, "POST", "settings", json!({"permalink_structure":""}))
        .await
        .expect(200);
    let plain = s.visit("/feed/").await.expect(200).text();
    assert!(plain.contains("/?p=2&amp;feed=rss2"));
}

#[tokio::test]
async fn sitemap_index_uses_provider_pages_and_respects_visibility_and_robots() {
    let official = include_str!("../wp-includes/sitemaps/class-wp-sitemaps.php");
    assert!(official.contains("wp-sitemap-") && official.contains("sitemap-subtype"));
    assert!(
        include_str!("../wp-includes/sitemaps/providers/class-wp-sitemaps-users.php")
            .contains("has_published_posts")
    );
    assert!(
        include_str!("../wp-includes/sitemaps/providers/class-wp-sitemaps-taxonomies.php")
            .contains("hide_empty")
    );
    let s = Site::new(true);
    let a = s.admin().await;
    let empty = s.visit("/wp-sitemap.xml").await.expect(200).text();
    assert_eq!(
        locations(&empty),
        [format!("{BASE}/wp-sitemap-posts-page-1.xml")]
    );
    let cat = create(&s, &a, "categories", json!({"name":"Public"})).await;
    let unused = create(&s, &a, "categories", json!({"name":"Hidden"})).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Visible story","status":"publish","categories":[cat]}),
    )
    .await;
    create(&s,&a,"posts",json!({"title":"Hidden story","status":"publish","categories":[unused],"password":"Test password for visibility"})).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Draft story","status":"draft"}),
    )
    .await;
    let index = s.visit("/wp-sitemap.xml").await;
    let tag = index.headers["etag"].to_str().unwrap();
    let text = index.expect(200).text();
    assert_eq!(
        Document::parse(&text)
            .unwrap()
            .root_element()
            .tag_name()
            .name(),
        "sitemapindex"
    );
    let list = locations(&text);
    for key in [
        "posts-post-1",
        "posts-page-1",
        "taxonomies-category-1",
        "users-1",
    ] {
        assert!(list.contains(&format!("{BASE}/wp-sitemap-{key}.xml")));
    }
    assert_eq!(list.len(), 4);
    let posts = s
        .visit("/wp-sitemap-posts-post-1.xml")
        .await
        .expect(200)
        .text();
    assert_eq!(locations(&posts), [format!("{BASE}/visible-story/")]);
    assert_eq!(
        s.visit("/?sitemap=posts&sitemap-subtype=post&paged=1")
            .await
            .expect(200)
            .text(),
        posts
    );
    assert_eq!(s.visit("/?sitemap=index").await.expect(200).text(), text);
    let terms = s
        .visit("/wp-sitemap-taxonomies-category-1.xml")
        .await
        .expect(200)
        .text();
    assert_eq!(locations(&terms), [format!("{BASE}/category/public/")]);
    assert_eq!(
        locations(&s.visit("/wp-sitemap-users-1.xml").await.expect(200).text()),
        [format!("{BASE}/author/admin/")]
    );
    assert_eq!(
        locations(&s.visit("/sitemap.xml").await.expect(200).text()).len(),
        2
    );
    assert!(
        s.visit("/robots.txt")
            .await
            .expect(200)
            .text()
            .contains("/wp-sitemap.xml")
    );
    s.request(
        &Client::default(),
        "GET",
        "/wp-sitemap.xml",
        &[("if-none-match", tag)],
        vec![],
    )
    .await
    .expect(304);
    for path in [
        "/wp-sitemap-posts-post-2.xml",
        "/wp-sitemap-posts-post-0.xml",
        "/wp-sitemap-posts-wp_block-1.xml",
        "/wp-sitemap-unknown-1.xml",
    ] {
        s.visit(path).await.expect(404);
    }
    s.api(&a, "POST", "settings", json!({"blog_public":false}))
        .await
        .expect(200);
    for path in [
        "/wp-sitemap.xml",
        "/sitemap.xml",
        "/wp-sitemap-posts-post-1.xml",
        "/?sitemap=index",
    ] {
        s.visit(path).await.expect(404);
    }
    assert!(
        !s.visit("/robots.txt")
            .await
            .expect(200)
            .text()
            .contains("Sitemap:")
    );
}

#[tokio::test]
async fn sitemap_pagination_has_no_duplicates_at_the_front_page_boundary() {
    let s = Site::new(true);
    let db = s.db();
    db.execute_batch(
        "WITH RECURSIVE seq(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM seq WHERE i<2000)
        INSERT INTO wp_posts(post_type,post_name,post_status,post_author,post_title)
        SELECT 'page','article-'||i,'publish',1,'Entry '||i FROM seq;",
    )
    .unwrap();
    drop(db);
    let index = locations(&s.visit("/wp-sitemap.xml").await.expect(200).text());
    assert_eq!(index.len(), 3);
    let mut items = locations(
        &s.visit("/wp-sitemap-posts-page-1.xml")
            .await
            .expect(200)
            .text(),
    );
    assert_eq!(items.len(), 2000);
    assert_eq!(items[0], format!("{BASE}/"));
    let last = locations(
        &s.visit("/wp-sitemap-posts-page-2.xml")
            .await
            .expect(200)
            .text(),
    );
    assert_eq!(last, [format!("{BASE}/article-2000/")]);
    items.extend(last);
    items.sort();
    items.dedup();
    assert_eq!(items.len(), 2001);
}
