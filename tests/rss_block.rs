//! Local-only public article feed resolution. No network or URL fetches.
mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};

async fn create(s: &Site, a: &Client, route: &str, data: Value) -> i64 {
    s.api(a, "POST", route, data).await.expect(201).json()["id"]
        .as_i64()
        .unwrap()
}
async fn preview(s: &Site, a: &Client, attrs: Value) -> String {
    s.api(
        a,
        "POST",
        "block-renderer/core/rss",
        json!({"attributes":attrs}),
    )
    .await
    .expect(200)
    .json()["rendered"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn local_feed_block_matches_public_links_and_omits_protected_records_even_in_admin_previews()
{
    let props: Value =
        serde_json::from_str(include_str!("../wp-includes/blocks/rss/block.json")).unwrap();
    let s = Site::new(true);
    let a = s.admin().await;
    let item = s
        .api(&a, "GET", "block-types/core/rss", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(item["is_dynamic"], true);
    assert_eq!(item["attributes"], props["attributes"]);
    let cat = create(&s, &a, "categories", json!({"name":"Trail"})).await;
    for (slug, title, day) in [("old", "Older", 1), ("new", "Snow & Sun", 2)] {
        create(&s,&a,"posts",json!({"title":title,"slug":slug,"date_gmt":format!("2001-01-0{day}T12:00:00"),"status":"publish","categories":[cat],"excerpt":"Clear tracks after snow","content":"not the excerpt"})).await;
    }
    create(&s,&a,"posts",json!({"title":"Protected title","password":"private-passphrase-for-test","status":"publish","categories":[cat]})).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Draft title","status":"draft","categories":[cat]}),
    )
    .await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Private title","status":"private","categories":[cat]}),
    )
    .await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Another category","status":"publish"}),
    )
    .await;

    let url = format!("{BASE}/category/trail/feed/");
    let attrs = json!({"feedURL":url,"displayAuthor":true,"displayDate":true,"displayExcerpt":true,"excerptLength":2,
        "blockLayout":"grid","columns":4,"openInNewTab":true,"itemsToShow":20});
    let html = preview(&s, &a, attrs.clone()).await;
    assert!(
        html.contains("wp-block-rss is-grid columns-4 has-dates has-authors has-excerpts"),
        "{html}"
    );
    assert!(
        html.contains("by admin")
            && html.contains("2001-01-02")
            && html.contains("Clear tracks […]"),
        "{html}"
    );
    assert!(
        html.contains("Snow &amp; Sun")
            && html.contains(r#"target="_blank""#)
            && html.contains("noopener noreferrer")
    );
    assert_eq!(html.matches(r#"class="wp-block-rss__item""#).count(), 2);
    let xml = s.visit("/category/trail/feed/").await.expect(200).text();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let targets = doc
        .descendants()
        .filter(|n| n.has_tag_name("item"))
        .map(|n| {
            n.children()
                .find(|n| n.has_tag_name("link"))
                .unwrap()
                .text()
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        targets,
        vec![format!("{BASE}/new/"), format!("{BASE}/old/")]
    );
    assert!(html.find(targets[0]).unwrap() < html.find(targets[1]).unwrap());
    for hidden in [
        "Protected title",
        "Draft title",
        "Private title",
        "Another category",
        "not the excerpt",
        "after snow",
    ] {
        assert!(!html.contains(hidden), "{hidden}");
    }
    let source = format!("<!-- wp:rss {attrs} /-->");
    let page = create(
        &s,
        &a,
        "pages",
        json!({"title":"News","slug":"news","status":"publish","content":source}),
    )
    .await;
    let public = s.visit("/news/").await.expect(200).text();
    let api = s
        .visit(&format!("/wp-json/wp/v2/pages/{page}"))
        .await
        .expect(200)
        .json();
    assert!(public.contains(&html));
    assert_eq!(api["content"]["rendered"], html);
}

#[tokio::test]
async fn feed_pages_use_the_native_item_count_and_do_not_expand_their_own_content() {
    let s = Site::new(true);
    let a = s.admin().await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Earlier","status":"publish","date_gmt":"2001-03-01T00:00:00"}),
    )
    .await;
    create(&s,&a,"posts",json!({"title":"Journal","slug":"journal","status":"publish","date_gmt":"2001-03-02T00:00:00",
        "content":r#"<!-- wp:rss {"feedURL":"/feed/","displayExcerpt":true} /-->"#})).await;
    s.api(&a, "POST", "settings", json!({"posts_per_rss":1}))
        .await
        .expect(200);
    for path in ["/feed/", "/feed/rss2/", "/?feed=atom", "/rss/", "/rdf/"] {
        let html = preview(&s, &a, json!({"feedURL":path,"itemsToShow":5})).await;
        assert_eq!(
            html.matches(r#"class="wp-block-rss__item""#).count(),
            1,
            "{path}: {html}"
        );
        assert!(html.contains("Journal") && !html.contains("Earlier"));
    }
    let page = preview(&s, &a, json!({"feedURL":"/?feed=rss2&paged=2"})).await;
    assert!(page.contains("Earlier") && !page.contains("Journal"));
    let search = preview(&s, &a, json!({"feedURL":"/?feed=rss2&s=Earlier"})).await;
    assert!(search.contains("Earlier") && !search.contains("Journal"));
    let html = s.visit("/journal/").await.expect(200).text();
    assert_eq!(html.matches("wp-block-rss__item-title").count(), 1);
    let xml = s.visit("/feed/").await.expect(200).text();
    assert_eq!(xml.matches("wp-block-rss__item-title").count(), 1);
    let resp = s
        .api(
            &a,
            "GET",
            "block-renderer/core/rss?attributes[feedURL]=%2Ffeed%2F&attributes[displayAuthor]=true",
            Value::Null,
        )
        .await;
    assert!(
        resp.expect(200).json()["rendered"]
            .as_str()
            .unwrap()
            .contains("by admin")
    );
}

#[tokio::test]
async fn unavailable_or_nonlocal_feeds_never_invoke_a_fetch_or_displace_a_sibling() {
    let s = Site::new(true);
    let a = s.admin().await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Local story","status":"publish"}),
    )
    .await;
    for path in [
        "",
        BASE,
        "/",
        "//example.invalid/feed/",
        "https://example.invalid/feed/",
        "/?s=Local",
        "/feed/unknown",
        "/comments/feed/",
        "/?feed=comments-rss2",
        "/?feed=rss2&status=private",
        "/category/no-match/feed/",
        "/feed/?paged=999",
        "/sites/other/feed/",
        "/feed/#section",
    ] {
        assert_eq!(preview(&s, &a, json!({"feedURL":path})).await, "", "{path}");
    }
    let external = r#"<!-- wp:rss {"feedURL":"https://example.invalid/feed/"} /-->"#;
    let body = format!(
        "{}{}<!-- wp:paragraph --><p>Still here</p><!-- /wp:paragraph -->",
        external,
        r#"<!-- wp:rss {"feedURL":"/feed/"} /-->"#.repeat(10)
    );
    create(
        &s,
        &a,
        "pages",
        json!({"title":"Links","slug":"links","content":body,"status":"publish"}),
    )
    .await;
    let html = s.visit("/links/").await.expect(200).text();
    assert!(html.contains("Still here") && !html.contains("example.invalid"));
    assert_eq!(html.matches("wp-block-rss__item-title").count(), 7);
}
