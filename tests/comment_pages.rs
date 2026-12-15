mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use wordpress_rust::{
    db,
    mysql::{self, Options},
};

fn fixture(s: &Site) {
    s.db().execute_batch(
        "INSERT INTO wp_comments(comment_ID,comment_post_ID,comment_author,comment_content,comment_approved,comment_parent,comment_date) VALUES
        (1,1,'Ada','Old root','approved',0,'2021-02-01 00:00:00'),
        (2,1,'Lou','Middle root','approved',0,'2021-02-02 00:00:00'),
        (3,1,'Rob','Later root','approved',0,'2021-02-03 00:00:00'),
        (4,1,'Kim','First child','approved',1,'2021-02-04 00:00:00'),
        (5,1,'Hal','Second child','approved',1,'2021-02-05 00:00:00'),
        (6,1,'Joe','Hidden note','hold',0,'2021-02-06 00:00:00'),
        (7,1,'Sam','Orphan','approved',6,'2021-02-07 00:00:00'),
        (8,1,'Jan','Grandchild','approved',4,'2021-02-08 00:00:00'),
        (9,1,'Ari','Filtered note','approved',0,'2021-02-09 00:00:00');
        UPDATE wp_comments SET comment_type='order_note' WHERE comment_ID=9;"
    ).unwrap();
}

