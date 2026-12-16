mod common;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{Client, Reply, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, db, themes::Package};

const PATH: &str = "/wp-json/wp-block-editor/v1/export";
const HOME: &str = "templates/paper//front-page";

async fn download(site: &Site, user: &Client) -> Reply {
    site.request(user, "GET", PATH, &[], vec![]).await
}
fn entry<'a>(reply: &'a Reply, slug: &str, name: &str) -> &'a str {
    let mut b = reply.bytes.as_slice();
    let path = format!("wpr-{slug}/{name}");
    while b.starts_with(b"PK\x03\x04") {
        let len = u32::from_le_bytes(b[18..22].try_into().unwrap()) as usize;
        let n = u16::from_le_bytes(b[26..28].try_into().unwrap()) as usize;
        let extra = u16::from_le_bytes(b[28..30].try_into().unwrap()) as usize;
        let offset = 30 + n + extra;
        if b[30..30 + n] == *path.as_bytes() {
            return std::str::from_utf8(&b[offset..offset + len]).unwrap();
        }
        b = &b[offset + len..];
    }
    panic!("Missing {path}")
}

#[tokio::test]
async fn discovery_permissions_binary_headers_and_revocation() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let password = auth::random();
    site.api(&admin,"POST","users",json!({"username":"edward","email":"edward@example.test","roles":["editor"],"password":password})).await.expect(201);
    let editor = site.login("edward", &password).await;
    for (user, status) in [(&guest, 401), (&editor, 403)] {
        let r = download(&site, user).await;
        assert_eq!(
            r.expect(status).json()["code"],
            "rest_cannot_export_templates"
        );
        assert!(r.headers.get("content-disposition").is_none());
        let opts = site.request(user, "OPTIONS", PATH, &[], vec![]).await;
        assert!(opts.expect(200).headers.get("allow").is_none());
    }
    let opts = site.request(&admin, "OPTIONS", PATH, &[], vec![]).await;
    assert_eq!(opts.expect(200).headers["allow"], "GET");
    assert_eq!(opts.json()["wpr_content_type"], "application/zip");
    for index in ["/wp-json/", "/wp-json/wp-block-editor/v1"] {
        assert_eq!(
            site.visit(index).await.expect(200).json()["routes"]["/wp-block-editor/v1/export"],
            opts.json()
        );
    }
    let r = download(&site, &admin).await;
    r.expect(200);
    assert_eq!(r.headers["content-type"], "application/zip");
    assert_eq!(
        r.headers["content-disposition"],
        "attachment; filename=wpr-paper.zip"
    );
    assert_eq!(r.headers["content-length"], r.bytes.len().to_string());
    assert_eq!(r.headers["cache-control"], "private, no-store");
    assert_eq!(r.headers["x-content-type-options"], "nosniff");
    let head = site.request(&admin, "HEAD", PATH, &[], vec![]).await;
    assert!(head.expect(200).bytes.is_empty());
    assert_eq!(head.headers["content-length"], r.headers["content-length"]);
    for modifier in ["_fields=x", "_embed", "_jsonp=callback"] {
        site.request(&admin, "GET", &format!("{PATH}?{modifier}"), &[], vec![])
            .await
            .expect(400);
    }
    assert_eq!(
        site.request(&admin, "GET", &format!("{PATH}?_envelope"), &[], vec![])
            .await
            .expect(200)
            .json()["status"],
        400
    );
    site.request(&admin, "POST", PATH, &[], vec![])
        .await
        .expect(404);
    let keys = "users/me/application-passwords";
    let key = site
        .api(&admin, "POST", keys, json!({"name":"Block theme export"}))
        .await
        .expect(201)
        .json();
    let secret = key["password"].as_str().unwrap();
    let app = Client {
        basic: format!("Basic {}", STANDARD.encode(format!("admin:{secret}"))),
        ..Default::default()
    };
    assert_eq!(download(&site, &app).await.expect(200).bytes, r.bytes);
    site.api(
        &admin,
        "DELETE",
        &format!("{keys}/{}", key["uuid"].as_str().unwrap()),
        Value::Null,
    )
    .await
    .expect(200);
    download(&site, &app).await.expect(401);
}

