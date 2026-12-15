mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use wordpress_rust::{data::Data, db, wxr};

fn prose(html: &str) -> &str {
    let (_, tail) = html.split_once(r#"<div class="prose">"#).unwrap();
    let mut level = 1;
    for (i, _) in tail.match_indices('<') {
        if tail[i..].starts_with("<div ") || tail[i..].starts_with("<div>") {
            level += 1;
        } else if tail[i..].starts_with("</div>") {
            level -= 1;
            if level == 0 {
                return &tail[..i];
            }
        }
    }
    panic!("Unclosed article body")
}

#[tokio::test]
async fn author_metadata_preview_and_public_render_use_the_public_profile() {
    let site = Site::new(true);
    let admin = site.admin().await;
    site.db().execute("UPDATE wp_users SET display_name=?1, description=?2, user_nicename='editorial' WHERE ID=1",["Aki & Lee","Books <b>and</b> maps [caption]"]).unwrap();
    for name in [
        "post-author",
        "post-author-biography",
        "post-author-name",
        "avatar",
        "post-navigation-link",
        "post-comments-link",
    ] {
        let meta = site
            .api(
                &admin,
                "GET",
                &format!("block-types/core/{name}"),
                Value::Null,
            )
            .await
            .expect(200)
            .json();
        assert_eq!(meta["is_dynamic"], true, "{name}");
    }
    let source = r#"<!-- wp:post-author {"isLink":true,"showBio":true,"byline":"Words <em>by</em>","textAlign":"center"} /-->
<!-- wp:post-author-name {"isLink":true,"linkTarget":"_blank"} /-->
<!-- wp:post-author-biography /--><!-- wp:avatar {"isLink":true,"size":32} /-->"#;
    let saved = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Story","slug":"story","content":source,"status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(saved["content"]["raw"], source);
    let html = site.visit("/story/").await.expect(200).text();
    let body = prose(&html);
    assert_eq!(body, saved["content"]["rendered"]);
    for want in [
        "wp-block-post-author has-text-align-center",
        "Words &lt;em&gt;by&lt;/em&gt;",
        "wp-block-post-author__bio",
        "Aki &amp; Lee",
        "wp-block-post-author-name__link",
        "/author/editorial/",
        "wp-block-post-author-biography",
        "wp-block-avatar__link",
        "is-size-32",
        "is-size-48",
        ">AL</span>",
    ] {
        assert!(body.contains(want), "missing {want}: {body}");
    }
    assert_eq!(
        body.matches("Books &lt;b&gt;and&lt;/b&gt; maps [caption]")
            .count(),
        2,
        "{body}"
    );
    for bad in [
        "<figure",
        "<img",
        "admin@example.test",
        "gravatar",
        "target=",
        "<b>",
    ] {
        assert!(!body.contains(bad), "unexpected {bad}: {body}");
    }
    site.visit("/author/editorial/").await.expect(200);
    let preview = site
        .api(
            &admin,
            "POST",
            "block-renderer/core/post-author",
            json!({"post_id":saved["id"],"attributes":{"showAvatar":false,"byline":"Review"}}),
        )
        .await
        .expect(200)
        .json();
    let rendered = preview["rendered"].as_str().unwrap();
    assert!(rendered.contains("Review") && rendered.contains("Aki &amp; Lee"));
    assert!(
        !rendered.contains("__bio") && !rendered.contains("__avatar") && !rendered.contains("<a ")
    );
}

#[tokio::test]
async fn explicit_avatar_requires_a_public_byline_and_does_not_fall_back_to_a_different_identity() {
    let site = Site::new(true);
    let db = site.db();
    db.execute_batch("INSERT INTO wp_users(user_login,user_pass,user_nicename,user_email,display_name,description,role) VALUES('secret-login','disabled','public-slug','other@example.test','Lan Tan','Private profile detail','author');
    INSERT INTO wp_posts(ID,post_author,post_type,post_status,post_name,post_title)
    VALUES(1,1,'page','publish','directory','Directory'),(2,2,'post','private','hidden','Hidden'),(3,2,'post','publish','protected','Protected'),(4,2,'wp_block','publish','pattern','Pattern');
    INSERT INTO post_passwords(post_id,password_hash) VALUES(3,'test-placeholder');").unwrap();
    db.execute("UPDATE wp_posts SET post_content=? WHERE ID=1",[r#"<!-- wp:avatar {"userId":2,"isLink":true} /--><!-- wp:avatar {"userId":0} /--><!-- wp:avatar {"userId":999} /--><!-- wp:post-author-biography /-->"#]).unwrap();
    let html = site.visit("/directory/").await.expect(200).text();
    assert_eq!(prose(&html), "");
    db.execute("UPDATE wp_posts SET post_status='publish' WHERE ID=2", [])
        .unwrap();
    let html = site.visit("/directory/").await.expect(200).text();
    let body = prose(&html);
    assert!(
        body.contains(">LT</span>") && body.contains("/author/public-slug/"),
        "{body}"
    );
    assert_eq!(body.matches("wp-block-avatar__image").count(), 1);
    for bad in [
        "secret-login",
        "other@example.test",
        "Private profile detail",
    ] {
        assert!(!body.contains(bad));
    }
    db.execute("UPDATE wp_posts SET post_status='trash' WHERE ID=2", [])
        .unwrap();
    let html = site.visit("/directory/").await.expect(200).text();
    assert_eq!(prose(&html), "");
}

#[tokio::test]
async fn adjacent_navigation_orders_tied_dates_and_requires_shared_terms_when_requested() {
    let site = Site::new(true);
    let db = site.db();
    db.execute_batch("INSERT INTO wp_posts(ID,post_author,post_type,post_status,post_name,post_title,post_date) VALUES
    (2,1,'post','publish','next-in-category','Next in category','2024-04-16 00:00:00'),
    (3,1,'post','publish','prev-in-category','Prev in category','2024-04-14 00:00:00'),
    (4,1,'post','publish','older','Older & wiser','2024-04-15 00:00:00'),
    (5,1,'post','private','private','Private post','2024-04-15 00:00:00'),
    (6,1,'page','publish','page','Not a post','2024-04-15 00:00:00'),
    (7,1,'post','publish','current','Current','2024-04-15 00:00:00'),
    (8,1,'post','publish','protected','Password post','2024-04-15 00:00:00'),
    (9,1,'post','draft','draft','Draft post','2024-04-15 00:00:00'),
    (10,1,'post','publish','newer','Newer','2024-04-15 00:00:00');
    INSERT INTO post_passwords(post_id,password_hash) VALUES(8,'test-placeholder');
    INSERT INTO wp_term_relationships(object_id,term_taxonomy_id) VALUES(2,1),(3,1),(7,1);").unwrap();
    let source = r#"<!-- wp:post-navigation-link {"type":"previous","showTitle":true,"label":"Read <before>"} /-->
<!-- wp:post-navigation-link {"showTitle":true,"linkLabel":true,"arrow":"arrow"} /-->
<!-- wp:post-navigation-link {"type":"previous","taxonomy":"category","showTitle":true,"linkLabel":true,"label":"In this section","arrow":"chevron"} /-->
<!-- wp:post-navigation-link {"taxonomy":"category","label":"Continue to %title"} /-->
<!-- wp:post-navigation-link {"type":"sideways","label":"Wrong direction"} /-->
<!-- wp:post-navigation-link {"taxonomy":"unregistered","label":"Unknown taxonomy"} /-->"#;
    db.execute("UPDATE wp_posts SET post_content=? WHERE ID=7", [source])
        .unwrap();
    let html = site.visit("/current/").await.expect(200).text();
    let body = prose(&html);
    assert_eq!(body.matches("<a ").count(), 4, "{body}");
    for want in [
        "Read &lt;before&gt;",
        "Older &amp; wiser",
        "/older/",
        "/newer/",
        "Next:",
        "Newer",
        "→",
        "«",
        "In this section",
        "Prev in category",
        "/prev-in-category/",
        "/next-in-category/",
        "Continue to Next in category",
    ] {
        assert!(body.contains(want), "missing {want}: {body}");
    }
    for bad in [
        "Private post",
        "Password post",
        "Not a post",
        "Draft post",
        "Wrong direction",
        "Unknown taxonomy",
    ] {
        assert!(!body.contains(bad), "unexpected {bad}: {body}");
    }
    db.execute(
        "UPDATE wp_posts SET post_content=? WHERE ID=2",
        ["<!-- wp:post-navigation-link /-->"],
    )
    .unwrap();
    let html = site.visit("/next-in-category/").await.expect(200).text();
    assert!(!prose(&html).contains("<a "));
}

#[tokio::test]
async fn comments_links_use_only_approved_rows_and_disappear_when_closed() {
    let site = Site::new(true);
    let db = site.db();
    db.execute_batch(
        "INSERT INTO wp_posts(post_author,post_type,post_name,post_title,post_content,post_status)
    VALUES(1,'post','news','News & events','<!-- wp:post-comments-link /-->','publish');
    INSERT INTO wp_comments(comment_post_ID,comment_author,comment_content,comment_approved)
    VALUES(1,'One','Moderated','hold'),(1,'Two','Ignored','spam');",
    )
    .unwrap();
    db::set(&db, "permalink_structure", "").unwrap();
    for (n, label) in [(0, "No comments"), (1, "1 comment"), (2, "2 comments")] {
        let anchor = if n == 0 { "respond" } else { "comments" };
        db.execute(
            "UPDATE wp_comments SET comment_approved='approved' WHERE comment_ID<=?",
            [n],
        )
        .unwrap();
        let html = site.visit("/?p=1").await.expect(200).text();
        let body = prose(&html);
        assert!(
            body.contains(&format!(">{label}</a>"))
                && body.contains(&format!(r#"href="{BASE}/?p=1#{anchor}""#))
                && body.contains(&format!(r#"aria-label="{label} on News &amp; events""#)),
            "{body}"
        );
    }
    db.execute("UPDATE wp_posts SET comment_status='closed'", [])
        .unwrap();
    let html = site.visit("/?p=1").await.expect(200).text();
    assert_eq!(prose(&html), "");
}

#[tokio::test]
async fn japanese_subsite_localizes_labels_and_keeps_archive_and_query_links_on_site() {
    let site = Site::new(true);
    let mut setup = Data::default();
    setup.set("title", "文庫");
    setup.set("user", "fumi");
    setup.set("email", "fumi@example.test");
    setup.set("empty", true);
    let path = db::site_path(site.temp.path(), "library").unwrap();
    let base = format!("{BASE}/sites/library");
    db::install(&path, &base, &setup, &site.password).unwrap();
    let db = db::open(&path, false).unwrap();
    db::set(&db, "WPLANG", "ja").unwrap();
    db.execute_batch("UPDATE wp_users SET display_name='ふみ' WHERE ID=1;
    INSERT INTO wp_posts(post_author,post_type,post_name,post_title,post_date,post_status)
    VALUES(1,'post','one','始まり','2024-06-01 00:00:00','publish'),(1,'post','two','続き','2024-06-02 00:00:00','publish');").unwrap();
    db.execute("UPDATE wp_posts SET post_content=? WHERE ID=1",[r#"<!-- wp:post-navigation-link /--><!-- wp:post-comments-link /-->
<!-- wp:query {"queryId":9,"query":{"postType":"post","perPage":1,"order":"desc","orderBy":"id"}} --><!-- wp:post-template --><!-- wp:post-author-name {"isLink":true} /--><!-- wp:post-comments-link /--><!-- /wp:post-template --><!-- /wp:query -->"#]).unwrap();
    let html = site.visit("/sites/library/one/").await.expect(200).text();
    let body = prose(&html);
    for path in ["/one/#respond", "/two/", "/two/#respond", "/author/fumi/"] {
        assert!(body.contains(&format!(r#"href="{base}{path}""#)), "{body}");
    }
    for label in ["ふみ", "次へ", "コメントはありません"] {
        assert!(body.contains(label), "{body}");
    }
    site.visit("/sites/library/author/fumi/").await.expect(200);
}

#[tokio::test]
async fn wxr_avatar_user_ids_follow_imported_authors_and_drop_unmapped_ids() {
    let site = Site::new(true);
    let xml = r#"<rss xmlns:wp="http://wordpress.org/export/1.2/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
<wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>https://upstream.example.test</wp:base_blog_url>
<wp:author><wp:author_id>1</wp:author_id><wp:author_login>writer</wp:author_login><wp:author_display_name>Maki Ito</wp:author_display_name></wp:author>
<item><title>Bio</title><dc:creator>writer</dc:creator><wp:post_id>17</wp:post_id><wp:post_type>post</wp:post_type><wp:status>publish</wp:status><wp:post_name>bio</wp:post_name><content:encoded><![CDATA[<!-- wp:avatar {"userId":1,"isLink":true} /--><!-- wp:avatar {"userId":2} /-->]]></content:encoded></item></channel></rss>"#;
    let report = wxr::import(&site.db(), BASE, xml, None, false).unwrap();
    assert_eq!(
        (report.remapped_block_ids, report.missing_block_ids),
        (1, 1)
    );
    let html = site.visit("/bio/").await.expect(200).text();
    let body = prose(&html);
    assert!(
        body.contains(">MI</span>") && body.contains("/author/writer/"),
        "{body}"
    );
    assert_eq!(body.matches("wp-block-avatar__image").count(), 1);
    assert!(!body.contains("example.invalid") && !body.contains("/author/admin/"));
}
