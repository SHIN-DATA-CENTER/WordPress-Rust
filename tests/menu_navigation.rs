mod common;

use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::extensions;

async fn create(site: &Site, admin: &Client, route: &str, values: Value) -> i64 {
    site.api(admin, "POST", route, values)
        .await
        .expect(201)
        .json()["id"]
        .as_i64()
        .unwrap()
}
async fn select(site: &Site, admin: &Client, menu: i64, status: u16) {
    site.api(
        admin,
        "POST",
        "settings",
        json!({"primary_navigation":menu}),
    )
    .await
    .expect(status);
}
async fn header(site: &Site) -> String {
    let html = site.visit("/").await.expect(200).text();
    html.split_once("<header class=\"mast\">")
        .unwrap()
        .1
        .split_once("</header>")
        .unwrap()
        .0
        .to_owned()
}

#[tokio::test]
async fn menu_keeps_ancestry_and_resolves_current_entities_after_restart() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let page = create(
        &site,
        &admin,
        "pages",
        json!({"title":"Region","status":"publish"}),
    )
    .await;
    let term = create(
        &site,
        &admin,
        "categories",
        json!({"name":"Archive","slug":"archive"}),
    )
    .await;
    let source = format!(
        r#"<!-- wp:home-link /-->
<!-- wp:navigation-submenu {{"kind":"post-type","type":"page","id":{page},"url":"https://obsolete.example.test/"}} -->
<!-- wp:navigation-link {{"kind":"taxonomy","type":"category","id":{term},"url":"https://obsolete.example.test/a"}} /-->
<!-- wp:navigation-submenu {{"label":"More & details"}} -->
<!-- wp:navigation-link {{"kind":"custom","label":"Maps","url":"/maps/?set=city&view=grid","opensInNewTab":true}} /-->
<!-- /wp:navigation-submenu -->
<!-- /wp:navigation-submenu -->"#
    );
    let menu = create(
        &site,
        &admin,
        "navigation",
        json!({"title":"Primary","status":"publish","content":source}),
    )
    .await;
    select(&site, &admin, menu, 200).await;
    site.reset_server();
    let html = header(&site).await;
    assert_eq!(html.matches("<details>").count(), 2);
    assert_eq!(
        html.matches("wp-block-navigation__submenu-container")
            .count(),
        2
    );
    for expected in [
        r#"<summary aria-label="Submenu: Region">"#,
        "<summary>More &amp; details</summary>",
        "category/archive/",
        "/maps/?set=city&amp;view=grid",
        r#"target="_blank" rel="noopener noreferrer""#,
    ] {
        assert!(html.contains(expected), "{expected} in {html}");
    }
    assert!(!html.contains("obsolete"));
    assert!(html.find("Region").unwrap() < html.find("Archive").unwrap());
    assert!(html.find("Archive").unwrap() < html.find("Maps").unwrap());
    site.api(
        &admin,
        "POST",
        &format!("pages/{page}"),
        json!({"title":"地区","slug":"region-now"}),
    )
    .await
    .expect(200);
    site.api(
        &admin,
        "POST",
        &format!("categories/{term}"),
        json!({"name":"Guide","slug":"guide"}),
    )
    .await
    .expect(200);
    site.api(&admin, "POST", "settings", json!({"language":"ja"}))
        .await
        .expect(200);
    let html = header(&site).await;
    for expected in [
        "ホーム",
        "地区 のサブメニュー",
        "/region-now/",
        "/category/guide/",
        ">Guide</a>",
    ] {
        assert!(html.contains(expected), "{expected} in {html}");
    }
    assert!(!html.contains("/category/archive/"));
    for values in [
        json!({"password":"twelve-letters-are-required"}),
        json!({"password":"","status":"draft"}),
    ] {
        site.api(&admin, "POST", &format!("pages/{page}"), values)
            .await
            .expect(200);
        let html = header(&site).await;
        assert!(html.contains("ホーム"));
        for hidden in ["地区", "Guide", "Maps", "/region-now/", "<details>"] {
            assert!(!html.contains(hidden), "{hidden} in {html}");
        }
    }
}

