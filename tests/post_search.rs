mod common;
use common::{Client, Site};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use wordpress_rust::db;

async fn sample() -> Site {
    let site = Site::new(true);
    let admin = site.admin().await;
    for (index, (title, excerpt, content)) in [
        ("Blue City Guide", "", "morning"),
        ("Guide to City Blue", "", "night"),
        ("Blue alone", "City", "Guide night"),
        ("Reading", "Blue City Guide", "night"),
        ("Monday", "", "Blue City Guide"),
        ("Elsewhere", "", "City sky Guide Blue"),
        ("Green", "", "map"),
    ]
    .into_iter()
    .enumerate()
    {
        let n = index + 1;
        let result = site
            .api(
                &admin,
                "POST",
                "posts",
                json!({"title":title,"content":content,"excerpt":excerpt,"status":"publish",
            "date_gmt":format!("2024-04-{n:02}T00:00:00"),"slug":format!("post-{n}")}),
            )
            .await;
        assert_eq!(result.expect(201).json()["id"], n);
    }
    for (title, status, password) in [
        ("Draft", "draft", ""),
        ("Private", "private", ""),
        ("Locked", "publish", "local-test-only"),
    ] {
        site.api(
            &admin,
            "POST",
            "posts",
            json!({"title":format!("Blue City Guide {title}"),"password":password,"status":status}),
        )
        .await
        .expect(201);
    }
    site
}

async fn results(site: &Site, path: &str, query: &str) -> Vec<i64> {
    let separator = if path.contains('?') { '&' } else { '?' };
    let path = format!(
        "{path}{separator}search={}",
        utf8_percent_encode(query, NON_ALPHANUMERIC)
    );
    let rows = site
        .api(&Client::default(), "GET", &path, Value::Null)
        .await;
    let list = rows.expect(200).json();
    let ids = list
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_i64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.headers["x-wp-total"], ids.len().to_string(), "{query}");
    ids
}

#[tokio::test]
async fn positive_terms_can_match_different_columns_but_phrases_and_exclusions_do_not_leak() {
    let site = sample().await;
    let by_id = "posts?orderby=id&order=asc";
    for query in [
        "Blue+City,Guide",
        "blue CITY guide",
        "A the blue of City\tguide",
        "Blue city gui\nde",
        "ＢＬＵＥ City Guide",
    ] {
        assert_eq!(
            results(&site, by_id, query).await,
            [1, 2, 3, 4, 5, 6],
            "{query}"
        );
    }
    assert_eq!(
        results(&site, by_id, r#""Blue City Guide""#).await,
        [1, 4, 5]
    );
    assert_eq!(
        results(&site, by_id, r#"Blue "City Guide" -night"#).await,
        [1, 5]
    );
    assert_eq!(
        results(&site, by_id, "blue guide -night -sky").await,
        [1, 5]
    );
    assert_eq!(results(&site, by_id, "-blue -night").await, [7]);
    assert_eq!(
        results(
            &site,
            "posts?search_columns=post_title&orderby=id&order=asc",
            "guide blue -night"
        )
        .await,
        [1, 2]
    );
    assert!(
        results(&site, by_id, "blue \" city \" no-result")
            .await
            .is_empty()
    );
    assert_eq!(
        results(
            &site,
            "posts?search_columns=post_title,post_content",
            "blue city guide"
        )
        .await,
        [6, 5, 2, 1]
    );
    assert_eq!(
        results(&site, "posts?search_columns=post_excerpt", "-blue City").await,
        [3]
    );
    let g = Client::default();
    for route in [
        "posts?orderby=relevance",
        "posts?orderby=relevance&search=",
        "posts?search=blue%00city",
    ] {
        site.api(&g, "GET", route, Value::Null).await.expect(400);
    }
}

#[tokio::test]
async fn ranked_search_respects_sentence_all_any_excerpt_body_and_fallback_order() {
    let site = sample().await;
    let q = "blue city guide";
    assert_eq!(results(&site, "posts", q).await, [6, 5, 4, 3, 2, 1]);
    assert_eq!(
        results(&site, "posts?orderby=relevance", q).await,
        [1, 2, 3, 4, 5, 6]
    );
    assert_eq!(results(&site, "search", q).await, [1, 2, 3, 4, 5, 6]);
    assert_eq!(results(&site, "search", "blue").await, [3, 2, 1, 6, 5, 4]);
    assert_eq!(
        results(&site, "search", "blue city guide -sky").await,
        [2, 1, 3, 5, 4]
    );
    assert_eq!(results(&site, "search", "-night").await, [7, 6, 5, 1]);
    let page = site
        .visit("/wp-json/wp/v2/search?search=blue+city+guide&per_page=2&page=2")
        .await;
    assert_eq!(page.expect(200).json()[0]["id"], 3);
    assert_eq!(page.headers["x-wp-total"], "6");
    assert_eq!(page.headers["x-wp-totalpages"], "3");
}

#[tokio::test]
async fn archives_and_page_links_keep_search_order_but_feeds_stay_chronological() {
    let site = sample().await;
    db::set(&site.db(), "posts_per_page", "2").unwrap();
    let q = "s=blue+city+guide";
    for url in [
        format!("/?{q}"),
        format!("/?post_type=post&{q}"),
        format!("/?year=2024&{q}"),
    ] {
        let html = site.visit(&url).await.expect(200).text();
        assert!(
            html.contains(">Blue City Guide</a>") && html.contains(">Guide to City Blue</a>"),
            "{url}"
        );
        assert!(!html.contains(">Elsewhere</a>") && !html.contains("Guide Locked"));
    }
    let page_two = site
        .visit(&format!("/?{q}&paged=2"))
        .await
        .expect(200)
        .text();
    assert!(page_two.contains(">Blue alone</a>") && page_two.contains(">Reading</a>"));
    let chronological = site
        .visit(&format!("/?{q}&orderby=date"))
        .await
        .expect(200)
        .text();
    assert!(chronological.contains(">Elsewhere</a>") && chronological.contains(">Monday</a>"));
    assert!(chronological.contains("paged=2&amp;s=blue+city+guide&amp;orderby=date"));
    let ascending = site
        .visit(&format!("/?{q}&orderby=ID&order=ASC"))
        .await
        .expect(200)
        .text();
    assert!(ascending.contains("paged=2&amp;s=blue+city+guide&amp;orderby=id&amp;order=asc"));
    let feed = site
        .visit(&format!("/?feed=rss2&{q}"))
        .await
        .expect(200)
        .text();
    assert!(feed.find("Elsewhere").unwrap() < feed.find("Monday").unwrap());
    assert!(feed.find("Monday").unwrap() < feed.find("Blue City Guide").unwrap());
    assert!(
        !feed.contains("Guide Locked")
            && !feed.contains("Guide Private")
            && !feed.contains("Guide Draft")
    );
}
