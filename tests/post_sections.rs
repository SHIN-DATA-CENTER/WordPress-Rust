mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::db;

async fn create(s: &Site, user: &Client, route: &str, body: Value) -> Value {
    s.api(user, "POST", route, body).await.expect(201).json()
}

#[tokio::test]
async fn a_renamed_page_break_inside_post_content_does_not_disable_adjacent_dynamic_blocks() {
    let metadata: Value =
        serde_json::from_str(include_str!("../wp-includes/blocks/nextpage/block.json")).unwrap();
    assert_eq!(metadata["parent"], json!(["core/post-content"]));
    let s = Site::new(true);
    let a = s.admin().await;
    let source = r#"<!-- wp:site-title {"isLink":false} /-->
<!-- wp:post-content {"metadata":{"name":"Article"}} -->
<!-- wp:paragraph --><p>First reach</p><!-- /wp:paragraph -->
<!-- wp:nextpage {"metadata":{"name":"Second part"}} -->
<!--nextpage-->
<!-- /wp:nextpage -->
<!-- wp:paragraph --><p>Second reach</p><!-- /wp:paragraph -->
<!-- /wp:post-content -->
<!-- wp:search {"label":"Find trails"} /-->"#;
    let story = create(
        &s,
        &a,
        "posts",
        json!({"title":"Walking","slug":"walking","status":"publish","content":source}),
    )
    .await;
    let id = story["id"].as_i64().unwrap();
    let first = s.visit("/walking/").await.expect(200).text();
    assert!(
        first.contains("wp-block-site-title")
            && first.contains("First reach")
            && first.contains("/walking/2/"),
        "{first}"
    );
    assert!(!first.contains("Second reach") && !first.contains("Find trails"));
    let second = s.visit("/walking/2/").await.expect(200).text();
    assert!(
        second.contains("Second reach") && second.contains("Find trails"),
        "{second}"
    );
    assert!(!second.contains("First reach") && !second.contains("wp-block-site-title"));
    let full = s
        .visit(&format!("/wp-json/wp/v2/posts/{id}"))
        .await
        .expect(200)
        .json();
    let rendered = full["content"]["rendered"].as_str().unwrap();
    assert!(
        rendered.contains("First reach")
            && rendered.contains("Second reach")
            && rendered.contains("Find trails")
    );
    let raw = s
        .api(&a, "GET", &format!("posts/{id}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(raw["content"]["raw"], source);
    s.visit("/walking/3/").await.expect(404);
}

#[tokio::test]
async fn only_an_explicit_body_boundary_can_expose_saved_content_and_not_inside_a_template() {
    let s = Site::new(true);
    let a = s.admin().await;
    let source = r#"<!-- wp:post-content --><!-- wp:paragraph --><p>Ordinary wrapper</p><!-- /wp:paragraph --><!-- /wp:post-content -->
<!-- wp:post-content {"metadata":{"bindings":{}}} --><!-- wp:more --><!--more--><!-- /wp:more --><p>Bound wrapper</p><!-- /wp:post-content -->
<!-- wp:query --><!-- wp:post-content --><!-- wp:nextpage /--><p>Template wrapper</p><!-- /wp:post-content --><!-- /wp:query -->
<!-- wp:post-content --><p>Lead</p><!-- wp:more --><!--more Continue--><!-- /wp:more --><p>Tail</p><!-- /wp:post-content -->"#;
    let story = create(
        &s,
        &a,
        "posts",
        json!({"title":"Saved boundaries","status":"publish","content":source}),
    )
    .await;
    let rendered = story["content"]["rendered"].as_str().unwrap();
    assert!(
        rendered.contains("Lead") && rendered.contains("Tail"),
        "{rendered}"
    );
    assert!(
        !rendered.contains("Ordinary wrapper")
            && !rendered.contains("Bound wrapper")
            && !rendered.contains("Template wrapper"),
        "{rendered}"
    );
}

#[tokio::test]
async fn classic_more_and_page_breaks_keep_the_editor_original_and_hide_later_excerpt_text() {
    let s = Site::new(true);
    let a = s.admin().await;
    let source = "<p>Before the crossing</p><!--more Across the strait--><p>First landing</p>\n<!--nextpage-->\n<p>Second landing</p><!--nextpage--><p>Final scene</p>";
    let item = create(
        &s,
        &a,
        "posts",
        json!({"title":"Crossings","status":"publish","content":source}),
    )
    .await;
    let id = item["id"].as_i64().unwrap();
    assert_eq!(item["content"]["raw"], source);
    assert!(
        item["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("Final scene")
    );
    assert!(
        !item["excerpt"]["rendered"]
            .as_str()
            .unwrap()
            .contains("First landing")
    );
    let list = s.visit("/").await.expect(200).text();
    assert!(list.contains("Before the crossing") && list.contains("Across the strait"));
    assert!(list.contains(&format!("{BASE}/crossings/#more-{id}")));
    assert!(
        !list.contains("First landing")
            && !list.contains("Second landing")
            && !list.contains("Final scene")
    );
    let first = s.visit("/crossings/").await.expect(200).text();
    assert!(
        first.contains(&format!("id=\"more-{id}\""))
            && first.contains("Before the crossing")
            && first.contains("First landing")
    );
    assert!(first.contains(&format!("{BASE}/crossings/2/")) && !first.contains("Second landing"));
    let second = s.visit("/crossings/2/").await.expect(200).text();
    assert!(
        second.contains("Second landing")
            && !second.contains("First landing")
            && !second.contains("Final scene")
    );
    assert!(second.contains("aria-current=\"page\">2</span>"));
    assert_eq!(
        second,
        s.visit(&format!("/?p={id}&page=2"))
            .await
            .expect(200)
            .text()
    );
    assert!(
        s.visit("/crossings/3/")
            .await
            .expect(200)
            .text()
            .contains("Final scene")
    );
    for path in [
        "/crossings/4/",
        "/crossings/?page=0",
        "/crossings/2/?page=3",
        "/crossings/?page=bad",
    ] {
        s.visit(path).await.expect(404);
    }
}

#[tokio::test]
async fn serialized_blocks_resume_dynamic_rendering_and_no_teaser_does_not_hide_the_archive_lead() {
    let s = Site::new(true);
    let a = s.admin().await;
    let body = r#"<!-- wp:paragraph --><p>In the archive</p><!-- /wp:paragraph -->
<!-- wp:more {"customText":"Enter chapter","noTeaser":true} --><!--more Enter chapter-->
<!--noteaser--><!-- /wp:more -->
<!-- wp:site-title {"isLink":false} /-->
<!-- wp:nextpage -->
<!--nextpage-->
<!-- /wp:nextpage -->
<!-- wp:paragraph --><p>Last section</p><!-- /wp:paragraph --><!-- wp:search /-->"#;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Chapters","status":"publish","content":body}),
    )
    .await;
    let front = s.visit("/").await.expect(200).text();
    assert!(
        front.contains("In the archive")
            && front.contains("Enter chapter")
            && !front.contains("Last section")
    );
    let first = s.visit("/chapters/").await.expect(200).text();
    assert!(
        !first.contains("In the archive")
            && !first.contains("Last section")
            && first.contains("wp-block-site-title")
    );
    let second = s.visit("/chapters/2/").await.expect(200).text();
    assert!(second.contains("Last section") && !second.contains("wp-block-site-title"));
    assert_eq!(second.matches("role=\"search\"").count(), 2);
    let roundtrip = s
        .api(&a, "GET", "posts?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(roundtrip[0]["content"]["raw"], body);
}

#[tokio::test]
async fn plain_links_static_home_and_real_numeric_child_pages_are_not_confused() {
    let s = Site::new(true);
    let a = s.admin().await;
    let body = "<!--nextpage--><p>Opening</p><!--nextpage--><p>Closing</p>";
    let book = create(
        &s,
        &a,
        "pages",
        json!({"title":"Book","status":"publish","content":body}),
    )
    .await;
    let id = book["id"].as_i64().unwrap();
    create(&s,&a,"pages",json!({"title":"Real numeric child","slug":"2","parent":id,"status":"publish","content":"Independent page"})).await;
    let cover = s.visit("/book/").await.expect(200).text();
    assert!(
        cover.contains("Opening")
            && !cover.contains("Closing")
            && cover.contains(&format!("{BASE}/book/?page=2"))
    );
    assert!(
        s.visit("/book/2/")
            .await
            .expect(200)
            .text()
            .contains("Independent page")
    );
    assert!(
        s.visit("/book/?page=2")
            .await
            .expect(200)
            .text()
            .contains("Closing")
    );
    db::set(&s.db(), "permalink_structure", "").unwrap();
    let plain = s.visit(&format!("/?page_id={id}")).await.expect(200).text();
    assert!(plain.contains(&format!("{BASE}/?page_id={id}&amp;page=2")));
    assert!(
        s.visit(&format!("/?page_id={id}&page=2"))
            .await
            .expect(200)
            .text()
            .contains("Closing")
    );
    s.api(&a,"POST","settings",json!({"permalink_structure":"/%postname%/","language":"ja","page_on_front":id,"show_on_front":"page"})).await.expect(200);
    let home = s.visit("/").await.expect(200).text();
    assert!(home.contains("記事内のページ") && home.contains(&format!("{BASE}/page/2/")));
    assert!(
        s.visit("/page/2/")
            .await
            .expect(200)
            .text()
            .contains("Closing")
    );
    s.visit("/page/3/").await.expect(404);
}

#[tokio::test]
async fn explicit_excerpts_take_priority_and_password_protected_fragments_never_escape() {
    let s = Site::new(true);
    let a = s.admin().await;
    create(&s,&a,"posts",json!({"title":"Preview","excerpt":"Editor summary","status":"publish","content":"Hidden intro<!--more Keep reading-->Next view"})).await;
    create(&s,&a,"posts",json!({"title":"Private pages","status":"publish","password":"test-only-locked","content":"Hidden lead<!--more secret link-->Secret tail<!--nextpage-->Hidden chapter"})).await;
    let list = s.visit("/").await.expect(200).text();
    assert!(
        list.contains("Editor summary")
            && list.contains("Keep reading")
            && !list.contains("Hidden intro")
    );
    for page in [
        list,
        s.visit("/private-pages/2/").await.expect(200).text(),
        s.visit("/private-pages/?page=2").await.expect(200).text(),
    ] {
        for hidden in [
            "Hidden lead",
            "secret link",
            "Secret tail",
            "Hidden chapter",
        ] {
            assert!(!page.contains(hidden));
        }
    }
}
