mod common;
use common::{Client, Site};
use serde_json::{Value, json};

const GROUP: &str = r#"<!-- wp:tabs {"activeTabIndex":1} --><div class="wp-block-tabs">
<!-- wp:tab-list {"ariaLabel":"Travel & books"} --><div class="wp-block-tab-list" role="tablist"><button type="button"><strong>One</strong> &amp; only</button><button type="button">二つ目</button></div><!-- /wp:tab-list -->
<!-- wp:tab-panels --><div class="wp-block-tab-panels">
<!-- wp:tab-panel --><div class="wp-block-tab-panel"><!-- wp:paragraph --><p>First entry</p><!-- /wp:paragraph --></div><!-- /wp:tab-panel -->
<!-- wp:tab-panel --><div class="wp-block-tab-panel"><!-- wp:post-title /--><!-- wp:paragraph --><p>Second entry</p><!-- /wp:paragraph --></div><!-- /wp:tab-panel -->
</div><!-- /wp:tab-panels -->
</div><!-- /wp:tabs -->"#;

async fn article(s: &Site, a: &Client, title: &str, content: &str) -> Value {
    s.api(
        a,
        "POST",
        "posts",
        json!({"title":title,"status":"publish","content":content}),
    )
    .await
    .expect(201)
    .json()
}

#[tokio::test]
async fn saved_tabs_preserve_source_nested_content_and_are_usable_without_scripts() {
    let s = Site::new(true);
    let a = s.admin().await;
    let post = article(&s, &a, "Journeys", GROUP).await;
    assert_eq!(post["content"]["raw"], GROUP);
    let rest = s
        .api(
            &Client::default(),
            "GET",
            &format!("posts/{}", post["id"]),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    let html = rest["content"]["rendered"].as_str().unwrap();
    for part in [
        "wp-block-tabs wpr-tabs",
        "Travel &amp; books",
        "One &amp; only",
        "二つ目",
        "First entry",
        "Second entry",
        "Journeys",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert_eq!(html.matches("<details ").count(), 2);
    assert_eq!(html.matches("<summary>").count(), 2);
    let (first, second) = html.split_once("</details>").unwrap();
    assert!(
        !first.contains(" open") && second.contains(" open"),
        "{html}"
    );
    assert!(!html.contains("<button") && !html.contains("<script"));
    let page = s.visit("/journeys/").await.expect(200).text();
    assert_eq!(page.matches("/assets/public-tabs.js").count(), 1);
    let script = s.visit("/assets/public-tabs.js").await;
    assert!(script.expect(200).text().contains("aria-selected"));
    article(&s, &a, "Plain", "<p>Body</p>").await;
    assert!(
        !s.visit("/plain/")
            .await
            .expect(200)
            .text()
            .contains("/assets/public-tabs.js")
    );
}

#[tokio::test]
async fn local_panel_labels_nested_groups_and_incomplete_lists_keep_all_body_text() {
    let s = Site::new(true);
    let a = s.admin().await;
    let raw = format!(
        "{}{}{}",
        r#"<!-- wp:tabs {"activeTabIndex":50} --><!-- wp:tab-list /--><!-- wp:tab-panels --><!-- wp:tab-panel {"label":"First <label>"} -->"#,
        GROUP,
        r#"<!-- /wp:tab-panel --><!-- /wp:tab-panels --><!-- /wp:tabs -->"#
    );
    let post = article(&s, &a, "Grouped", &raw).await;
    let rendered = post["content"]["rendered"].as_str().unwrap();
    assert_eq!(
        rendered.matches("wp-block-tabs wpr-tabs").count(),
        2,
        "{rendered}"
    );
    assert_eq!(rendered.matches("<details ").count(), 3);
    assert!(rendered.contains("First &lt;label&gt;"));
    for invalid in [
        GROUP.replace(r#"<button type="button">二つ目</button>"#, ""),
        GROUP.replace(
            "<!-- wp:tab-panels -->",
            "<!-- wp:paragraph --><p>Extra</p><!-- /wp:paragraph --><!-- wp:tab-panels -->",
        ),
        GROUP.replace("<strong>One</strong>", "<a href=\"/\">One</a>"),
    ] {
        let post = article(&s, &a, "Incomplete", &invalid).await;
        let body = post["content"]["rendered"].as_str().unwrap();
        assert!(!body.contains("wpr-tabs"), "{body}");
        assert!(body.contains("First entry") && body.contains("Second entry"));
    }
}
