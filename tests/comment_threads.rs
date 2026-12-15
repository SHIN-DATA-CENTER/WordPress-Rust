mod common;
use common::{BASE, Client, Reply, Site};
use serde_json::{Value, json};
use wordpress_rust::{data::Data, db, wxr};

async fn submit(site: &Site, actor: &Client, prefix: &str, fields: &str) -> Reply {
    site.request(
        actor,
        "POST",
        &format!("{prefix}/wp-comments-post.php"),
        &[("content-type", "application/x-www-form-urlencoded")],
        fields.as_bytes().to_vec(),
    )
    .await
}

async fn guest(site: &Site, parent: i64) -> Reply {
    submit(site,&Client::default(),"",&format!("comment_post_ID=1&comment_parent={parent}&author=Rae&email=reader%40example.test&comment=Guest+response")).await
}

fn parent_field(id: i64) -> String {
    format!(r#"name="comment_parent" id="comment_parent" value="{id}""#)
}

fn sample(site: &Site) {
    site.db().execute_batch(
        "INSERT INTO wp_comments(comment_post_ID,comment_parent,comment_author,comment_author_email,comment_content,comment_approved) VALUES
        (1,0,'A & B','secret@example.test','First thread','approved'),
        (1,0,'Another','','Second thread','approved'),
        (1,1,'Child','','First response','approved'),
        (1,3,'Grandchild','','Nested response','approved');"
    ).unwrap();
}

#[tokio::test]
async fn native_reply_links_moderation_queue_and_release_work_without_javascript() {
    let pinned = include_str!("../wp-includes/comment-template.php");
    assert!(
        pinned.contains("function _get_comment_reply_id(")
            && pinned.contains("name='comment_parent'")
    );
    let site = Site::new(false);
    let before = site.visit("/hello-world/").await.expect(200).text();
    assert!(before.contains(r#"id="comments""#) && before.contains(r#"id="respond""#));
    assert!(before.contains(&parent_field(0)) && !before.contains("comment-list"));
    sample(&site);
    let html = site
        .visit("/hello-world/?replytocom=3&token=discarded&unapproved=10")
        .await
        .expect(200)
        .text();
    for token in [
        "Reply to A &amp; B",
        r#"<ol class="children">"#,
        r#"class="comment depth-3""#,
        r#"href="http://127.0.0.1:8787/hello-world/?replytocom=3#respond""#,
        r#"href="http://127.0.0.1:8787/hello-world/#comment-3">Reply to Child"#,
        r#"href="http://127.0.0.1:8787/hello-world/#respond">Cancel reply"#,
        r#"action="/wp-comments-post.php""#,
        &parent_field(3),
    ] {
        assert!(html.contains(token), "missing {token}");
    }
    for bad in [
        "secret@example.test",
        "discarded",
        "unapproved=",
        "_wpnonce",
    ] {
        assert!(!html.contains(bad), "unexpected {bad}");
    }
    let position = |s: &str| html.find(s).unwrap();
    assert!(
        position("First thread") < position("First response")
            && position("First response") < position("Nested response")
            && position("Nested response") < position("Second thread")
    );
    let posted = guest(&site, 3).await;
    assert_eq!(
        posted.expect(303).headers["location"],
        format!("{BASE}/hello-world/?comment_pending=1#respond")
    );
    let pending = site
        .visit("/hello-world/?comment_pending=1")
        .await
        .expect(200)
        .text();
    assert!(
        pending.contains("Held comments appear after approval.")
            && !pending.contains("Guest response")
    );
    let admin = site.admin().await;
    let queue = site
        .api(
            &admin,
            "GET",
            "comments?status=hold&context=edit",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(queue[0]["parent"], 3);
    assert_eq!(queue[0]["author_email"], "reader@example.test");
    site.api(&admin, "POST", "comments/5", json!({"status":"approved"}))
        .await
        .expect(200);
    let html = site.visit("/hello-world/").await.expect(200).text();
    assert!(html.contains("Guest response") && !html.contains("reader@example.test"));
    assert_eq!(html.matches("comment depth-3").count(), 2);
}

#[tokio::test]
async fn targets_are_rechecked_on_post_and_moderated_rows_remain_private() {
    let site = Site::new(false);
    sample(&site);
    let admin = site.admin().await;
    let before = site
        .visit("/hello-world/?replytocom=1")
        .await
        .expect(200)
        .text();
    assert!(before.contains(&parent_field(1)));
    site.api(&admin, "POST", "comments/1", json!({"status":"hold"}))
        .await
        .expect(200);
    site.db().execute_batch(
        "INSERT INTO wp_comments(comment_post_ID,comment_author,comment_content,comment_approved) VALUES
         (1,'Spam author','Spam body','spam'),(1,'Trash author','Trash body','trash'),
         (2,'Page author','Page body','approved');"
    ).unwrap();
    for id in [-1, 1, 5, 6, 7, 999] {
        let page = site
            .visit(&format!("/hello-world/?replytocom={id}"))
            .await
            .expect(200)
            .text();
        assert!(page.contains(&parent_field(0)) && !page.contains("cancel-comment-reply-link"));
        assert!(page.contains("First response") && page.contains("Nested response"));
        for bad in [
            "A &amp; B",
            "First thread",
            "Spam author",
            "Trash author",
            "Page author",
            "secret@example.test",
        ] {
            assert!(!page.contains(bad), "unexpected {bad}");
        }
        guest(&site, id).await.expect(400);
        site.api(
            &admin,
            "POST",
            "comments",
            json!({"post":1,"content":"No","parent":id}),
        )
        .await
        .expect(400);
    }
    let malformed = site
        .visit("/hello-world/?replytocom=oops")
        .await
        .expect(200)
        .text();
    assert!(malformed.contains(&parent_field(0)));
    let visible = site
        .request(&admin, "GET", "/hello-world/?replytocom=1", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(!visible.contains("First thread"));
    let closed = site
        .visit("/sample-page/?replytocom=7")
        .await
        .expect(200)
        .text();
    assert!(closed.contains("Page body") && closed.contains(r#"id="comments""#));
    assert!(!closed.contains("replytocom=") && !closed.contains(r#"id="respond""#));
    submit(
        &site,
        &admin,
        "",
        "comment_post_ID=2&comment_parent=7&comment=Closed",
    )
    .await
    .expect(403);
    site.db()
        .execute(
            "INSERT INTO post_passwords(post_id,password_hash) VALUES (1,'placeholder')",
            [],
        )
        .unwrap();
    let locked = site
        .visit("/hello-world/?replytocom=3")
        .await
        .expect(200)
        .text();
    assert!(!locked.contains("First response") && !locked.contains(r#"id="comments""#));
    guest(&site, 3).await.expect(403);
    assert_eq!(
        site.db()
            .query_row("SELECT count(*) FROM wp_comments", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        7
    );
}

#[tokio::test]
async fn editorial_and_plugin_records_are_not_public_discussion_or_valid_parents() {
    assert!(
        include_str!("../wp-includes/comment.php")
            .contains("comment_type NOT IN ( 'note', 'reaction' )")
    );
    let site = Site::new(false);
    let db = site.db();
    db.execute_batch("INSERT INTO wp_comments(comment_post_ID,comment_parent,comment_author,comment_content,comment_approved,comment_type) VALUES
        (1,0,'Internal','Staff only','approved','note'),
        (1,1,'Internal','Reaction only','approved','reaction'),
        (1,0,'Internal','Order only','approved','order_note'),
        (1,1,'Visible','Public child','approved','comment'),
        (1,0,'Visible','Legacy comment','approved',''),
        (1,0,'Visible','Ping','approved','pingback'),
        (1,0,'Visible','Link','approved','trackback');").unwrap();
    let admin = site.admin().await;
    for id in 1..=3 {
        guest(&site, id).await.expect(400);
        site.visit(&format!("/wp-json/wp/v2/comments/{id}"))
            .await
            .expect(404);
        site.api(
            &admin,
            "GET",
            &format!("comments/{id}?context=edit"),
            Value::Null,
        )
        .await
        .expect(404);
    }
    for path in [
        "/hello-world/?replytocom=1",
        "/wp-json/wp/v2/comments",
        "/wp-json/wp/v2/posts/1?_embed=1",
        "/comments/feed/",
    ] {
        let html = site.visit(path).await.expect(200).text();
        for bad in ["Internal", "Staff only", "Reaction only", "Order only"] {
            assert!(!html.contains(bad), "{path} contained {bad}");
        }
        assert!(
            html.contains("Public child") && html.contains("Legacy comment"),
            "{path}"
        );
    }
    let items = site
        .visit("/wp-json/wp/v2/comments?parent=0&order=asc")
        .await
        .expect(200)
        .json();
    assert_eq!(items.as_array().unwrap().len(), 4);
    assert_eq!(items[0]["parent"], 0);
    assert_eq!(items[1]["type"], "comment");
    assert_eq!(items[2]["type"], "pingback");
    assert_eq!(items[3]["type"], "trackback");
    assert_eq!(
        site.visit("/wp-json/wp/v2/comments?parent=1")
            .await
            .expect(200)
            .json(),
        json!([])
    );
    let raw = site
        .api(&admin, "GET", "comments/4?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(raw["parent"], 1);
    site.api(
        &admin,
        "POST",
        "comments",
        json!({"type":"note","post":1,"content":"Unsupported"}),
    )
    .await
    .expect(400);
    assert_eq!(
        db.query_row("SELECT count(*) FROM wp_comments", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        7
    );
}

#[tokio::test]
async fn deep_imports_render_inline_at_the_limit_and_cycles_do_not_recurse() {
    let site = Site::new(false);
    let db = site.db();
    db.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<7)
       INSERT INTO wp_comments(comment_post_ID,comment_author,comment_content,comment_approved,comment_parent)
       SELECT 1,'Author '||i,'Body '||i,'approved',i-1 FROM n;
       INSERT INTO wp_comments(comment_post_ID,comment_author,comment_content,comment_approved,comment_parent) VALUES
       (1,'Eight','Eight body','approved',9),(1,'Nine','Nine body','approved',8),
       (1,'Ten','Ten body','approved',10);").unwrap();
    let page = site
        .visit("/hello-world/?replytocom=5")
        .await
        .expect(200)
        .text();
    assert!(page.contains(&parent_field(0)));
    for id in 1..=10 {
        assert_eq!(page.matches(&format!(r#"id="comment-{id}""#)).count(), 1);
        assert_eq!(page.contains(&format!("replytocom={id}#respond")), id < 5);
    }
    assert_eq!(page.matches("comment depth-5").count(), 3);
    assert_eq!(page.matches("<ol ").count(), page.matches("</ol>").count());
    assert!(!page.contains("comment depth-6"));
    for id in [5, 7, 8, 10] {
        guest(&site, id).await.expect(400);
    }
    db::set(&db, "thread_comments_depth", "3").unwrap();
    let shallower = site
        .visit("/hello-world/?replytocom=2")
        .await
        .expect(200)
        .text();
    assert!(shallower.contains(&parent_field(2)) && !shallower.contains("comment depth-4"));
    guest(&site, 3).await.expect(400);
    db::set(&db, "thread_comments", "0").unwrap();
    let flat = site
        .visit("/hello-world/?replytocom=2")
        .await
        .expect(200)
        .text();
    assert!(flat.contains(&parent_field(0)) && !flat.contains("replytocom="));
    assert_eq!(flat.matches("comment depth-1").count(), 10);
    guest(&site, 1).await.expect(400);
    guest(&site, 0).await.expect(303);
}

#[tokio::test]
async fn chronological_windows_include_all_approved_comments_and_login_nonce() {
    let site = Site::new(false);
    let db = site.db();
    db::set(&db, "permalink_structure", "").unwrap();
    db.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<102)
       INSERT INTO wp_comments(comment_post_ID,comment_author,comment_content,comment_approved,comment_parent)
       SELECT 1,'Author '||i,'Row '||i,CASE WHEN i=2 THEN 'hold' ELSE 'approved' END,
         CASE WHEN i=102 THEN 1 ELSE 0 END FROM n;").unwrap();
    let first = site.visit("/?p=1").await.expect(200).text();
    assert_eq!(first.matches(r#"class="comment-body""#).count(), 100);
    assert!(first.contains("/?p=1&amp;cpage=2#comments") && !first.contains(r#"id="comment-102""#));
    let second = site.visit("/?p=1&replytocom=102").await.expect(200).text();
    assert_eq!(second.matches(r#"class="comment-body""#).count(), 1);
    assert!(second.contains(&parent_field(102)));
    assert!(second.contains("/?p=1&amp;cpage=2&amp;replytocom=102#respond"));
    assert!(second.contains("/?p=1#comments") && second.contains("/?p=1&amp;cpage=2#respond"));
    site.visit("/?p=1&cpage=3").await.expect(404);
    let mut actor = site.admin().await;
    let nonce = std::mem::take(&mut actor.nonce);
    let page = site
        .request(&actor, "GET", "/?p=1&cpage=2&replytocom=102", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(page.contains(&format!(r#"name="_wpnonce" value="{nonce}""#)));
    assert!(!page.contains(r#"name="email""#));
    let fields = "comment_post_ID=1&comment_parent=102&comment=From+admin";
    submit(&site, &actor, "", fields).await.expect(403);
    let posted = submit(&site, &actor, "", &format!("{fields}&_wpnonce={nonce}")).await;
    assert_eq!(
        posted.expect(303).headers["location"],
        format!("{BASE}/?p=1&cpage=2#comment-103")
    );
    let confirmed = site.visit("/?p=1&cpage=2").await.expect(200).text();
    assert!(confirmed.contains("From admin") && confirmed.contains(r#"id="comment-103""#));
    assert!(confirmed.contains("comment depth-2"));
    db::set(&db, "page_comments", "1").unwrap();
    db::set(&db, "comments_per_page", "2").unwrap();
    // Explicit row mode retains the old chronological windows even with replies.
    db::set(&db, "comment_page_mode", "rows").unwrap();
    let custom = site.visit("/?p=1&replytocom=103").await.expect(200).text();
    assert!(custom.contains("/?p=1&amp;cpage=51#comment-103"));
}

#[tokio::test]
async fn imported_parent_after_child_localizes_and_keeps_the_subsite_prefix() {
    let site = Site::new(true);
    let base = format!("{BASE}/sites/notes");
    let path = db::site_path(site.temp.path(), "notes").unwrap();
    let mut data = Data::default();
    data.set("title", "Notes");
    data.set("user", "editor");
    data.set("email", "editor@example.test");
    data.set("empty", true);
    db::install(&path, &base, &data, &site.password).unwrap();
    let db = db::open(&path, false).unwrap();
    db::set(&db, "WPLANG", "ja").unwrap();
    db::set(&db, "comment_moderation", "0").unwrap();
    let xml = include_str!("fixtures/wordpress-7.2.xml").replace(
        "<wp:comment_approved>0</wp:comment_approved>",
        "<wp:comment_approved>1</wp:comment_approved>",
    );
    wxr::import(&db, &base, &xml, None, false).unwrap();
    let page = site
        .visit("/sites/notes/?p=1&replytocom=2")
        .await
        .expect(200)
        .text();
    assert!(page.contains("Alice &amp; Bob さんに返信") && page.contains("返信をキャンセル"));
    assert!(page.contains(r#"action="/sites/notes/wp-comments-post.php""#));
    assert!(page.contains("comment depth-2") && page.contains(&parent_field(2)));
    let location = format!("{base}/%E6%97%A5%E6%9C%AC%E8%AA%9E/");
    assert!(page.contains(&format!("{location}?replytocom=2#respond")));
    let posted=submit(&site,&Client::default(),"/sites/notes","comment_post_ID=1&comment_parent=2&author=Rae&email=reader%40example.test&comment=Subsite+response").await;
    assert_eq!(
        posted.expect(303).headers["location"],
        format!("{location}#comment-3")
    );
    assert!(
        site.visit("/sites/notes/?p=1")
            .await
            .expect(200)
            .text()
            .contains("Subsite response")
    );
    site.visit("/?p=1").await.expect(404);
}

#[tokio::test]
async fn moderation_settings_are_atomic_and_change_public_reply_and_page_limits() {
    let mut site = Site::new(false);
    sample(&site);
    let admin = site.admin().await;
    let defaults = site
        .api(&admin, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(defaults["thread_comments"], true);
    assert_eq!(defaults["thread_comments_depth"], 5);
    assert_eq!(defaults["page_comments"], false);
    assert_eq!(defaults["comments_per_page"], 50);
    for invalid in [
        json!({"thread_comments":false,"thread_comments_depth":1}),
        json!({"thread_comments_depth":11}),
        json!({"comments_per_page":0}),
        json!({"comments_per_page":101}),
        json!({"page_comments":"sometimes"}),
    ] {
        site.api(&admin, "POST", "settings", invalid)
            .await
            .expect(400);
    }
    assert_eq!(
        site.api(&admin, "GET", "settings", Value::Null)
            .await
            .json(),
        defaults
    );
    let changes = json!({"thread_comments":true,"thread_comments_depth":2,"page_comments":true,"comments_per_page":2,"comment_page_mode":"rows","default_comments_page":"oldest"});
    site.api(&Client::default(), "POST", "settings", changes.clone())
        .await
        .expect(401);
    site.api(&admin, "POST", "settings", changes)
        .await
        .expect(200);
    site.reset_server();
    let first = site.visit("/hello-world/").await.expect(200).text();
    assert!(first.contains("?cpage=2") && !first.contains("Nested response"));
    let second = site.visit("/hello-world/?cpage=2").await.expect(200).text();
    assert!(second.contains("Nested response") && !second.contains("replytocom=3"));
    guest(&site, 3).await.expect(400);
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"thread_comments":"false","page_comments":false}),
    )
    .await
    .expect(200);
    let flat = site
        .visit("/hello-world/?replytocom=1")
        .await
        .expect(200)
        .text();
    assert_eq!(flat.matches("comment depth-1").count(), 4);
    assert!(!flat.contains("replytocom=") && flat.contains(&parent_field(0)));
}

#[test]
fn discussion_options_follow_explicit_sql_settings_import() {
    let site = Site::new(true);
    let sql = format!(
        "{}\nINSERT INTO lab_options VALUES(516,'thread_comments','','yes'),(517,'thread_comments_depth','3','yes'),(518,'comments_per_page','16','yes'),(519,'page_comments','1','yes');",
        include_str!("fixtures/wordpress-7.2.sql")
    );
    let db = site.db();
    let report = wordpress_rust::mysql::import(
        &db,
        BASE,
        &sql,
        &wordpress_rust::mysql::Options {
            prefix: Some("lab_"),
            settings: true,
            ..Default::default()
        },
    )
    .unwrap();
    for (key, want) in [
        ("thread_comments", "0"),
        ("thread_comments_depth", "3"),
        ("comments_per_page", "16"),
        ("page_comments", "1"),
    ] {
        assert!(report.applied_settings.iter().any(|s| s == key));
        assert_eq!(db::opt(&db, key, "").unwrap(), want);
    }
}