#[tokio::test]
async fn navigation_close_is_a_single_native_disclosure_not_a_dropped_menu_or_link() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let menu = r#"<!-- wp:home-link {"label":"Home path"} /-->
<!-- wp:navigation-link {"label":"About","url":"/about/","kind":"custom"} /-->
<!-- wp:navigation-submenu {"label":"Trails","url":"/trails/","kind":"custom"} -->
<!-- wp:navigation-link {"label":"Highlands","url":"/trails/hills/","kind":"custom"} /-->
<!-- /wp:navigation-submenu -->
<!-- wp:navigation-overlay-close {"displayMode":"both","text":"Close <this> [gallery]","url":"/not-a-link/","label":"No extra link"} /-->"#;
    let id = create(
        &s,
        &a,
        "navigation",
        json!({"title":"Trail menu","content":menu,"status":"publish"}),
    )
    .await;
    select(&s, &a, id, 200).await;
    let article = format!(
        r#"<!-- wp:navigation -->{menu}<!-- /wp:navigation -->
<!-- wp:navigation {{"ref":{id}}} /-->
<!-- wp:navigation {{"ref":{id},"overlayMenu":"never"}} /-->
<!-- wp:navigation {{"overlayMenu":"always"}} --><!-- wp:home-link {{"label":"Other"}} /--><!-- /wp:navigation -->"#
    );
    let post = create(
        &s,
        &a,
        "posts",
        json!({"title":"Trail post","slug":"walk","content":article,"status":"publish"}),
    )
    .await;
    s.reset_server();
    let mast = header(&s).await;
    assert_eq!(mast.matches("wpr-nav-disclosure").count(), 1, "{mast}");
    assert_eq!(mast.matches("Highlands").count(), 1);
    assert!(!mast.contains("not-a-link") && !mast.contains("No extra link"));
    let anon = s
        .visit(&format!("/wp-json/wp/v2/posts/{post}"))
        .await
        .expect(200)
        .json();
    let rendered = anon["content"]["rendered"].as_str().unwrap();
    assert_eq!(
        rendered
            .matches(r#"<details class="wpr-nav-disclosure">"#)
            .count(),
        3,
        "{rendered}"
    );
    assert_eq!(rendered.matches("Open menu").count(), 3);
    assert_eq!(rendered.matches("Close &lt;this&gt; [gallery]").count(), 2);
    assert_eq!(rendered.matches("Highlands").count(), 3);
    assert!(rendered.contains("Close menu") && rendered.contains("×"));
    assert!(
        !rendered.contains("not-a-link")
            && !rendered.contains("No extra link")
            && !rendered.contains("<this>")
    );
    let body = s.visit("/walk/").await.expect(200).text();
    assert!(body.contains(rendered));
}

#[tokio::test]
async fn navigation_close_needs_a_top_level_singleton_and_a_visible_menu() {
    let s = Site::new(true);
    let a = s.admin().await;
    let button =
        r#"<!-- wp:navigation-overlay-close {"text":"Close menu now","displayMode":"text"} /-->"#;
    let link = r#"<!-- wp:home-link {"label":"Valid link"} /-->"#;
    let source = format!(
        r#"<!-- wp:navigation -->{button}<!-- /wp:navigation -->
<!-- wp:navigation -->{link}{button}{button}<!-- /wp:navigation -->
<!-- wp:navigation -->{link}<!-- wp:navigation-submenu {{"label":"More"}} -->{button}<!-- /wp:navigation-submenu --><!-- /wp:navigation -->
<!-- wp:navigation -->{button}{link}<!-- /wp:navigation -->"#
    );
    let id = create(
        &s,
        &a,
        "pages",
        json!({"title":"Mixed","content":source,"status":"publish"}),
    )
    .await;
    let result = s
        .visit(&format!("/wp-json/wp/v2/pages/{id}"))
        .await
        .expect(200)
        .json();
    let html = result["content"]["rendered"].as_str().unwrap();
    assert_eq!(html.matches("Valid link").count(), 1, "{html}");
    assert_eq!(html.matches("Close menu now").count(), 1);
    assert!(!html.contains("×"));
}

