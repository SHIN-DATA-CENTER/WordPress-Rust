mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::io::Cursor;
use wordpress_rust::wxr;

async fn create(site: &Site, a: &Client, route: &str, body: Value) -> Value {
    site.api(a, "POST", route, body).await.expect(201).json()
}
fn block(name: &str, a: Value) -> String {
    format!("<!-- wp:latest-{name} {a} /-->")
}
async fn preview(s: &Site, a: &Client, kind: &str, attrs: Value) -> String {
    let r = s
        .api(
            a,
            "POST",
            &format!("block-renderer/core/latest-{kind}"),
            json!({"attributes":attrs}),
        )
        .await
        .expect(200)
        .json();
    r["rendered"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn filtered_grid_uses_byline_local_time_sized_link_and_excerpt_rules() {
    let s = Site::new(true);
    let a = s.admin().await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"timezone":"Asia/Tokyo","date_format":"Y-m-d H:i"}),
    )
    .await
    .expect(200);
    s.db()
        .execute("UPDATE wp_users SET display_name='M & N' WHERE ID=1", [])
        .unwrap();
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(600, 400)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let photo = s
        .request(
            &a,
            "POST",
            "/wp-json/wp/v2/media",
            &[
                ("content-type", "image/png"),
                ("content-disposition", "attachment; filename=first.png"),
            ],
            bytes.into_inner(),
        )
        .await
        .expect(201)
        .json();
    let category = create(&s, &a, "categories", json!({"name":"Reports"})).await;
    let first=create(&s,&a,"posts",json!({"title":"First story","status":"publish","date_gmt":"2024-04-02T17:20:00","content":"<p>One &amp; <em>two</em></p><p>three four</p>","featured_media":photo["id"],"categories":[category["id"]]})).await;
    create(&s,&a,"posts",json!({"title":"Last story","status":"publish","content":"This should not be used","excerpt":"An explicit full excerpt","categories":[category["id"]]})).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Unrelated","status":"publish"}),
    )
    .await;
    let attrs = json!({
        "categories":[{"id":category["id"]}],"selectedAuthor":first["author"],
        "order":"asc","orderBy":"title","displayAuthor":true,"displayPostDate":true,
        "displayFeaturedImage":true,"featuredImageSizeSlug":"medium","featuredImageSizeWidth":180,
        "featuredImageAlign":"right","addLinkToFeaturedImage":true,
        "displayPostContent":true,"excerptLength":3,"layout":{"type":"grid","columnCount":2}
    });
    let article = create(
        &s,
        &a,
        "pages",
        json!({"title":"Recent","status":"publish","content":block("posts",attrs.clone())}),
    )
    .await;
    let html = article["content"]["rendered"].as_str().unwrap();
    let sized = photo["media_details"]["sizes"]["medium"]["source_url"]
        .as_str()
        .unwrap()
        .trim_start_matches(BASE);
    for value in [
        "wp-block-latest-posts__list is-grid columns-2 has-dates has-author",
        "First story",
        "Last story",
        "by M &amp; N",
        "2024-04-03 02:20",
        "2024-04-03T02:20:00+09:00",
        "wp-block-latest-posts__featured-image alignright",
        sized,
        "aria-label=\"First story\"",
        "width=\"180\"",
        "height=\"120\"",
        "One &amp; two…",
        "wp-block-latest-posts__read-more",
        "An explicit full excerpt",
    ] {
        assert!(html.contains(value), "{value}: {html}");
    }
    for omitted in [
        "three four",
        "Unrelated",
        "This should not be used",
        "admin@example.test",
        "style=",
    ] {
        assert!(!html.contains(omitted), "{omitted}: {html}");
    }
    assert!(html.find("First story").unwrap() < html.find("Last story").unwrap());
    let actual = s.visit("/recent/").await.expect(200).text();
    assert!(actual.contains(sized) && actual.contains("One &amp; two…"));
    let rest = preview(&s, &a, "posts", attrs).await;
    assert!(rest.contains(sized));
    let hidden = preview(&s, &a, "posts", json!({"selectedAuthor":9999})).await;
    assert!(!hidden.contains("First story"));
    let legacy = preview(
        &s,
        &a,
        "posts",
        json!({"postLayout":"grid","columns":9,"postsToShow":1}),
    )
    .await;
    assert!(legacy.contains("is-grid columns-6"));
    assert_eq!(
        legacy.matches("wp-block-latest-posts__post-title").count(),
        1
    );
    assert!(!legacy.contains("__post-excerpt") && !legacy.contains("__post-author"));
}

#[tokio::test]
async fn full_articles_use_real_content_and_bound_recursion_in_public_routes_and_feeds() {
    let s = Site::new(true);
    let a = s.admin().await;
    let source = block(
        "posts",
        json!({"displayPostContent":true,"displayPostContentRadio":"full_post"}),
    );
    create(&s,&a,"posts",json!({"title":"Section","status":"publish","content":format!("<p>{}</p><!-- wp:post-title /--><p>Full content marker</p>","w".repeat(5200))})).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Circle","status":"publish","content":format!("<p>Only once</p>{source}")}),
    )
    .await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Private","status":"private","content":"No private content"}),
    )
    .await;
    create(&s,&a,"posts",json!({"title":"Protected","status":"publish","password":"fixture-password","content":"No protected content"})).await;
    create(
        &s,
        &a,
        "pages",
        json!({"title":"Index","status":"publish","content":source}),
    )
    .await;
    let page = s.visit("/index/").await.expect(200).text();
    // Two public articles have full-body slots. The nested recent list
    // inside Circle can still show links but cannot expand bodies again.
    assert_eq!(
        page.matches("wp-block-latest-posts__post-full-content")
            .count(),
        2
    );
    for expected in ["wp-block-post-title", "Full content marker", "Only once"] {
        assert_eq!(page.matches(expected).count(), 1, "{expected}");
    }
    assert!(!page.contains("No protected content") && !page.contains("No private content"));
    let circle = s.visit("/circle/").await.expect(200).text();
    assert_eq!(circle.matches("Only once").count(), 1);
    assert_eq!(circle.matches("Full content marker").count(), 1);
    let feed = s.visit("/feed/").await.expect(200).text();
    assert!(
        feed.contains("Full content marker")
            && !feed.contains("No private content")
            && !feed.contains("No protected content")
    );
}

