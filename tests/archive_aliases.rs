mod common;
use common::{Client, Site};
use serde_json::json;
use wordpress_rust::{db, extensions};

async fn sample(kind: &str) -> (Site, Client) {
    let site = Site::new(true);
    let a = site.admin().await;
    if kind == "book" {
        extensions::install(&site.db(), include_bytes!("../docs/examples/library.json")).unwrap();
        site.api(&a, "POST", "plugins/library", json!({"status":"active"}))
            .await
            .expect(200);
    }
    for n in 1..=4 {
        let state = if n == 4 { "draft" } else { "publish" };
        site.api(&a,"POST",kind,json!({
            "title":format!("City Guide {n}"),"content":"tokyo/osaka ＧＵＩＤＥ 旅行",
            "date_gmt":format!("2024-04-04T0{n}:00:00"),"slug":format!("sample-{n}"),"status":state,
        })).await.expect(201);
    }
    for key in ["posts_per_page", "posts_per_rss"] {
        db::set(&site.db(), key, "1").unwrap();
    }
    (site, a)
}

fn only_second(html: &str, url: &str) {
    assert!(html.contains("City Guide 2"), "{url}");
    for name in ["City Guide 1", "City Guide 3", "City Guide 4"] {
        assert!(!html.contains(name), "{url} leaked {name}");
    }
}

#[tokio::test]
async fn search_aliases_share_public_filters_and_paginate_through_normalized_parameters() {
    let (s, a) = sample("posts").await;
    s.api(&a,"POST","posts",json!({"status":"publish","title":"City Guide locked","content":"tokyo/osaka 旅行","password":"local-fixture-only"})).await.expect(201);
    for path in [
        "/search/city+guide",
        "/search/city%20guide",
        "/search/tokyo/osaka",
        "/search/%E6%97%85%E8%A1%8C",
    ] {
        for ending in ["/page/2/", "/page/2/feed/", "/?paged=2"] {
            let url = format!("{path}{ending}");
            let html = s.visit(&url).await.expect(200).text();
            only_second(&html, &url);
            assert!(!html.contains("locked"));
        }
    }
    let bare = s
        .visit("/search/city+guide/?post_type=post&orderby=ID&order=asc&debug=1")
        .await
        .expect(200)
        .text();
    assert!(bare.contains("City Guide 1"));
    assert!(
        bare.contains("/?paged=2&amp;post_type=post&amp;s=city+guide&amp;orderby=id&amp;order=asc")
    );
    assert!(!bare.contains("debug=1"));
    let escaped = s.visit("/search/A%26B/").await.expect(200).text();
    assert!(escaped.contains("A&amp;B"));
    for path in [
        "/search/city/page/0/",
        "/search/city/page/4/",
        "/search/city/page/4/feed/",
        "/search/city/?post_type=revision",
        "/search/notes%0Ahere/",
    ] {
        s.visit(path).await.expect(404);
    }
}

#[tokio::test]
async fn author_and_local_date_pagers_use_the_base_not_the_previous_suffix() {
    let (s, _) = sample("posts").await;
    for root in ["/author/admin", "/2024", "/2024/04", "/2024/04/04"] {
        let path = format!("{root}/page/2/");
        let html = s.visit(&path).await.expect(200).text();
        only_second(&html, &path);
        assert!(html.contains(&format!("{root}/?paged=3")), "{root}");
        assert!(!html.contains("/page/2/?paged="));
        let feed = s.visit(&format!("{path}feed/")).await.expect(200).text();
        only_second(&feed, &path);
        s.visit(&format!("{root}/page/4/")).await.expect(404);
    }
    for url in [
        "/author/unknown/page/2/",
        "/2024/02/30/page/1/",
        "/2024/page/0/",
        "/2024/13/page/2/",
    ] {
        s.visit(url).await.expect(404);
    }
}

#[tokio::test]
async fn active_post_type_controls_search_and_archive_aliases() {
    let (s, a) = sample("book").await;
    for url in [
        "/book/page/2/",
        "/book/page/2/feed/",
        "/search/city/page/2/?post_type=book",
        "/search/city/page/2/feed/?post_type=book",
    ] {
        only_second(&s.visit(url).await.expect(200).text(), url);
    }
    s.api(&a, "POST", "plugins/library", json!({"status":"inactive"}))
        .await
        .expect(200);
    for url in [
        "/book/page/2/",
        "/book/page/2/feed/",
        "/search/city/?post_type=book",
        "/search/city/feed/?post_type=book",
    ] {
        s.visit(url).await.expect(404);
    }
}

#[tokio::test]
async fn real_and_historical_article_paths_are_not_reinterpreted_as_search_requests() {
    let (s, a) = sample("posts").await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"permalink_structure":"/search/%postname%/"}),
    )
    .await
    .expect(200);
    let article=s.api(&a,"POST","posts",json!({
        "title":"Quiet route","slug":"city","status":"publish","content":"Exact article link"
    })).await.expect(201).json();
    assert_eq!(article["link"], format!("{}/search/city/", common::BASE));
    let html = s.visit("/search/city/").await.expect(200).text();
    assert!(html.contains("Exact article link") && !html.contains("City Guide 3"));
    let path = format!("posts/{}", article["id"]);
    let moved = s
        .api(
            &a,
            "POST",
            &path,
            json!({"slug":"places","version":article["version"]}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(moved["link"], format!("{}/search/places/", common::BASE));
    let reply = s.visit("/search/city/").await;
    assert_eq!(
        reply.expect(301).headers["location"],
        format!("{}/search/places/", common::BASE)
    );
    assert!(
        s.visit("/?s=city")
            .await
            .expect(200)
            .text()
            .contains("City Guide 3")
    );
}
