mod common;
use common::Site;
use serde_json::{Value, json};

fn item(title: &str, answer: &str, open: bool, heading: &str) -> String {
    format!(
        r#"<!-- wp:accordion-item {{"openByDefault":{open}}} -->
<div class="wp-block-accordion-item">
<!-- wp:accordion-heading {heading} -->
<h3 class="wp-block-accordion-heading has-icon has-icon-right"><button type="button" class="wp-block-accordion-heading__toggle"><span class="wp-block-accordion-heading__toggle-title">{title}</span><span class="wp-block-accordion-heading__toggle-icon" aria-hidden="true">+</span></button></h3>
<!-- /wp:accordion-heading -->
<!-- wp:accordion-panel -->
<div role="region" class="wp-block-accordion-panel">{answer}</div>
<!-- /wp:accordion-panel --></div>
<!-- /wp:accordion-item -->"#
    )
}
fn group(items: &str, autoclose: bool) -> String {
    format!(
        r#"<!-- wp:accordion {{"autoclose":{autoclose},"headingLevel":2}} -->
<div role="group" class="wp-block-accordion">{items}</div>
<!-- /wp:accordion -->"#
    )
}
async fn put(s: &Site, body: &str) -> String {
    s.db()
        .execute("UPDATE wp_posts SET post_content=? WHERE ID=1", [body])
        .unwrap();
    s.visit("/hello-world/").await.expect(200).text()
}
#[tokio::test]
async fn panels_are_native_disclosures_with_independent_groups_and_contextual_nested_blocks() {
    let s = Site::new(false);
    let a = s.admin().await;
    let items = item(
        "Who <em>writes</em> &amp; why?",
        "<!-- wp:paragraph --><p>Author notes</p><!-- /wp:paragraph -->",
        true,
        "{}",
    ) + &item(
        "Second",
        "<!-- wp:post-title {\"level\":4} /-->",
        true,
        r#"{"level":5}"#,
    );
    let source = group(&items, true) + &group(&items, true) + &group(&items, false);
    let page = put(&s, &source).await;
    assert_eq!(
        page.matches("<details class=\"wp-block-accordion-item\"")
            .count(),
        6
    );
    assert_eq!(
        page.matches(
            "<summary><h2 class=\"wp-block-accordion-heading\">Who writes &amp; why?</h2>"
        )
        .count(),
        3
    );
    assert_eq!(
        page.matches("<summary><h5 class=\"wp-block-accordion-heading\">Second</h5>")
            .count(),
        3
    );
    assert_eq!(page.matches("Author notes").count(), 3);
    assert_eq!(page.matches("wp-block-post-title").count(), 3);
    assert!(!page.contains("toggle-icon") && !page.contains("data-wp-"));
    let groups: Vec<_> = page
        .split("name=\"wpr-accordion-")
        .skip(1)
        .map(|token| token.split_once('"').unwrap().0)
        .collect();
    assert_eq!(groups.len(), 4);
    assert_eq!(groups[0], groups[1]);
    assert_eq!(groups[2], groups[3]);
    assert_ne!(groups[0], groups[2]);
    let opened = page
        .split("<details ")
        .skip(1)
        .filter(|t| t.split_once('>').unwrap().0.contains(" open"))
        .count();
    assert_eq!(opened, 4);
    let item = s
        .api(&a, "GET", "posts/1?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(item["content"]["raw"], source);
    assert!(
        item["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("<summary>")
    );
    let schema = s
        .api(&a, "GET", "block-types/core/accordion", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(schema["is_dynamic"], true);
    assert_eq!(schema["attributes"]["autoclose"]["default"], false);
}
#[tokio::test]
async fn malformed_or_large_groups_keep_their_saved_fallback_and_native_details_keep_open() {
    let s = Site::new(false);
    let incomplete = item("Title", "<p>Fallback answer</p>", false, "{}")
        .replace("wp-block-accordion-heading__toggle-title", "unrecognized");
    let body = group(&incomplete, false);
    let page = put(&s, &body).await;
    assert!(!page.contains("<details class=\"wp-block-accordion-item\""));
    assert!(page.contains("Fallback answer"));
    let too_many = group(&item("Title", "<p>More</p>", false, "{}").repeat(33), false);
    let page = put(&s, &too_many).await;
    assert_eq!(page.matches("<p>More</p>").count(), 33);
    assert!(!page.contains("<details class=\"wp-block-accordion-item\""));
    let native = r#"<!-- wp:details {"showContent":true} -->
<details class="wp-block-details" open name="custom"><summary>More</summary><!-- wp:paragraph --><p>Body</p><!-- /wp:paragraph --></details>
<!-- /wp:details -->"#;
    let page = put(&s, native).await;
    assert!(page.contains("<details class=\"wp-block-details\" open"));
    assert!(!page.contains("name=\"custom\""));
    let actor = s.admin().await;
    s.api(
        &actor,
        "POST",
        "block-renderer/core/accordion",
        json!({"attributes":{"autoclose":true}}),
    )
    .await
    .expect(200);
}
