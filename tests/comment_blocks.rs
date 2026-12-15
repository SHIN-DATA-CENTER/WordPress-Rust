mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::db;

const TEMPLATE: &str = r#"<!-- wp:comments {"tagName":"section"} -->
<div class="wp-block-comments"><!-- wp:comments-title {"level":3,"textAlign":"right"} /-->
<!-- wp:comment-template -->
<!-- wp:comment-author-name /--><!-- wp:comment-content /--><!-- wp:comment-reply-link /-->
<!-- /wp:comment-template -->
<!-- wp:comments-pagination --><!-- wp:comments-pagination-numbers /--><!-- /wp:comments-pagination -->
<!-- wp:post-comments-form /--></div>
<!-- /wp:comments -->"#;

fn save(s: &Site, source: &str) {
    s.db()
        .execute(
            "UPDATE wp_posts SET post_content=?1,post_title=?2 WHERE ID=1",
            [source, "Rain & <Snow>"],
        )
        .unwrap();
}
fn fixture(s: &Site) {
    s.db().execute_batch(
        "INSERT INTO wp_comments(comment_post_ID,comment_parent,comment_author,comment_author_email,comment_content,comment_approved,comment_type) VALUES
        (1,0,'One','private@example.test','First reply','approved','comment'),
        (1,1,'Two','','Second reply','approved','comment'),
        (1,0,'Third','','Latest thread','approved','comment'),
        (1,0,'Hidden','','Held note','hold','comment'),
        (1,0,'System','','Private order','approved','order_note');"
    ).unwrap();
}
fn before(haystack: &str, a: &str, b: &str) {
    let at = |part: &str| {
        haystack
            .find(part)
            .unwrap_or_else(|| panic!("Missing {part}"))
    };
    assert!(at(a) < at(b), "{a} should precede {b}");
}
fn only_once(html: &str, part: &str) {
    assert_eq!(html.matches(part).count(), 1, "{part}");
}
fn no_private_data(html: &str) {
    for absent in [
        "Held note",
        "Private order",
        "private@example.test",
        "wpr-comments-",
    ] {
        assert!(!html.contains(absent), "Unexpected {absent}");
    }
}