#[tokio::test]
async fn only_live_selected_design_ships_without_private_work_or_history() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    for (version, body) in [
        (0, "<main>Earlier source {{content}}</main>"),
        (
            1,
            "{{header}}<main>記事一覧 [literal] {{queryRange}}{{content}}{{queryButtons:chevron-icons}}</main>{{footer}}",
        ),
    ] {
        site.api(
            &admin,
            "POST",
            HOME,
            json!({"version":version,"content":body}),
        )
        .await
        .expect(200);
    }
    site.api(&admin,"POST",&format!("{HOME}/autosaves"),json!({"content":"<main>Private working copy {{content}}</main>","version":2,"autosave_id":0})).await.expect(201);
    site.api(&admin,"POST","template-parts/paper//header",json!({"version":0,"content":"<header>Banner {{siteLogoImage}}{{siteTitle}}{{navigation}}</header>"})).await.expect(200);
    let style = site
        .api(&admin, "GET", "global-styles/themes/paper", Value::Null)
        .await
        .expect(200)
        .json();
    site.api(&admin,"POST",&format!("global-styles/{}",style["id"]),
        json!({"version":0,"styles":{"color":{"text":"#451798"}},"settings":{"layout":{"contentSize":"830px"}}})).await.expect(200);
    let r = download(&site, &admin).await;
    r.expect(200);
    let layout = entry(&r, "paper", "templates/front-page.html");
    assert!(layout.contains("記事一覧 &#91;literal&#93;"));
    assert!(layout.contains(r#"<!-- wp:query-total {"displayType":"range-display"} /-->"#));
    assert!(layout.contains(r#"{"paginationArrow":"chevron","showLabel":false}"#));
    assert!(!layout.contains("query-pagination-numbers"));
    assert!(entry(&r, "paper", "parts/header.html").contains("Banner <!-- wp:site-logo"));
    assert!(entry(&r, "paper", "templates/privacy-policy.html").contains("wp:post-content"));
    assert!(entry(&r, "paper", "templates/404.html").contains("wp:search"));
    let theme: Value = serde_json::from_str(entry(&r, "paper", "theme.json")).unwrap();
    assert_eq!(theme["version"], 3);
    assert_eq!(theme["styles"]["color"]["text"], "#451798");
    assert_eq!(theme["settings"]["layout"]["contentSize"], "830px");
    let report: Value = serde_json::from_str(entry(&r, "paper", "wpr-export.json")).unwrap();
    assert_eq!(report["roundTrip"], false);
    assert!(
        report["layout"]["movedIntoQuery"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "front:queryRange")
    );
    for hidden in [
        "Earlier source",
        "Private working copy",
        "admin@example.test",
        "[literal]",
        "{{content}}",
        &admin.nonce,
        &site.password,
    ] {
        assert!(!String::from_utf8_lossy(&r.bytes).contains(hidden));
    }
    site.reset_server();
    assert_eq!(download(&site, &admin).await.expect(200).bytes, r.bytes);
    site.api(&admin, "POST", "settings", json!({"theme":"midnight"}))
        .await
        .expect(200);
    let alternate = download(&site, &admin).await;
    assert!(!String::from_utf8_lossy(&alternate.expect(200).bytes).contains("記事一覧"));
    assert!(entry(&alternate, "midnight", "templates/front-page.html").contains("wp:query"));
    site.api(&admin, "POST", "settings", json!({"theme":"paper"}))
        .await
        .expect(200);
    assert_eq!(download(&site, &admin).await.expect(200).bytes, r.bytes);
}

#[tokio::test]
async fn custom_theme_attribution_and_selected_reading_mode_not_arbitrary_package_bytes() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let package = json!({
        "apiVersion":1,"slug":"sample","version":"1","author":"Test Studio","description":"Fixture",
        "name":"Example */ extra","notice":"Original license notice\n2026","hierarchy":"wordpress",
        "templates":{"index":"<main>{{content}}</main>","page":"<main>Static view {{pageTitle}} {{content}}</main>",
        "archive":"<section>{{archiveName:2}}{{archiveDescription}}{{content}}</section>"},
        "style":"/* native_css_marker */","script":"/* native_js_marker */"
    });
    Package::parse(&package.to_string())
        .unwrap()
        .install(&site.db(), false)
        .unwrap();
    site.api(&admin, "POST", "settings", json!({"theme":"sample"}))
        .await
        .expect(200);
    let r = download(&site, &admin).await;
    r.expect(200);
    assert!(entry(&r, "sample", "NOTICE.txt").contains("Original license notice\n2026"));
    assert!(entry(&r, "sample", "NOTICE.txt").contains("Test Studio"));
    assert!(!entry(&r, "sample", "style.css").contains("*/ extra"));
    assert!(
        entry(&r, "sample", "templates/category.html").contains(r#""showPrefix":false,"level":2"#)
    );
    assert!(entry(&r, "sample", "templates/front-page.html").contains("wp:query"));
    for hidden in ["native_css_marker", "native_js_marker"] {
        assert!(!String::from_utf8_lossy(&r.bytes).contains(hidden));
    }
    let page = site
        .api(
            &admin,
            "POST",
            "pages",
            json!({"status":"publish","title":"Example front"}),
        )
        .await
        .expect(201)
        .json();
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"show_on_front":"page","page_on_front":page["id"]}),
    )
    .await
    .expect(200);
    let static_page = download(&site, &admin).await;
    let layout = entry(
        static_page.expect(200),
        "sample",
        "templates/front-page.html",
    );
    assert!(layout.contains("Static view"));
    assert!(layout.contains("wp:post-content"));
    assert_eq!(layout.matches("wp:post-title").count(), 1);
    assert!(!layout.contains("wp:query"));
}

#[tokio::test]
async fn invalid_live_sources_fail_as_a_whole_instead_of_exporting_defaults() {
    let site = Site::new(true);
    let admin = site.admin().await;
    for (key, value, original) in [
        ("stylesheet", "missing", "paper"),
        (
            "wpr_design:paper:front-page",
            r#"{"version":1,"author":1,"modified":"","raw":"no slot"}"#,
            "",
        ),
        (
            "wpr_design:paper:global-styles",
            r#"{"version":1,"author":1,"modified":"","raw":"{\"css\":\"bad\"}"}"#,
            "",
        ),
        ("wpr_design:paper:footer", "not-json", ""),
    ] {
        db::set(&site.db(), key, value).unwrap();
        let result = download(&site, &admin).await;
        result.expect(409);
        assert!(result.headers.get("content-disposition").is_none());
        db::set(&site.db(), key, original).unwrap();
    }
    download(&site, &admin).await.expect(200);
}
