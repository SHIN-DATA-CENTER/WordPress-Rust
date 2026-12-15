mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::fs;
use wordpress_rust::{
    auth, db,
    theme_convert::{Options, analyze},
    themes::{self, Package},
};

const TS: &str = include_str!("../themes/dist/fieldnotes.wpr.json");
const JS: &str = include_str!("../themes/dist/afterhours.wpr.json");

async fn pattern(s: &Site, a: &Client, body: &str, status: &str) -> i64 {
    s.api(
        a,
        "POST",
        "blocks",
        json!({"title":"Journal links","content":body,"status":status}),
    )
    .await
    .expect(201)
    .json()["id"]
        .as_i64()
        .unwrap()
}
async fn selection(s: &Site, a: &Client) -> i64 {
    s.api(a, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json()["sidebar_pattern"]
        .as_i64()
        .unwrap()
}
async fn select(s: &Site, a: &Client, id: i64, status: u16) {
    s.api(a, "POST", "settings", json!({"sidebar_pattern":id}))
        .await
        .expect(status);
}

#[tokio::test]
async fn opt_in_per_site_pattern_is_persistent_and_requires_admin_and_public_data() {
    let mut s = Site::new(false);
    let a = s.admin().await;
    let private = pattern(&s, &a, "<p>Only the editor</p>", "private").await;
    let body = format!(
        r#"<p>Along the shore</p><!-- wp:block {{"ref":{private}}} /--><!-- wp:search {{"label":"Find books"}} /-->"#
    );
    let id = pattern(&s, &a, &body, "draft").await;
    let post = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Plain post","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    for bad in [-1, id, private, post["id"].as_i64().unwrap(), 999999] {
        select(&s, &a, bad, 400).await;
    }
    assert_eq!(selection(&s, &a).await, 0);
    let path = format!("blocks/{id}");
    s.api(&a, "POST", &path, json!({"status":"publish"}))
        .await
        .expect(200);
    select(&s, &Client::default(), id, 401).await;
    let password = auth::random();
    s.api(&a,"POST","users",json!({"username":"edit","email":"edit@example.test","password":password,"roles":["editor"]})).await.expect(201);
    let editor = s.login("edit", &password).await;
    select(&s, &editor, id, 403).await;
    // Losing the second validation must roll back earlier changes in the same settings update.
    s.api(
        &a,
        "POST",
        "settings",
        json!({"sidebar_pattern":id,"show_on_front":"page"}),
    )
    .await
    .expect(400);
    assert_eq!(selection(&s, &a).await, 0);
    assert!(!s.visit("/").await.text().contains("wpr-widget-area"));
    select(&s, &a, id, 200).await;
    let db = s.db();
    db::set(&db, "WPLANG", "ja").unwrap();
    for source in [TS, JS] {
        Package::parse(source).unwrap().install(&db, false).unwrap();
    }
    s.reset_server();
    assert_eq!(selection(&s, &a).await, id);
    for theme in ["paper", "midnight", "afterhours", "fieldnotes"] {
        themes::activate(&db, theme).unwrap();
        for url in ["/", "/hello-world/"] {
            let page = s.visit(url).await.expect(200).text();
            assert_eq!(
                page.matches(r#"<aside class="wpr-widget-area" aria-label="サイドバー">"#)
                    .count(),
                1,
                "{theme} {url}"
            );
            assert!(
                page.contains("Along the shore") && page.contains("Find books"),
                "{theme} {url}"
            );
            assert!(!page.contains("Only the editor"));
            assert!(page.find("</main>").unwrap() < page.find("Along the shore").unwrap());
        }
    }
    select(&s, &a, 0, 200).await;
    assert!(!s.visit("/").await.text().contains("Along the shore"));
    select(&s, &a, id, 200).await;
    s.api(&a, "POST", &path, json!({"status":"draft"}))
        .await
        .expect(200);
    assert_eq!(selection(&s, &a).await, 0);
    s.api(&a, "POST", &path, json!({"status":"publish"}))
        .await
        .expect(200);
    assert!(!s.visit("/").await.text().contains("Along the shore"));
    select(&s, &a, id, 200).await;
    s.api(&a, "DELETE", &path, Value::Null).await.expect(200);
    assert_eq!(selection(&s, &a).await, 0);
    // A stale manually restored setting cannot revive a trashed pattern.
    db::set(&db, "sidebar_pattern", &id.to_string()).unwrap();
    assert!(
        !s.visit("/")
            .await
            .expect(200)
            .text()
            .contains("Along the shore")
    );
}

#[tokio::test]
async fn layouts_need_one_explicit_optional_slot_and_shared_parts_cannot_duplicate_it() {
    let s = Site::new(false);
    let a = s.admin().await;
    let id = pattern(&s, &a, "<p>Primary news</p>", "publish").await;
    select(&s, &a, id, 200).await;
    for (route, markup) in [
        (
            "templates/paper//front-page",
            "{{sidebar}}{{content}}{{sidebar}}",
        ),
        (
            "template-parts/paper//header",
            "<header>{{sidebar}}</header>",
        ),
    ] {
        s.api(&a, "POST", route, json!({"content":markup}))
            .await
            .expect(400);
    }
    let h = "templates/paper//front-page";
    let layout = s
        .api(&a, "POST", h, json!({"content":"<main>{{content}}</main>"}))
        .await
        .expect(200)
        .json();
    assert!(!s.visit("/").await.text().contains("Primary news"));
    assert!(
        s.visit("/hello-world/")
            .await
            .text()
            .contains("Primary news")
    );
    s.api(
        &a,
        "POST",
        h,
        json!({"content":"{{sidebar}}<main>{{content}}</main>","version":layout["version"]}),
    )
    .await
    .expect(200);
    let home = s.visit("/").await.expect(200).text();
    assert!(home.find("Primary news").unwrap() < home.find("<main>").unwrap());
    let mut bad: Value = serde_json::from_str(JS).unwrap();
    bad["parts"] = json!({"footer":"{{sidebar}}"});
    assert!(Package::parse(&bad.to_string()).is_err());
}

#[tokio::test]
async fn classic_static_slots_use_selected_pattern_not_sidebar_php() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("seaside");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("style.css"),
        "/*\nTheme Name: Seaside\nText Domain: seaside\nLicense: GPL-2.0-or-later\n*/",
    )
    .unwrap();
    fs::write(
        root.join("sidebar.php"),
        "<p>Original sidebar template</p><?php dynamic_sidebar('news'); ?>",
    )
    .unwrap();
    let file = root.join("index.php");
    let options = Options {
        dry_run: true,
        ..Default::default()
    };
    fs::write(&file,"<?php get_header(); if(have_posts()): the_content(); else: endif; get_sidebar(); get_footer(); ?>").unwrap();
    let conversion = analyze(&root, &options).unwrap();
    assert!(conversion.report.installable);
    assert!(
        conversion
            .report
            .limitations
            .iter()
            .any(|l| l.contains("get_sidebar()"))
    );
    assert!(conversion.package.contains("{{sidebar}}"));
    assert!(!conversion.package.contains("Original sidebar template"));
    let p = Package::parse(&conversion.package).unwrap();
    let s = Site::new(false);
    let a = s.admin().await;
    p.install(&s.db(), false).unwrap();
    themes::activate(&s.db(), &p.slug).unwrap();
    assert!(
        !s.visit("/")
            .await
            .expect(200)
            .text()
            .contains("wpr-widget-area")
    );
    let id = pattern(&s, &a, "<p>Native highlights</p>", "publish").await;
    select(&s, &a, id, 200).await;
    let page = s.visit("/").await.expect(200).text();
    assert!(page.contains("Native highlights") && !page.contains("Original sidebar template"));
    fs::write(&file, "<?php the_content(); get_sidebar('mobile'); ?>").unwrap();
    let named = analyze(&root, &options).unwrap();
    assert!(
        named
            .report
            .dynamic_php
            .iter()
            .any(|item| item.contains("get_sidebar"))
    );
    assert!(!named.package.contains("{{sidebar}}"));
}