#[tokio::test]
async fn a_singular_comments_block_places_one_thread_form_and_page_control_inside_the_article() {
    let mut s = Site::new(false);
    let admin = s.admin().await;
    let source = format!(
        "<p>Before region</p>{TEMPLATE}<p>After region</p><!-- wp:post-comments-form /--><!-- wp:comments /-->"
    );
    save(&s, &source);
    fixture(&s);
    s.api(
        &admin,
        "POST",
        "settings",
        json!({"page_comments":true,"comments_per_page":1}),
    )
    .await
    .expect(200);
    s.reset_server();
    let html = s
        .visit("/hello-world/?replytocom=2")
        .await
        .expect(200)
        .text();
    let title = r#"<h3 class="wp-block-comments-title has-text-align-right">3 responses to “Rain &amp; &lt;Snow&gt;”</h3>"#;
    for visible in [
        title,
        r#"<section id="comments" class="wp-block-comments">"#,
        r#"id="comments""#,
        r#"id="respond""#,
        r#"id="commentform""#,
        r#"id="comment_parent" value="2""#,
        "First reply",
        "Second reply",
        "?cpage=2#comments",
        "wp-block-comment-template",
        "wp-block-post-comments-form",
        "wp-block-comments-pagination",
    ] {
        only_once(&html, visible);
    }
    before(&html, "Before region", title);
    before(&html, title, "First reply");
    before(&html, "Second reply", "?cpage=2#comments");
    before(&html, "?cpage=2#comments", r#"id="commentform""#);
    before(&html, r#"id="commentform""#, "After region");
    no_private_data(&html);
    assert!(!html.contains("Latest thread") && !html.contains("_wpnonce"));
    let later = s.visit("/hello-world/").await.expect(200).text();
    assert!(later.contains("Latest thread") && !later.contains("First reply"));
    let signed = s
        .request(&admin, "GET", "/hello-world/", &[], vec![])
        .await
        .expect(200)
        .text();
    only_once(
        &signed,
        &format!(r#"name="_wpnonce" value="{}""#, admin.nonce),
    );
    for route in ["posts/1?context=edit", "posts/1"] {
        let value = s
            .api(&admin, "GET", route, Value::Null)
            .await
            .expect(200)
            .json();
        let rendered = value["content"]["rendered"].as_str().unwrap();
        assert!(
            !rendered.contains("commentform")
                && !rendered.contains(&admin.nonce)
                && !rendered.contains("Latest thread")
        );
        no_private_data(rendered);
        if route.ends_with("edit") {
            assert_eq!(value["content"]["raw"], source);
        }
    }
    let feed = s.visit("/feed/").await.expect(200).text();
    assert!(!feed.contains("commentform") && !feed.contains("Latest thread"));
    no_private_data(&feed);
}

#[tokio::test]
async fn layout_fragments_can_move_the_form_without_hiding_approved_history() {
    let s = Site::new(false);
    save(
        &s,
        r#"<!-- wp:post-comments-form /--><p>Separator</p><!-- wp:more --><!--more--><!-- /wp:more -->
        <!-- wp:comments-title {"showCommentsCount":false,"showPostTitle":false,"level":40} /-->
        <!-- wp:comment-template /--><!-- wp:post-comments-form /-->"#,
    );
    fixture(&s);
    let html = s.visit("/hello-world/").await.expect(200).text();
    let heading = r#"<h2 class="wp-block-comments-title">Responses</h2>"#;
    before(&html, r#"id="commentform""#, "Separator");
    before(&html, "Separator", heading);
    before(&html, heading, "First reply");
    only_once(&html, r#"id="commentform""#);
    only_once(&html, r#"id="comments""#);
    only_once(&html, "Latest thread");
    no_private_data(&html);
    db::set(&s.db(), "comment_registration", "1").unwrap();
    let logged_out = s.visit("/hello-world/").await.expect(200).text();
    before(&logged_out, "must-log-in", "Separator");
    assert!(!logged_out.contains("replytocom=") && !logged_out.contains("commentform"));
    s.db()
        .execute("UPDATE wp_posts SET comment_status='closed' WHERE ID=1", [])
        .unwrap();
    let closed = s.visit("/hello-world/").await.expect(200).text();
    assert!(
        closed.contains("Latest thread")
            && !closed.contains("must-log-in")
            && !closed.contains("commentform")
    );
    save(
        &s,
        "<p>Custom opening</p><!-- wp:post-comments-form /--><p>No history block</p>",
    );
    let fallback = s.visit("/hello-world/").await.expect(200).text();
    before(&fallback, "No history block", "Latest thread");
    only_once(&fallback, r#"id="comments""#);
}

#[tokio::test]
async fn scoped_heading_options_and_empty_output_follow_the_approved_count() {
    let s = Site::new(false);
    let admin = s.admin().await;
    for block in [
        "comments",
        "comments-title",
        "post-comments-form",
        "comment-template",
        "comments-pagination",
    ] {
        let meta = s
            .api(
                &admin,
                "GET",
                &format!("block-types/core/{block}"),
                Value::Null,
            )
            .await
            .expect(200)
            .json();
        assert_eq!(meta["is_dynamic"], true, "{block}");
    }
    save(&s, TEMPLATE);
    let empty = s.visit("/hello-world/").await.expect(200).text();
    assert!(!empty.contains("wp-block-comments-title"));
    only_once(&empty, r#"id="commentform""#);
    s.api(
        &admin,
        "POST",
        "comments",
        json!({"post":1,"content":"One reply"}),
    )
    .await
    .expect(201);
    let path = "block-renderer/core/comments-title";
    s.api(&Client::default(), "POST", path, json!({"post_id":1}))
        .await
        .expect(401);
    let title = s
        .api(
            &admin,
            "POST",
            path,
            json!({"post_id":1,"attributes":{"showPostTitle":false,"level":4}}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(
        title["rendered"],
        r#"<h4 class="wp-block-comments-title">One response</h4>"#
    );
    db::set(&s.db(), "WPLANG", "ja").unwrap();
    let ja = s.visit("/hello-world/").await.expect(200).text();
    assert!(ja.contains("「Rain &amp; &lt;Snow&gt;」への1件のコメント"));
    s.db()
        .execute("UPDATE wp_posts SET post_status='draft' WHERE ID=1", [])
        .unwrap();
    assert_eq!(
        s.api(&admin, "POST", path, json!({"post_id":1}))
            .await
            .expect(200)
            .json()["rendered"],
        ""
    );
    s.visit("/hello-world/").await.expect(404);
}

#[tokio::test]
async fn nested_content_cannot_create_another_posts_form_or_duplicate_a_saved_form() {
    let s = Site::new(false);
    let a = s.admin().await;
    let nested = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Nested article","status":"publish","content":TEMPLATE}),
        )
        .await
        .expect(201)
        .json();
    let id = nested["id"].as_i64().unwrap();
    s.api(
        &a,
        "POST",
        "comments",
        json!({"post":id,"content":"Other discussion"}),
    )
    .await
    .expect(201);
    save(
        &s,
        r#"<!-- wp:query {"queryId":8,"query":{"postType":"post","perPage":1,"order":"desc","orderBy":"id"}} --><!-- wp:post-template --><!-- wp:post-content /--><!-- /wp:post-template --><!-- /wp:query -->
    <p>End queries</p><!-- wp:comments --><form><input name="saved-form"></form><!-- wp:post-comments-form /--><!-- /wp:comments -->"#,
    );
    fixture(&s);
    let page = s.visit("/hello-world/").await.expect(200).text();
    only_once(&page, r#"id="commentform""#);
    only_once(&page, r#"id="comment_post_ID" value="1""#);
    before(&page, "End queries", r#"id="commentform""#);
    before(&page, r#"id="commentform""#, "Latest thread");
    assert!(!page.contains("Other discussion") && !page.contains("saved-form"));
    no_private_data(&page);
}

#[tokio::test]
async fn text_only_previews_and_locked_posts_do_not_disclose_private_discussion() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let key = wordpress_rust::auth::random();
    let post=s.api(&admin,"POST","posts",json!({"title":"Sealed","status":"publish","password":key,"content":TEMPLATE,"comment_status":"open"})).await.expect(201).json();
    let id = post["id"].as_i64().unwrap();
    s.api(
        &admin,
        "POST",
        "comments",
        json!({"post":id,"content":"Sealed discussion"}),
    )
    .await
    .expect(201);
    let locked = s.visit("/sealed/").await.expect(200).text();
    assert!(
        !locked.contains("Sealed discussion")
            && !locked.contains("wp-block-comments")
            && !locked.contains("commentform")
    );
    for kind in [
        "comments-title",
        "comments",
        "post-comments-form",
        "comment-template",
        "comments-pagination",
    ] {
        let result = s
            .api(
                &admin,
                "POST",
                &format!("block-renderer/core/{kind}"),
                json!({"post_id":id}),
            )
            .await
            .expect(200)
            .json();
        assert_eq!(result["rendered"], "", "{kind}");
    }
}
