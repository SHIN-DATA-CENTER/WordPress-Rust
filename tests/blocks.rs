mod common;
use common::*;
use serde_json::{Value, json};

#[tokio::test]
async fn pinned_metadata_authenticated_editor_and_rest_preview() {
    let s = Site::new(true);
    let a = s.admin().await;
    s.visit("/wp-admin/editor.js").await.expect(303);
    let editor = s
        .request(&a, "GET", "/wp-admin/post-new.php", &[], vec![])
        .await;
    let csp = editor.expect(200).headers["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(csp.contains("script-src 'self';") && !csp.contains("unsafe-eval"));
    let recovery = "/wp-admin/private-drafts.js";
    s.visit(recovery).await.expect(303);
    let markup = editor.text();
    assert!(markup.find(recovery).unwrap() < markup.find("/assets/admin.js").unwrap());
    let script = s.request(&a, "GET", recovery, &[], vec![]).await;
    assert_eq!(
        script.expect(200).text(),
        include_str!("../assets/private-drafts.js")
    );
    let dashboard = s.request(&a, "GET", "/wp-admin/", &[], vec![]).await;
    assert!(!dashboard.expect(200).text().contains(recovery));
    let bundle = s
        .request(&a, "GET", "/wp-admin/editor.js", &[], vec![])
        .await;
    assert!(bundle.expect(200).text().contains("wprMount"));
    assert!(bundle.text().contains("import(\"./editor-latex.js\")"));
    s.request(&a, "GET", "/wp-admin/editor-latex.js", &[], vec![])
        .await
        .expect(200);
    s.request(&a, "GET", "/wp-admin/editor.css", &[], vec![])
        .await
        .expect(200);
    s.api(&Client::default(), "GET", "block-types", Value::Null)
        .await
        .expect(401);
    let all = s
        .api(&a, "GET", "block-types/core?_fields=name", Value::Null)
        .await
        .expect(200)
        .json();
    let n = std::fs::read_dir("wp-includes/blocks")
        .unwrap()
        .filter_map(Result::ok)
        .filter(|f| f.path().join("block.json").is_file())
        .count();
    assert_eq!(all.as_array().unwrap().len(), n);
    let paragraph = s
        .api(&a, "GET", "block-types/core/paragraph", Value::Null)
        .await
        .expect(200)
        .json();
    let raw: Value =
        serde_json::from_str(include_str!("../wp-includes/blocks/paragraph/block.json")).unwrap();
    assert_eq!(paragraph["attributes"], raw["attributes"]);
    assert_eq!(paragraph["is_dynamic"], false);
    let html = s
        .api(
            &a,
            "POST",
            "block-renderer/core/site-title",
            json!({"attributes":{"level":3,"isLink":false}}),
        )
        .await
        .expect(200)
        .json();
    assert!(
        html["rendered"]
            .as_str()
            .unwrap()
            .contains("<h3 class=\"wp-block-site-title\">Testing &amp; Notes</h3>")
    );
    s.api(&a, "GET", "block-renderer/core/not-present", Value::Null)
        .await
        .expect(404);
}

#[tokio::test]
async fn native_dynamic_blocks_are_published_only_and_preserve_editor_source() {
    let s = Site::new(true);
    let a = s.admin().await;
    let create = |route: &'static str, v: Value| s.api(&a, "POST", route, v);
    let public = create(
        "posts",
        json!({"title":"Visible & linked","content":"Public paragraph","status":"publish"}),
    )
    .await
    .expect(201)
    .json();
    let unpublished = create("posts", json!({"title":"Withheld story","status":"draft"}))
        .await
        .expect(201)
        .json();
    let shared=create("blocks",json!({"title":"Shared","status":"publish","content":"<!-- wp:paragraph --><p>Reusable content</p><!-- /wp:paragraph -->"})).await.expect(201).json();
    let hidden = create(
        "blocks",
        json!({"title":"Draft pattern","status":"draft","content":"Never publish me"}),
    )
    .await
    .expect(201)
    .json();
    let markup = format!(
        r#"<!-- wp:paragraph --><p>こんにちは</p><!-- /wp:paragraph -->
<!-- wp:heading --><h2 class="wp-block-heading">Heading</h2><!-- /wp:heading -->
<!-- wp:block {{"ref":{}}} /--><!-- wp:block {{"ref":{}}} /-->
<!-- wp:latest-posts {{"postsToShow":1,"displayPostDate":true}} /-->
<!-- wp:query {{"query":{{"perPage":3,"postType":"post"}}}} -->
<div class="wp-block-query"><!-- wp:post-template --><!-- wp:post-title {{"isLink":true}} /--><!-- wp:post-content /--><!-- /wp:post-template -->
<!-- wp:query-no-results --><p>Nothing here</p><!-- /wp:query-no-results --></div><!-- /wp:query -->
<!-- wp:categories {{"showPostCounts":true}} /--><!-- wp:archives /-->"#,
        shared["id"], hidden["id"]
    );
    let page = create(
        "pages",
        json!({"title":"Books","status":"publish","content":markup}),
    )
    .await
    .expect(201)
    .json();
    assert_eq!(page["content"]["raw"], markup);
    let html = s.visit("/books/").await.expect(200).text();
    for wanted in [
        "こんにちは",
        "Heading",
        "Reusable content",
        "wp-block-query",
        "wp-block-latest-posts",
        "Visible &amp; linked",
        "Public paragraph",
        "Uncategorized",
        "wp-block-archives",
    ] {
        assert!(html.contains(wanted), "missing {wanted}: {html}");
    }
    for unexpected in [
        "Withheld story",
        "Never publish me",
        "Nothing here",
        "<!-- wp:",
    ] {
        assert!(!html.contains(unexpected));
    }
    let rest = s
        .api(
            &Client::default(),
            "GET",
            &format!("pages/{}", page["id"]),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(rest["content"]["rendered"], page["content"]["rendered"]);
    assert!(rest["content"].get("raw").is_none());
    let preview = s
        .api(
            &a,
            "GET",
            "block-renderer/core/latest-posts?attributes%5BpostsToShow%5D=1",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert!(
        preview["rendered"]
            .as_str()
            .unwrap()
            .contains(public["link"].as_str().unwrap())
    );
    assert!(
        !preview["rendered"]
            .as_str()
            .unwrap()
            .contains(unpublished["title"]["raw"].as_str().unwrap())
    );
    let bad = "<!-- wp:paragraph --><p>Static fallback</p>";
    let malformed = create(
        "posts",
        json!({"title":"Legacy","content":bad,"status":"publish"}),
    )
    .await
    .expect(201)
    .json();
    assert_eq!(malformed["content"]["raw"], bad);
    assert!(
        malformed["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("Static fallback")
    );
}
#[tokio::test]
async fn synced_pattern_self_reference_stops_without_recursion() {
    let s = Site::new(true);
    let a = s.admin().await;
    let block = s
        .api(
            &a,
            "POST",
            "blocks",
            json!({"title":"Pattern","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let id = &block["id"];
    let reference = format!(r#"<!-- wp:block {{"ref":{id}}} /-->"#);
    s.api(
        &a,
        "POST",
        &format!("blocks/{id}"),
        json!({"content":format!("<p>Unique pattern.</p>{reference}")}),
    )
    .await
    .expect(200);
    let result = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"content":reference,"title":"Pattern example","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(
        result["content"]["rendered"]
            .as_str()
            .unwrap()
            .matches("Unique pattern.")
            .count(),
        1
    );
}
