mod common;
use common::{BASE, Client, Reply, Site};
use serde_json::{Value, json};
use wordpress_rust::{
    db,
    mysql::{self, Options},
    posts,
};

async fn guest(site: &Site, id: i64) -> Reply {
    site.request(
        &Client::default(),
        "POST",
        "/wp-comments-post.php",
        &[("content-type", "application/x-www-form-urlencoded")],
        format!(
            "comment_post_ID={id}&author=Robin&email=guest{id}%40example.test&comment=Guest+note"
        )
        .into_bytes(),
    )
    .await
}

#[tokio::test]
async fn registered_only_discussion_preserves_public_history_and_links_back_to_the_article() {
    let mut site = Site::new(false);
    let admin = site.admin().await;
    let defaults = site
        .api(&admin, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(defaults["comment_registration"], false);
    assert_eq!(defaults["close_comments_for_old_posts"], false);
    assert_eq!(defaults["close_comments_days_old"], 14);
    assert!(
        site.visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains(r#"id="commentform""#)
    );
    let change = json!({"comment_registration":true,"language":"ja"});
    site.api(&Client::default(), "POST", "settings", change.clone())
        .await
        .expect(401);
    site.api(&admin, "POST", "settings", change)
        .await
        .expect(200);
    site.reset_server();
    let public = site.visit("/hello-world/").await.expect(200).text();
    assert!(public.contains(r#"id="respond" class="must-log-in""#));
    assert!(
        public.contains(
            r#"href="/wp-login.php?wpr_return=1">コメントするにはログインしてください。"#
        )
    );
    assert!(!public.contains(r#"id="commentform""#));
    assert!(
        site.visit("/wp-login.php?wpr_return=1")
            .await
            .expect(200)
            .text()
            .contains("wpr_return")
    );
    guest(&site, 1).await.expect(401);
    let posted = site
        .api(
            &admin,
            "POST",
            "comments",
            json!({"post":1,"content":"Member note"}),
        )
        .await
        .expect(201)
        .json();
    let id = posted["id"].as_i64().unwrap();
    let path = format!("/hello-world/?replytocom={id}");
    let public = site.visit(&path).await.expect(200).text();
    assert!(public.contains("Member note") && public.contains("must-log-in"));
    assert!(!public.contains("replytocom=") && !public.contains(r#"id="commentform""#));
    let private = site
        .request(&admin, "GET", &path, &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(
        private.contains(r#"id="commentform""#)
            && private.contains(&format!(r#"id="comment_parent" value="{id}""#))
    );
    assert!(!private.contains("must-log-in"));
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"comment_registration":"false"}),
    )
    .await
    .expect(200);
    guest(&site, 1).await.expect(303);
    assert!(
        !site
            .visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("Guest note")
    );
}

#[tokio::test]
async fn old_posts_keep_replies_while_pages_and_the_stored_status_are_not_changed() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let publish = |title: &str| json!({"title":title,"status":"publish","comment_status":"open","date_gmt":"2001-02-03T01:02:03","content":"<!-- wp:post-comments-link /-->"});
    let item = site
        .api(&admin, "POST", "posts", publish("Old note"))
        .await
        .expect(201)
        .json();
    let id = item["id"].as_i64().unwrap();
    let page = site
        .api(&admin, "POST", "pages", publish("Open page"))
        .await
        .expect(201)
        .json();
    let reply = site
        .api(
            &admin,
            "POST",
            "comments",
            json!({"post":id,"content":"Archive comment"}),
        )
        .await
        .expect(201)
        .json();
    let endpoint = format!("comments/{}?context=edit", reply["id"]);
    assert_eq!(
        site.api(&admin, "GET", &endpoint, Value::Null)
            .await
            .expect(200)
            .json()["can_reply"],
        true
    );
    let path = format!("/?p={id}");
    let before = site.visit(&path).await.expect(200).text();
    for expected in [
        "wp-block-post-comments-link",
        r#"id="commentform""#,
        "replytocom=",
        r#"title="Comments" href="#,
    ] {
        assert!(before.contains(expected), "missing {expected}");
    }
    for invalid in [
        json!({"close_comments_days_old":-1,"close_comments_for_old_posts":true}),
        json!({"close_comments_days_old":36_501}),
        json!({"close_comments_for_old_posts":"always"}),
    ] {
        site.api(&admin, "POST", "settings", invalid)
            .await
            .expect(400);
    }
    assert_eq!(
        site.api(&admin, "GET", "settings", Value::Null)
            .await
            .expect(200)
            .json()["close_comments_for_old_posts"],
        false
    );
    site.api(&admin,"POST","settings",json!({"timezone":"Asia/Tokyo","close_comments_for_old_posts":true,"close_comments_days_old":"14"})).await.expect(200);
    let after = site.visit(&path).await.expect(200).text();
    assert!(after.contains("Archive comment"));
    for hidden in [
        "wp-block-post-comments-link",
        r#"id="commentform""#,
        "replytocom=",
        r#"title="Comments" href="#,
        "must-log-in",
    ] {
        assert!(!after.contains(hidden), "unexpected {hidden}");
    }
    assert_eq!(
        site.api(&admin, "GET", &endpoint, Value::Null)
            .await
            .expect(200)
            .json()["can_reply"],
        false
    );
    guest(&site, id).await.expect(403);
    site.api(
        &admin,
        "POST",
        "comments",
        json!({"post":id,"content":"Too late"}),
    )
    .await
    .expect(403);
    let page_id = page["id"].as_i64().unwrap();
    assert!(
        site.visit(&format!("/?page_id={page_id}"))
            .await
            .expect(200)
            .text()
            .contains(r#"id="commentform""#)
    );
    guest(&site, page_id).await.expect(303);
    assert_eq!(posts::by_id(&site.db(), id).unwrap().comments, "open");
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"close_comments_days_old":0}),
    )
    .await
    .expect(200);
    guest(&site, id).await.expect(303);
    site.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Closed","comment_status":"closed","status":"publish"}),
    )
    .await
    .expect(201);
    assert!(
        !site
            .visit("/closed/")
            .await
            .expect(200)
            .text()
            .contains(r#"id="commentform""#)
    );
}

#[tokio::test]
async fn sql_settings_are_explicit_and_invalid_cutoffs_are_not_silently_enabled() {
    let source = format!(
        "{}\nINSERT INTO lab_options VALUES (801,'comment_registration','1','yes'),(802,'close_comments_for_old_posts','1','yes'),(803,'close_comments_days_old','10','yes'),(804,'default_comment_status','closed','yes'),(805,'comment_moderation','0','yes');",
        include_str!("fixtures/wordpress-7.2.sql")
    );
    let site = Site::new(true);
    let db = site.db();
    let import = |dry_run, settings| {
        mysql::import(
            &db,
            BASE,
            &source,
            &Options {
                prefix: Some("lab_"),
                settings,
                dry_run,
                ..Default::default()
            },
        )
        .unwrap()
    };
    assert!(import(true, false).applied_settings.is_empty());
    let dry = import(true, true);
    assert!(
        dry.applied_settings
            .iter()
            .any(|n| n == "comment_registration")
    );
    assert_eq!(db::opt(&db, "comment_registration", "0").unwrap(), "0");
    let applied = import(false, true);
    for (key, want) in [
        ("comment_registration", "1"),
        ("close_comments_for_old_posts", "1"),
        ("close_comments_days_old", "10"),
        ("default_comment_status", "closed"),
    ] {
        assert!(applied.applied_settings.iter().any(|n| n == key));
        assert_eq!(db::opt(&db, key, "").unwrap(), want);
    }
    assert_eq!(db::opt(&db, "comment_moderation", "1").unwrap(), "1");
    let admin = site.admin().await;
    let new_post = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Initial state","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(new_post["comment_status"], "closed");
    let invalid = Site::new(true);
    let bad = mysql::import(
        &invalid.db(),
        BASE,
        &source.replace("'10','yes'", "'x','yes'"),
        &Options {
            prefix: Some("lab_"),
            settings: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        bad.unsupported_settings,
        ["close_comments_days_old", "close_comments_for_old_posts"]
    );
    assert_eq!(
        db::opt(&invalid.db(), "close_comments_for_old_posts", "0").unwrap(),
        "0"
    );
}