#[tokio::test]
async fn article_references_and_inline_groups_share_accessible_literal_navigation() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let menu=create(&site,&admin,"navigation",json!({"title":"Menu","status":"publish","content":r##"<!-- wp:navigation-submenu {"label":"Destinations"} -->
<!-- wp:navigation-link {"kind":"custom","label":"Alpha [gallery] & <i>Beta</i>","url":"#top","opensInNewTab":true} /-->
<!-- /wp:navigation-submenu -->"##})).await;
    let source = format!(
        r#"<!-- wp:navigation {{"ref":{menu}}} /-->
<!-- wp:navigation {{"submenuVisibility":"always"}} -->
<!-- wp:navigation-submenu {{"kind":"custom","label":"Pinned"}} -->
<!-- wp:navigation-link {{"kind":"custom","label":"Field","url":"https://field.example.test/"}} /-->
<!-- /wp:navigation-submenu -->
<!-- /wp:navigation -->"#
    );
    let story = create(
        &site,
        &admin,
        "posts",
        json!({"title":"Travel","content":source,"status":"publish"}),
    )
    .await;
    let route = format!("/wp-json/wp/v2/posts/{story}");
    let body = site.visit(&route).await.expect(200).json()["content"]["rendered"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        body.matches(r#"<nav class="wp-block-navigation""#).count(),
        2,
        "{body}"
    );
    assert_eq!(body.matches("<details>").count(), 1, "{body}");
    for text in [
        "<summary>Destinations</summary>",
        "Alpha [gallery] &amp; &lt;i&gt;Beta&lt;/i&gt;",
        r#"target="_blank""#,
        "noopener",
        "<span>Pinned</span>",
        "https://field.example.test/",
    ] {
        assert!(body.contains(text), "{text} in {body}");
    }
    assert!(!body.contains("<i>Beta</i>"));
    site.api(
        &admin,
        "POST",
        &format!("navigation/{menu}"),
        json!({"status":"private"}),
    )
    .await
    .expect(200);
    let body = site.visit(&route).await.expect(200).json()["content"]["rendered"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!body.contains("Destinations"));
    assert!(body.contains("field.example.test"));
    let preview = site
        .api(
            &admin,
            "POST",
            "block-renderer/core/home-link",
            json!({"attributes":{"label":"Start"}}),
        )
        .await
        .expect(200)
        .json();
    assert!(
        preview["rendered"]
            .as_str()
            .unwrap()
            .contains(&format!(r#"href="{BASE}/""#))
    );
}

#[tokio::test]
async fn policy_limits_and_removed_targets_fall_back_without_promoting_hidden_links() {
    let site = Site::new(true);
    let admin = site.admin().await;
    create(
        &site,
        &admin,
        "pages",
        json!({"title":"Automatic","status":"publish"}),
    )
    .await;
    create(
        &site,
        &admin,
        "pages",
        json!({"title":"Protected","status":"publish","password":"a-sufficiently-long-password"}),
    )
    .await;
    let safe = r#"<!-- wp:home-link {"label":"Start here"} /-->"#;
    let menu = create(
        &site,
        &admin,
        "navigation",
        json!({"title":"Limits","status":"publish","content":safe}),
    )
    .await;
    select(&site, &admin, menu, 200).await;
    let deep = format!(
        "{}{}{}",
        r#"<!-- wp:navigation-submenu {"label":"Group"} -->"#.repeat(12),
        safe,
        "<!-- /wp:navigation-submenu -->".repeat(12)
    );
    for source in [
        safe.repeat(257), deep, format!("{safe}<p>Unexpected content</p>"),
        format!("{safe}<!-- wp:navigation {{\"ref\":{menu}}} /-->"),
        format!("{safe}{}", " ".repeat(128*1024)),
        r#"<!-- wp:navigation-link {"kind":"post-type","type":"post","id":1,"label":"Mismatch","url":"/stale/"} /-->"#.to_owned(),
        r#"<!-- wp:navigation-link {"kind":"post-type","type":"page","id":2,"url":"/stale/"} /-->"#.to_owned(),
        r#"<!-- wp:navigation-link {"kind":"taxonomy","type":"category","id":999,"url":"/stale/"} /-->"#.to_owned(),
        r#"<!-- wp:navigation-link {"kind":"custom","url":"//unreviewed.example.test/"} /-->"#.to_owned(),
        r#"<!-- wp:navigation-link {"kind":"custom","url":"https://name@host.example.test/"} /-->"#.to_owned(),
    ]{
        site.api(&admin,"POST",&format!("navigation/{menu}"),json!({"content":source})).await.expect(200);
        select(&site,&admin,menu,400).await;
        let html=header(&site).await;
        assert!(html.contains("Automatic"),"{html}");
        for hidden in ["Protected","Start here","Unexpected","<details>","Mismatch","/stale/","example.test"]{
            assert!(!html.contains(hidden),"{hidden} in {html}");
        }
    }
    site.api(
        &admin,
        "POST",
        &format!("navigation/{menu}"),
        json!({"content":"<!-- wp:page-list /-->" }),
    )
    .await
    .expect(200);
    select(&site, &admin, menu, 200).await;
    let html = header(&site).await;
    assert!(
        html.contains("Automatic")
            && html.contains("wp-block-page-list-item")
            && !html.contains("Protected")
    );
}

#[tokio::test]
async fn custom_taxonomy_and_archive_stop_resolving_when_registry_is_disabled() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let manifest = json!({"api_version":1,"id":"library","name":"Library","version":"1","post_types":{"book":"Books"},"taxonomies":{"genre":{"label":"Genres","types":["book"]}}});
    extensions::install(&site.db(), &serde_json::to_vec(&manifest).unwrap()).unwrap();
    site.api(
        &admin,
        "POST",
        "plugins/library",
        json!({"status":"active"}),
    )
    .await
    .expect(200);
    let genre = create(&site, &admin, "genre", json!({"name":"Letters"})).await;
    let book = create(
        &site,
        &admin,
        "book",
        json!({"title":"An author","status":"publish","genre":[genre]}),
    )
    .await;
    let source = format!(
        r#"<!-- wp:home-link /-->
        <!-- wp:navigation-submenu {{"kind":"post-type-archive","type":"book"}} -->
        <!-- wp:navigation-link {{"kind":"post-type","type":"book","id":{book}}} /-->
        <!-- wp:navigation-link {{"kind":"taxonomy","type":"genre","id":{genre}}} /-->
        <!-- /wp:navigation-submenu -->"#
    );
    let menu = create(
        &site,
        &admin,
        "navigation",
        json!({"title":"Header","status":"publish","content":source}),
    )
    .await;
    select(&site, &admin, menu, 200).await;
    let html = header(&site).await;
    for text in [
        "/book/",
        "/genre/letters/",
        "/book/an-author/",
        "Submenu: Books",
    ] {
        assert!(html.contains(text), "{html}");
    }
    site.api(
        &admin,
        "POST",
        "plugins/library",
        json!({"status":"inactive"}),
    )
    .await
    .expect(200);
    let html = header(&site).await;
    assert!(html.contains("Home") && !html.contains("Books") && !html.contains("/genre/"));
}
