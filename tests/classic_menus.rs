mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use std::process::Command;
use wordpress_rust::{db, posts, wxr};

const SOURCE: &str = "https://classic.example.test";
fn document(items: &str) -> String {
    format!(
        r#"<rss xmlns:wp="http://wordpress.org/export/1.2/" xmlns:dc="http://purl.org/dc/elements/1.1/"><channel>
    <wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>{SOURCE}</wp:base_blog_url>
    <wp:category><wp:term_id>1</wp:term_id><wp:category_nicename>news</wp:category_nicename><wp:cat_name>News</wp:cat_name></wp:category>
    <wp:term><wp:term_id>50</wp:term_id><wp:term_taxonomy>nav_menu</wp:term_taxonomy><wp:term_slug>main</wp:term_slug><wp:term_name>Main menu</wp:term_name></wp:term>
    {items}</channel></rss>"#
    )
}
fn field(key: &str, val: &str) -> String {
    format!(
        "<wp:postmeta><wp:meta_key>_menu_item_{key}</wp:meta_key><wp:meta_value><![CDATA[{val}]]></wp:meta_value></wp:postmeta>"
    )
}
fn item(id: i64, parent: i64, order: i64, label: &str, kind: &str, fields: &str) -> String {
    let details = field("type", kind) + &field("menu_item_parent", &parent.to_string()) + fields;
    format!(
        r#"<item><title><![CDATA[{label}]]></title><dc:creator>writer</dc:creator>
      <wp:post_id>{id}</wp:post_id><wp:post_type>nav_menu_item</wp:post_type><wp:status>publish</wp:status>
      <wp:post_name>item-{id}</wp:post_name><wp:menu_order>{order}</wp:menu_order>
      <category domain="nav_menu" nicename="main">Main menu</category>{details}</item>"#
    )
}
fn custom(id: i64, parent: i64, label: &str, url: &str) -> String {
    item(id, parent, id, label, "custom", &field("url", url))
}
fn target(name: &str, id: i64) -> String {
    field("object", name) + &field("object_id", &id.to_string())
}
fn menu(site: &Site) -> wordpress_rust::posts::Post {
    let db = site.db();
    let id: i64 = db
        .query_row(
            "SELECT ID FROM wp_posts WHERE post_type='wp_navigation'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    posts::get(&db, "wp_navigation", id).unwrap()
}
fn menu_count(site: &Site) -> usize {
    site.db()
        .query_row(
            "SELECT COUNT(*) FROM wp_posts WHERE post_type='wp_navigation'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn wxr_forward_references_are_private_until_review_publication_and_selection() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    site.api(
        &admin,
        "POST",
        "pages",
        json!({"slug":"unrelated","title":"Occupied ID","status":"publish"}),
    )
    .await
    .expect(201);
    let items= [
        item(14,12,1,"","taxonomy",&target("category",1)),
        item(12,0,2,"","post_type",&target("page",1)),
        item(11,0,1,"Start","custom",&field("url","/")),
        item(16,12,2,"Links --> & docs","custom",&(field("url","https://docs.example.test/start?a=1&b=2")+&field("target","_blank"))),
        custom(18,0,"Mapped","/old/#main"),
        r#"<item><wp:post_id>1</wp:post_id><wp:post_type>page</wp:post_type><wp:post_name>destination</wp:post_name>
        <wp:status>publish</wp:status><title>Destination</title><link>https://classic.example.test/old/</link></item>"#.to_owned()
    ].concat();
    let source = document(&items);
    let import = |s: &Site, dry| wxr::import(&s.db(), BASE, &source, None, dry).unwrap();
    let planned = import(&site, true);
    assert_eq!(planned.created, 6);
    assert_eq!(planned.classic_menus.created_private, 1);
    assert_eq!(planned.classic_menus.converted_items, 5);
    assert_eq!(menu_count(&site), 0);
    let report = import(&site, false);
    assert_eq!(report.classic_menus.converted_items, 5);
    let m = menu(&site);
    assert_eq!(m.status, "private");
    assert_eq!(m.title, "Main menu");
    assert_eq!(db::opt(&site.db(), "primary_navigation", "0").unwrap(), "0");
    let path = format!("navigation/{}", m.id);
    let review = site
        .api(&admin, "GET", &format!("{path}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(review["content"]["raw"], m.content);
    assert!(
        !site
            .visit("/")
            .await
            .expect(200)
            .text()
            .contains("docs.example.test")
    );
    assert_ne!(
        site.visit(&format!("/wp-json/wp/v2/{path}")).await.status,
        200
    );
    let mapped: i64 = site
        .db()
        .query_row(
            "SELECT ID FROM wp_posts WHERE post_name='destination'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(mapped, 1);
    let raw = &m.content;
    assert!(raw.starts_with("<!-- wp:navigation-link "), "{raw}");
    let (start, rest) = raw.split_once("<!-- wp:navigation-submenu ").unwrap();
    let (sub, after) = rest.split_once("<!-- /wp:navigation-submenu -->").unwrap();
    assert!(start.contains("Start") && start.contains(&format!("{BASE}/")));
    assert!(sub.contains(&format!(r#""id":{mapped},"kind":"post-type""#)));
    assert!(sub.contains(r#""id":2,"kind":"taxonomy""#));
    assert!(sub.find("Destination").unwrap() < sub.find("News").unwrap());
    assert!(sub.find("News").unwrap() < sub.find("Links").unwrap());
    assert!(sub.contains(r"Links \u002d\u002d\u003e \u0026 docs"));
    assert!(sub.contains(r#""opensInNewTab":true"#));
    assert!(after.contains(&format!("{BASE}/?page_id={mapped}#main")));
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"primary_navigation":m.id}),
    )
    .await
    .expect(400);
    site.api(
        &admin,
        "POST",
        &path,
        json!({"status":"publish","title":"Edited","version":m.version}),
    )
    .await
    .expect(200);
    assert!(
        !site
            .visit("/")
            .await
            .expect(200)
            .text()
            .contains("docs.example.test")
    );
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"primary_navigation":m.id}),
    )
    .await
    .expect(200);
    site.reset_server();
    let html = site.visit("/").await.expect(200).text();
    for want in [
        "/destination/",
        "/category/news/",
        r#"<details><summary aria-label="Submenu: Destination">"#,
        r#"<ul class="wp-block-navigation__submenu-container">"#,
        r#"target="_blank" rel="noopener noreferrer""#,
        "docs.example.test/start?a=1&amp;b=2",
        "Mapped",
    ] {
        assert!(html.contains(want), "missing {want}: {html}");
    }
    assert!(!html.contains("/unrelated/"));
    let retry = import(&site, false);
    assert_eq!(retry.skipped_existing, 6);
    assert_eq!(retry.classic_menus.created_private, 0);
    assert_eq!(menu_count(&site), 1);
    let append = document(&custom(99, 0, "New", "https://elsewhere.example.test/"));
    let a = wxr::import(&site.db(), BASE, &append, None, false).unwrap();
    assert_eq!(a.classic_menus.existing_menu_items, 1);
    let unchanged = menu(&site);
    assert_eq!(unchanged.title, "Edited");
    assert_eq!(unchanged.content, m.content);
    assert_eq!(unchanged.status, "publish");
    assert_eq!(
        db::opt(&site.db(), "primary_navigation", "0").unwrap(),
        m.id.to_string()
    );
}

#[test]
fn malformed_and_ineligible_items_never_become_clickable_or_promote_their_children() {
    let site = Site::new(true);
    let source=document(&[
        item(20,0,1,"Hidden","post_type",&target("page",61)),
        item(21,0,2,"Missing","post_type",&target("post",77)),
        item(22,0,3,"Type mismatch","taxonomy",&target("post_tag",1)),
        custom(23,0,"Rejected","file:///not-public"),
        custom(24,23,"Orphan","#anchor"),
        custom(25,26,"Cycle1","#anchor"),
        custom(26,25,"Cycle2","#anchor"),
        custom(27,0,"Draft","#anchor").replace(">publish<",">draft<"),
        custom(28,0,"Locked","#anchor").replace("</item>","<wp:post_password>locked</wp:post_password></item>"),
        custom(29,0,"Unsupported","//example.test/"),
        custom(30,0,"Ambiguous","#foo").replace("</item>",&(field("url","#other")+"</item>")),
        custom(31,0,"Valid","https://classic.example.test/unmatched/"),
        custom(32,0,"Credentials","https://somebody@example.test/"),
        r#"<item><wp:post_id>61</wp:post_id><wp:post_type>page</wp:post_type><wp:status>private</wp:status><title>Hidden title</title></item>"#.to_owned(),
    ].concat());
    let report = wxr::import(&site.db(), BASE, &source, None, false)
        .unwrap()
        .classic_menus;
    assert_eq!(report.created_private, 1);
    assert_eq!(report.nonpublic_items, 2);
    assert_eq!(report.invalid_items, 7);
    assert_eq!(report.unreachable_items, 3);
    assert_eq!(report.converted_items, 1);
    assert_eq!(report.source_urls_retained, 1);
    let m = menu(&site);
    assert_eq!(m.content.matches("<!-- wp:").count(), 1);
    assert!(m.content.contains("Valid"));
    assert!(
        m.content
            .contains("https://classic.example.test/unmatched/")
    );
}

#[test]
fn deep_trees_are_not_truncated_and_private_quarantine_survives_round_trip() {
    let s = Site::new(true);
    let deep = (1..=13)
        .map(|id| custom(id, id - 1, "Too deep", "#link"))
        .collect::<String>();
    let result = wxr::import(&s.db(), BASE, &document(&deep), None, false).unwrap();
    assert_eq!(result.classic_menus.over_limit_items, 13);
    assert_eq!(menu_count(&s), 0);
    let valid = document(&custom(42, 0, "Accepted", "#section"));
    wxr::import(&s.db(), BASE, &valid, None, false).unwrap();
    let xml = wxr::export(&s.db(), BASE).unwrap();
    let copy = Site::new(true);
    let imported = wxr::import(&copy.db(), BASE, &xml, None, false).unwrap();
    assert_eq!(imported.classic_menus.nonpublic_items, 14);
    assert_eq!(imported.classic_menus.created_private, 0);
    assert_eq!(menu_count(&copy), 1);
    assert_eq!(menu(&s).content, menu(&copy).content);
    assert_eq!(menu(&copy).status, "private");
}

#[test]
fn offline_mysql_cli_uses_the_same_source_map_and_dry_run() {
    let site = Site::new(true);
    let dump = site.temp.path().join("navigation.sql");
    std::fs::write(&dump,r#"
INSERT INTO wp_posts (ID,post_type,post_status,post_password,post_title,post_name,menu_order) VALUES
 (5,'nav_menu_item','publish','','Read me','menu-a',1),
 (6,'nav_menu_item','publish','','Documentation','menu-b',2),
 (7,'page','publish','','Guide','guide',0);
INSERT INTO wp_terms (term_id,name,slug) VALUES (8,'Guides','guides');
INSERT INTO wp_term_taxonomy(term_taxonomy_id,term_id,taxonomy) VALUES (13,8,'nav_menu');
INSERT INTO wp_term_relationships(object_id,term_taxonomy_id) VALUES (5,13),(6,13);
INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES
 (5,'_menu_item_type','post_type'),(5,'_menu_item_object','page'),(5,'_menu_item_object_id','7'),
 (6,'_menu_item_type','custom'),(6,'_menu_item_menu_item_parent','5'),(6,'_menu_item_url','https://docs.example.test/');
"#).unwrap();
    let run = |dry: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"));
        cmd.env("WP_DATA_DIR", site.temp.path())
            .env("WP_ORIGIN", BASE)
            .env_remove("WP_SITE")
            .arg("import-mysql")
            .arg(&dump)
            .args(["--source-url", SOURCE]);
        if dry {
            cmd.arg("--dry-run");
        }
        let result = cmd.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let dry = run(true);
    assert_eq!(dry["content"]["classic_menus"]["created_private"], 1);
    assert_eq!(menu_count(&site), 0);
    let actual = run(false);
    assert_eq!(actual["content"]["classic_menus"]["converted_items"], 2);
    let m = menu(&site);
    assert_eq!(m.status, "private");
    assert_eq!(m.title, "Guides");
    assert!(m.content.starts_with("<!-- wp:navigation-submenu "));
    assert!(m.content.contains("Read me") && m.content.contains("https://docs.example.test/"));
    assert_eq!(run(false)["content"]["classic_menus"]["created_private"], 0);
    assert_eq!(menu_count(&site), 1);
}

#[test]
fn two_sources_with_the_same_slug_and_item_id_keep_separate_private_snapshots() {
    let site = Site::new(true);
    let first = document(&custom(3, 0, "First item", "#one"));
    let second = document(&custom(3, 0, "Second item", "#two"))
        .replace(SOURCE, "https://second.example.test")
        .replace("Main menu", "二番目のメニュー");
    let db = site.db();
    for source in [&first, &second] {
        let result = wxr::import(&db, BASE, source, None, false).unwrap();
        assert_eq!(result.classic_menus.created_private, 1);
    }
    assert_eq!(menu_count(&site), 2);
    let second_id:i64 = db.query_row(
        "SELECT ID FROM wp_posts WHERE post_type='wp_navigation' AND post_title='二番目のメニュー'",
        [],|r|r.get(0)
    ).unwrap();
    let second = posts::get(&db, "wp_navigation", second_id).unwrap();
    assert_eq!(second.status, "private");
    assert!(second.content.contains("Second item") && !second.content.contains("First item"));
    let retry = wxr::import(&db, BASE, &first, None, false).unwrap();
    assert_eq!(retry.classic_menus.created_private, 0);
    assert_eq!(menu_count(&site), 2);
}