#[tokio::test]
async fn discussion_content_modes_use_only_approved_public_rows_and_never_reveal_email() {
    let s = Site::new(true);
    let a = s.admin().await;
    let empty = preview(&s, &a, "comments", json!({})).await;
    assert!(empty.contains("no-comments") && empty.contains("No comments to show."));
    let parent = create(
        &s,
        &a,
        "posts",
        json!({"title":"River & sky","status":"publish","comment_status":"open"}),
    )
    .await;
    let comment=create(&s,&a,"comments",json!({"post":parent["id"],"date_gmt":"2025-05-09T12:34:56","content":"<strong>Begin</strong> &amp; two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty marker [gallery]"})).await;
    s.db().execute("UPDATE wp_comments SET comment_author='Jun & Mei',comment_author_url='https://example.test/author/' WHERE comment_ID=?",[comment["id"].as_i64().unwrap()]).unwrap();
    create(
        &s,
        &a,
        "comments",
        json!({"post":parent["id"],"status":"hold","content":"Awaiting review"}),
    )
    .await;
    let custom = create(
        &s,
        &a,
        "comments",
        json!({"post":parent["id"],"content":"Internal note"}),
    )
    .await;
    s.db()
        .execute(
            "UPDATE wp_comments SET comment_type='order_note' WHERE comment_ID=?",
            [custom["id"].as_i64().unwrap()],
        )
        .unwrap();
    let html = preview(&s, &a, "comments", json!({"commentsToShow":100})).await;
    for expected in [
        "has-avatars has-dates has-excerpts",
        "wp-block-latest-comments__comment-avatar",
        "Jun &amp; Mei",
        "https://example.test/author/",
        "River &amp; sky",
        "#comment-1",
        "2025-05-09T12:34:56+00:00",
        "Begin &amp; two",
        "…",
    ] {
        assert!(html.contains(expected), "{expected}: {html}");
    }
    for hidden in [
        "Awaiting review",
        "Internal note",
        "admin@example.test",
        "<strong>",
        "marker",
        "&amp;amp;",
    ] {
        assert!(!html.contains(hidden), "{hidden}: {html}");
    }
    let minimal=preview(&s,&a,"comments",json!({"displayAvatar":false,"displayDate":false,"displayContent":"full","displayExcerpt":false})).await;
    assert!(minimal.contains("Jun &amp; Mei"));
    for hidden in [
        "has-avatars",
        "has-excerpts",
        "__comment-avatar",
        "__comment-date",
        "Begin",
        "marker",
    ] {
        assert!(!minimal.contains(hidden), "{hidden}: {minimal}");
    }
    let none = preview(&s, &a, "comments", json!({"displayContent":"none"})).await;
    assert!(!none.contains("has-excerpts") && !none.contains("Begin"));
    create(&s,&a,"pages",json!({"title":"Replies","status":"publish","content":block("comments",json!({"displayContent":"full"}))})).await;
    let page = s.visit("/replies/").await.expect(200).text();
    assert!(
        page.contains("<strong>Begin</strong>") && page.contains("marker [gallery]"),
        "{page}"
    );
    assert!(!page.contains("Internal note") && !page.contains("Awaiting review"));
    s.api(
        &a,
        "POST",
        &format!("posts/{}", parent["id"]),
        json!({"status":"draft"}),
    )
    .await
    .expect(200);
    let removed = s.visit("/replies/").await.expect(200).text();
    assert!(removed.contains("No comments to show.") && !removed.contains("marker [gallery]"));
}

#[tokio::test]
async fn unresolved_author_and_category_mappings_do_not_expand_to_every_post() {
    let s = Site::new(true);
    let a = s.admin().await;
    let unknown = [
        block("posts", json!({"selectedAuthor":77})),
        block("posts", json!({"categories":[{"id":89}]})),
    ]
    .join("");
    create(
        &s,
        &a,
        "pages",
        json!({"title":"Unavailable","status":"publish","content":unknown}),
    )
    .await;
    let xml = wxr::export(&s.db(), BASE).unwrap();
    let out = Site::new(false);
    let report = wxr::import(
        &out.db(),
        "https://destination.example.test",
        &xml,
        None,
        false,
    )
    .unwrap();
    assert_eq!(report.missing_block_ids, 2);
    let list = out
        .visit("/wp-json/wp/v2/pages?slug=unavailable")
        .await
        .expect(200)
        .json();
    let html = list[0]["content"]["rendered"].as_str().unwrap();
    assert_eq!(html.matches("wp-block-latest-posts__list").count(), 2);
    assert!(
        !html.contains("wp-block-latest-posts__post-title"),
        "{html}"
    );
}