#[tokio::test]
async fn root_order_is_independent_of_default_page_and_never_reverses_children() {
    let mut s = Site::new(false);
    let a = s.admin().await;
    fixture(&s);
    let initial = s
        .api(&a, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(initial["comment_page_mode"], "threads");
    assert_eq!(initial["default_comments_page"], "newest");
    assert_eq!(initial["comment_order"], "asc");
    for invalid in [
        json!({"default_comments_page":"invalid"}),
        json!({"comment_order":"date"}),
        json!({"comment_page_mode":"other"}),
    ] {
        s.api(&a, "POST", "settings", invalid).await.expect(400);
    }
    s.api(
        &a,
        "POST",
        "settings",
        json!({"page_comments":true,"comments_per_page":2,"comment_order":"desc"}),
    )
    .await
    .expect(200);
    s.reset_server();
    let newest = s.visit("/hello-world/").await.expect(200).text();
    assert!(newest.contains("?cpage=1#comments") && newest.contains("?cpage=2#comment-3"));
    assert!(newest.find("Orphan").unwrap() < newest.find("Later root").unwrap());
    assert!(
        !newest.contains("Old root")
            && !newest.contains("Hidden note")
            && !newest.contains("Filtered note")
    );
    let first = s.visit("/hello-world/?cpage=1").await.expect(200).text();
    let at = |name| first.find(name).unwrap();
    assert!(at("Middle root") < at("Old root"));
    assert!(
        at("Old root") < at("First child")
            && at("First child") < at("Grandchild")
            && at("Grandchild") < at("Second child")
    );
    assert!(first.contains("?cpage=2#comments") && !first.contains("Later root"));
    assert_eq!(first.matches("class=\"comment-body\"").count(), 5);
    s.visit("/hello-world/?cpage=3").await.expect(404);
    let target = s
        .visit("/hello-world/?replytocom=8")
        .await
        .expect(200)
        .text();
    assert!(
        target.contains(r#"id="comment_parent" value="8""#)
            && target.contains("?cpage=1#comment-8")
    );
    let item = s
        .visit("/wp-json/wp/v2/comments/8")
        .await
        .expect(200)
        .json();
    assert_eq!(
        item["link"],
        format!("{BASE}/hello-world/?cpage=1#comment-8")
    );
    let block = s
        .api(
            &a,
            "POST",
            "block-renderer/core/latest-comments",
            json!({"attributes":{"commentsToShow":4}}),
        )
        .await
        .expect(200)
        .json();
    assert!(
        block["rendered"]
            .as_str()
            .unwrap()
            .contains("/hello-world/?cpage=1#comment-8")
    );
    let form = format!(
        "comment_post_ID=1&comment_parent=5&comment=A+new+reply&_wpnonce={}",
        a.nonce
    );
    let posted = s
        .request(
            &a,
            "POST",
            "/wp-comments-post.php",
            &[("content-type", "application/x-www-form-urlencoded")],
            form.into_bytes(),
        )
        .await;
    assert_eq!(
        posted.expect(303).headers["location"],
        format!("{BASE}/hello-world/?cpage=1#comment-10")
    );
    assert!(
        s.visit("/hello-world/?cpage=1")
            .await
            .expect(200)
            .text()
            .contains("A new reply")
    );
    s.api(
        &a,
        "POST",
        "settings",
        json!({"default_comments_page":"oldest","comment_order":"asc"}),
    )
    .await
    .expect(200);
    let oldest = s.visit("/hello-world/").await.expect(200).text();
    assert!(oldest.find("Old root").unwrap() < oldest.find("Middle root").unwrap());
    assert!(!oldest.contains("cpage=1#comment-"));
    assert_eq!(
        s.visit("/wp-json/wp/v2/comments/8")
            .await
            .expect(200)
            .json()["link"],
        format!("{BASE}/hello-world/#comment-8")
    );
}

#[tokio::test]
async fn flat_mode_and_legacy_settings_keep_individual_anchors() {
    let s = Site::new(false);
    fixture(&s);
    let db = s.db();
    db.execute("DELETE FROM wp_options WHERE option_name IN ('default_comments_page','comment_page_mode','comment_order')",[]).unwrap();
    db::set(&db, "page_comments", "1").unwrap();
    db::set(&db, "comments_per_page", "2").unwrap();
    let oldest = s.visit("/hello-world/").await.expect(200).text();
    assert!(oldest.contains("Old root") && !oldest.contains("First child"));
    assert_eq!(
        s.visit("/wp-json/wp/v2/comments/8")
            .await
            .expect(200)
            .json()["link"],
        format!("{BASE}/hello-world/?cpage=4#comment-8")
    );
    db::set(&db, "comment_page_mode", "threads").unwrap();
    db::set(&db, "thread_comments", "0").unwrap();
    db::set(&db, "default_comments_page", "newest").unwrap();
    let newest = s.visit("/hello-world/").await.expect(200).text();
    assert!(newest.contains("Grandchild") && !newest.contains("replytocom="));
    assert_eq!(newest.matches("class=\"comment-body\"").count(), 1);
    assert_eq!(
        s.visit("/wp-json/wp/v2/comments/8")
            .await
            .expect(200)
            .json()["link"],
        format!("{BASE}/hello-world/?cpage=4#comment-8")
    );
}

#[tokio::test]
async fn oversized_roots_use_one_consistent_window_for_pages_replies_and_rest() {
    let s = Site::new(false);
    let db = s.db();
    db::set(&db, "page_comments", "1").unwrap();
    db::set(&db, "comments_per_page", "10").unwrap();
    db.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<101)
        INSERT INTO wp_comments(comment_post_ID,comment_author,comment_content,comment_approved,comment_parent)
        SELECT 1,'Author '||i,'Reply '||i,'approved',CASE WHEN i=1 THEN 0 ELSE 1 END FROM n;").unwrap();
    let body = s.visit("/hello-world/").await.expect(200).text();
    assert!(body.contains("?cpage=11#comment-101"));
    assert_eq!(body.matches("class=\"comment-body\"").count(), 1);
    let selected = s
        .visit("/hello-world/?replytocom=24")
        .await
        .expect(200)
        .text();
    assert!(
        selected.contains("?cpage=3#comment-24")
            && selected.contains(r#"id="comment_parent" value="24""#)
    );
    assert_eq!(
        s.visit("/wp-json/wp/v2/comments/24")
            .await
            .expect(200)
            .json()["link"],
        format!("{BASE}/hello-world/?cpage=3#comment-24")
    );
}

#[test]
fn order_and_initial_page_follow_reviewed_sql_settings_but_local_page_mode_stays_native() {
    let s = Site::new(true);
    let sql = format!(
        "{}\nINSERT INTO lab_options VALUES (901,'comment_order','desc','yes'),(902,'default_comments_page','oldest','yes'),(903,'comment_page_mode','rows','yes');",
        include_str!("fixtures/wordpress-7.2.sql")
    );
    let report = mysql::import(
        &s.db(),
        BASE,
        &sql,
        &Options {
            prefix: Some("lab_"),
            settings: true,
            ..Default::default()
        },
    )
    .unwrap();
    for (key, want) in [
        ("comment_order", "desc"),
        ("default_comments_page", "oldest"),
    ] {
        assert!(report.applied_settings.iter().any(|k| k == key));
        assert_eq!(db::opt(&s.db(), key, "").unwrap(), want);
    }
    assert_eq!(
        db::opt(&s.db(), "comment_page_mode", "").unwrap(),
        "threads"
    );
}
