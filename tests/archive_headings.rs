//! Archive context is supplied by a public request, not template attributes.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::path::Path;
use wordpress_rust::{
    db,
    theme_convert::{Options, analyze},
    themes::{self, Package},
};

async fn save(site: &Site, admin: &Client, key: &str, content: &str) {
    site.api(
        admin,
        "POST",
        &format!("templates/paper//{key}"),
        json!({"version":0,"content":content}),
    )
    .await
    .expect(200);
}

fn heading(body: &str) -> &str {
    let (_, tail) = body.split_once("class=\"wp-block-query-title\">").unwrap();
    tail.split_once("</h").unwrap().0
}

async fn tagged(site: &Site, a: &Client) {
    let tag=site.api(a,"POST","tags",json!({"name":"Trees & hills","slug":"trees","description":"A & B <strong>botanical</strong>"})).await.expect(201).json();
    site.api(
        a,
        "POST",
        "posts",
        json!({"title":"Woodland","status":"publish","tags":[tag["id"]]}),
    )
    .await
    .expect(201);
}

#[tokio::test]
async fn public_requests_pick_one_title_and_escape_term_data_for_pretty_and_query_aliases() {
    let mut site = Site::new(false);
    let a = site.admin().await;
    tagged(&site, &a).await;
    save(
        &site,
        &a,
        "archive",
        r#"<!-- wp:group --><main><!-- wp:query-title {"type":"archive","level":2} /-->
<!-- wp:term-description /--><!-- wp:query /--></main><!-- /wp:group -->"#,
    )
    .await;
    save(&site,&a,"category",r#"<!-- wp:query-title {"type":"archive","showPrefix":false,"level":3} /--><!-- wp:query /-->"#).await;
    site.reset_server();
    for (path, expected) in [
        ("/tag/trees/", "Tag: <span>Trees &amp; hills</span>"),
        ("/?tag=trees", "Tag: <span>Trees &amp; hills</span>"),
        ("/category/uncategorized/", "Uncategorized"),
        ("/?cat=1", "Uncategorized"),
        ("/2025/10/", "Month: <span>2025/10</span>"),
        ("/?m=202510", "Month: <span>2025/10</span>"),
        ("/?post_format=aside", "Format: <span>aside</span>"),
    ] {
        let body = site.visit(path).await.expect(200).text();
        assert_eq!(body.matches("wp-block-query-title").count(), 1, "{path}");
        assert_eq!(heading(&body), expected, "{path}");
        assert!(!body.contains("<header class=\"intro\">"));
        if path.contains("trees") {
            assert!(body.contains("<h2 class=\"wp-block-query-title\">"));
            assert!(body.contains("wp-block-term-description"));
            assert!(body.contains("A &amp; B &lt;strong&gt;botanical&lt;/strong&gt;"));
            assert!(body.contains("Woodland"));
        } else {
            assert!(!body.contains("wp-block-term-description"));
        }
    }
    let author = site.visit("/author/admin/").await.expect(200).text();
    assert!(heading(&author).starts_with("Author: <span>"));
    assert!(!author.contains("botanical"));
}

#[tokio::test]
async fn search_term_visibility_typed_queries_and_nonmatching_layouts() {
    let site = Site::new(false);
    let a = site.admin().await;
    save(
        &site,
        &a,
        "index",
        "<main>{{archiveTitle}}{{searchTitle:4}}{{archiveDescription}}{{content}}</main>",
    )
    .await;
    for route in ["/?s=A%26B", "/?post_type=post&s=A%26B"] {
        let body = site.visit(route).await.expect(200).text();
        assert_eq!(heading(&body), "Search results for: “A&amp;B”");
        assert!(body.contains("<h4 class=\"wp-block-query-title\">"));
        assert!(!body.contains("wp-block-term-description"));
    }
    for route in ["/", "/?p=1"] {
        let body = site.visit(route).await.expect(200).text();
        assert!(!body.contains("wp-block-query-title"));
        assert_eq!(body.contains("<header class=\"intro\">"), route == "/");
    }
    save(
        &site,
        &a,
        "search",
        r#"<!-- wp:query-title {"type":"search","showSearchTerm":false} /--><!-- wp:query /-->"#,
    )
    .await;
    let body = site.visit("/?s=needle").await.expect(200).text();
    assert_eq!(heading(&body), "Search results");
    assert!(!body.contains("<header class=\"intro\">"));
    db::set(&site.db(), "WPLANG", "ja").unwrap();
    assert_eq!(
        heading(&site.visit("/?s=needle").await.expect(200).text()),
        "検索結果"
    );
    save(&site, &a, "tag", "<main>{{searchTitle}}{{content}}</main>").await;
    tagged(&site, &a).await;
    let wrong = site.visit("/tag/trees/").await.expect(200).text();
    assert!(!wrong.contains("wp-block-query-title"));
    assert!(wrong.contains("<header class=\"intro\"><h1>Trees &amp; hills</h1>"));
}

#[tokio::test]
async fn unsupported_or_ambiguous_titles_do_not_silently_change_the_template() {
    let site = Site::new(true);
    let a = site.admin().await;
    let archive = "templates/paper//archive";
    for invalid in [
        "{{archiveTitle}}{{archiveName:2}}{{content}}",
        "{{searchHeading:05}}{{content}}",
        "{{searchTitle:7}}{{content}}",
        "{{archiveDescription}}{{archiveDescription}}{{content}}",
        r#"<!-- wp:query-title {"type":"archive","level":0} /--><!-- wp:query /-->"#,
        r#"<!-- wp:query-title {"type":"search","showSearchTerm":"no"} /--><!-- wp:query /-->"#,
        r#"<!-- wp:query-title /--><!-- wp:query /-->"#,
        r#"<!-- wp:query-title {"type":"post-type"} /--><!-- wp:query /-->"#,
    ] {
        site.api(&a, "POST", archive, json!({"version":0,"content":invalid}))
            .await
            .expect(400);
    }
    site.api(
        &a,
        "POST",
        "template-parts/paper//header",
        json!({"version":0,"content":"{{archiveTitle}}"}),
    )
    .await
    .expect(400);
    assert_eq!(
        site.api(&a, "GET", archive, Value::Null)
            .await
            .expect(200)
            .json()["version"],
        0
    );
}

#[tokio::test]
async fn bundled_archive_templates_convert_to_activatable_contextual_headings() {
    let site = Site::new(false);
    let a = site.admin().await;
    tagged(&site, &a).await;
    for slug in [
        "twentytwentytwo",
        "twentytwentythree",
        "twentytwentyfour",
        "twentytwentyfive",
    ] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("wp-content/themes")
            .join(slug);
        let converted = analyze(&root, &Options::default()).unwrap();
        let data: Value = serde_json::from_str(&converted.package).unwrap();
        let layout = data["templates"]["archive"].as_str().unwrap_or_default();
        assert!(layout.contains("{{archiveTitle}}"), "{slug}: {layout}");
        let package = Package::parse(&converted.package).unwrap();
        package.install(&site.db(), false).unwrap();
        themes::activate(&site.db(), &package.slug).unwrap();
        let body = site.visit("/tag/trees/").await.expect(200).text();
        assert_eq!(heading(&body), "Tag: <span>Trees &amp; hills</span>");
        assert!(body.contains("Woodland"));
        if slug == "twentytwentyfive" {
            assert!(body.contains("wp-block-term-description"));
        }
        if data["templates"]["search"]
            .as_str()
            .is_some_and(|v| v.contains("{{searchTitle}}"))
        {
            let search = site.visit("/?s=Woodland").await.expect(200).text();
            assert_eq!(heading(&search), "Search results for: “Woodland”");
        }
    }
}
