mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};

async fn publish(s: &Site, a: &Client, kind: &str, title: &str, content: &str) -> Value {
    s.api(
        a,
        "POST",
        kind,
        json!({"title":title,"content":content,"status":"publish"}),
    )
    .await
    .expect(201)
    .json()
}
fn instance(id: &Value, content: Value) -> String {
    let attrs = json!({"ref":id,"content":content});
    format!("<!-- wp:block {attrs} /-->")
}
fn named(kind: &str, name: &str, fallback: &str) -> String {
    let attrs = json!({"metadata":{"name":name,"bindings":{"__default":{"source":"core/pattern-overrides"}}}});
    format!("<!-- wp:{kind} {attrs} -->{fallback}<!-- /wp:{kind} -->")
}

#[tokio::test]
async fn names_overrides_and_saved_content_stay_local_to_each_instance() {
    let s = Site::new(true);
    let a = s.admin().await;
    let source=[
        named("heading","Hero","<h2>Original hero</h2>"),
        named("paragraph","Body","<p>Original text</p>"),
        named("list-item","Bullet","<li>Saved list</li>"),
        named("button","Action",r#"<div><a href="/old/">Original action</a></div>"#),
        named("image","Picture",r#"<figure><img src="/cover.png" alt="Original alt"><figcaption>Saved caption</figcaption></figure>"#),
        named("post-date","Date",""),
        "<!-- wp:paragraph --><p>Fixed copy</p><!-- /wp:paragraph -->".to_owned(),
    ].join("\n");
    let pattern = publish(&s, &a, "blocks", "News card", &source).await;
    let first = instance(
        &pattern["id"],
        json!({
            "Hero":{"content":"First & best"},
            "Body":{"content":"東京 <winter> [gallery]"},
            "Bullet":{"content":"List alternative"},
            "Action":{"text":"Details","url":"/news/one/?p=7&extra=1","linkTarget":"_blank"},
            "Picture":{"url":"/lake.png","caption":"Lake & sky","alt":"New alt"},
            "Date":{"datetime":"2024-01-02T02:03:04Z"},
            "No binding":{"content":"Unexpected text"}
        }),
    );
    let second = instance(
        &pattern["id"],
        json!({"Hero":{"content":"Second visit"},"Action":{"text":"Back"}}),
    );
    let last = instance(&pattern["id"], Value::Null);
    let raw = format!("{first}\n{second}\n{last}");
    let p = publish(&s, &a, "pages", "Reader", &raw).await;
    assert_eq!(p["content"]["raw"], raw);
    let html = p["content"]["rendered"].as_str().unwrap();
    for value in [
        "First &amp; best",
        "東京 &lt;winter&gt; [gallery]",
        "List alternative",
        "Details",
        "/news/one/?p=7&amp;extra=1",
        "target=\"_blank\"",
        "/lake.png",
        "New alt",
        "Lake &amp; sky",
        "2024-01-02",
        "Second visit",
        ">Back<",
        "Original hero",
        "Original action",
    ] {
        assert_eq!(html.matches(value).count(), 1, "{value}: {html}");
    }
    for value in [
        "Original text",
        "Original alt",
        "Saved caption",
        "/old/",
        "Saved list",
    ] {
        assert_eq!(html.matches(value).count(), 2, "{value}: {html}");
    }
    assert_eq!(html.matches("Fixed copy").count(), 3);
    assert!(!html.contains("Unexpected text"));
    let stored = s
        .api(
            &a,
            "GET",
            &format!("blocks/{}?context=edit", pattern["id"]),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(stored["content"]["raw"], source);
    let page = s.visit("/reader/").await.expect(200).text();
    assert!(page.contains("First &amp; best") && page.contains("Second visit"));
}

#[tokio::test]
async fn explicit_sources_win_and_nonpresent_values_preserve_safe_fallbacks() {
    let s = Site::new(true);
    let a = s.admin().await;
    let raw = r#"<!-- wp:button {"metadata":{"name":"Go","bindings":{"__default":{"source":"core/pattern-overrides"},"url":{"source":"core/post-data","args":{"field":"link"}}}}} --><a href="/old/">Saved</a><!-- /wp:button -->
<!-- wp:paragraph {"metadata":{"name":"Hidden","bindings":{"__default":{"source":"core/pattern-overrides"},"content":{"source":"core/post-meta","args":{"key":"unregistered"}}}}} --><p>Unregistered fallback</p><!-- /wp:paragraph -->
<!-- wp:paragraph {"metadata":{"name":"Intro","bindings":{"content":{"source":"core/pattern-overrides"}}}} --><p>Intro default</p><!-- /wp:paragraph -->
<!-- wp:navigation --><!-- wp:navigation-link {"label":"Read","url":"/old-nav/","metadata":{"name":"Map","bindings":{"url":{"source":"core/pattern-overrides"}}}} /--><!-- /wp:navigation -->
<!-- wp:button {"metadata":{"name":"Invalid","bindings":{"__default":{"source":"core/pattern-overrides"}}}} --><a href="/safe/">Original link</a><!-- /wp:button -->"#;
    let pattern = publish(&s, &a, "blocks", "Buttons", raw).await;
    let first = instance(
        &pattern["id"],
        json!({
            "Go":{"text":"Local page","url":"/not-selected/"},
            "Hidden":{"content":"Also not selected"},
            "Intro":{"values":{"content":"Legacy v2"}},
            "Map":{"url":"/new-nav/"},
            "Invalid":{"url":"bad link","text":"Not valid"}
        }),
    );
    let legacy = json!({"ref":pattern["id"],"overrides":{"Intro":{"content":"Legacy v1"}}});
    let content = format!("{first}<!-- wp:block {legacy} /-->");
    let p = publish(&s, &a, "posts", "Current", &content).await;
    let html = p["content"]["rendered"].as_str().unwrap();
    for value in [
        "/new-nav/",
        "/old-nav/",
        "Original link",
        "Unregistered fallback",
        "Legacy v2",
        "Legacy v1",
        &format!("{BASE}/current/"),
        "Local page",
    ] {
        assert!(html.contains(value), "{value}: {html}");
    }
    for value in [
        "Also not selected",
        "/not-selected/",
        "Not valid",
        "Intro default",
    ] {
        assert!(!html.contains(value), "{value}: {html}");
    }
}

#[tokio::test]
async fn outer_fields_never_reach_a_nested_pattern_or_query_post_content_and_resume_afterwards() {
    let s = Site::new(true);
    let a = s.admin().await;
    let node = named("paragraph", "Line", "<p>Saved content</p>");
    let inner = publish(&s, &a, "blocks", "Mini", &node).await;
    publish(&s, &a, "posts", "First", &node).await;
    let mini = instance(&inner["id"], json!({"Line":{"content":"Nested content"}}));
    let standard = instance(&inner["id"], json!({}));
    let body = format!(
        "{node}{mini}{standard}<!-- wp:query --><!-- wp:post-template --><!-- wp:post-content /--><!-- /wp:post-template --><!-- /wp:query -->{node}"
    );
    let outer = publish(&s, &a, "blocks", "Tray", &body).await;
    let instance = instance(&outer["id"], json!({"Line":{"content":"Outer content"}}));
    let p = publish(&s, &a, "pages", "Nesting", &format!("{instance}{node}")).await;
    let html = p["content"]["rendered"].as_str().unwrap();
    assert_eq!(html.matches("Outer content").count(), 2, "{html}");
    assert_eq!(html.matches("Nested content").count(), 1, "{html}");
    assert_eq!(html.matches("Saved content").count(), 3, "{html}");
    s.api(
        &a,
        "POST",
        &format!("blocks/{}", outer["id"]),
        json!({"status":"draft"}),
    )
    .await
    .expect(200);
    let page = s.visit("/nesting/").await.expect(200).text();
    assert!(!page.contains("Nested content") && !page.contains("Outer content"));
    assert!(page.contains("Saved content"));
}

#[tokio::test]
async fn rest_preview_without_an_existing_post_resolves_only_small_plain_fields() {
    let s = Site::new(true);
    let a = s.admin().await;
    let node = named("paragraph", "Line", "<p>Saved content</p>");
    let pattern = publish(&s, &a, "blocks", "Preview", &node).await;
    let mut many = serde_json::Map::new();
    for i in 0..128 {
        many.insert(format!("Item{i}"), json!({"content":"value"}));
    }
    many.insert("Line".into(), json!({"content":"Too many names"}));
    for (fields, expected) in [
        (json!({"Line":{"content":"Let me see"}}), "Let me see"),
        (
            json!({"Line":{"content":{"html":"Not a string"}}}),
            "Saved content",
        ),
        (
            json!({"Line":{"content":"n".repeat(65537)}}),
            "Saved content",
        ),
        (Value::Object(many), "Saved content"),
    ] {
        let resp = s
            .api(
                &a,
                "POST",
                "block-renderer/core/block",
                json!({"attributes":{"ref":pattern["id"],"content":fields}}),
            )
            .await
            .expect(200)
            .json();
        assert!(
            resp["rendered"].as_str().unwrap().contains(expected),
            "{expected}"
        );
    }
}
