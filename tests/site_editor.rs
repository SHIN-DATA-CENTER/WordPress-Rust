mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::themes::Package;
const HOME: &str = "templates/paper//front-page";
const STYLE: &str = "global-styles/themes/paper";
const LAYOUT: &str = r#"<!-- wp:template-part {"slug":"header"} /-->
<!-- wp:group --><main class="columns" id="content">
<!-- wp:heading --><h2>From the desk</h2><!-- /wp:heading -->
<!-- wp:query /--></main><!-- /wp:group -->
<!-- wp:template-part {"slug":"footer"} /-->"#;
const HEADER: &str = r#"<!-- wp:group --><header class="mast"><!-- wp:site-title /--><span>My banner</span><!-- wp:navigation /--></header><!-- /wp:group -->"#;
#[tokio::test]
async fn site_editor_preview_revisions_reset_and_package_isolation() {
    let mut site = Site::new(false);
    let admin = site.admin().await;
    let guest = Client::default();
    site.api(&guest, "GET", "templates", Value::Null)
        .await
        .expect(401);
    site.api(&guest, "POST", HOME, json!({"content":LAYOUT}))
        .await
        .expect(401);
    let menu = site
        .request(&admin, "GET", "/wp-admin/site-editor.php", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(menu.contains("data-page=\"site_editor\"") && menu.contains(">Site editor</a>"));
    let views = site
        .api(&admin, "GET", "templates?per_page=100", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(views.as_array().unwrap().len(), 16);
    assert!(
        views
            .as_array()
            .unwrap()
            .iter()
            .any(|template| template["slug"] == "privacy-policy")
    );
    let original = site
        .api(&admin, "GET", HOME, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(original["id"], "paper//front-page");
    assert_eq!(original["source"], "theme");
    assert_eq!(original["version"], 0);
    assert!(
        original["content"]["raw"]
            .as_str()
            .unwrap()
            .contains("{{content}}")
    );
    let preview = site
        .api(
            &admin,
            "POST",
            &format!("{HOME}/preview"),
            json!({"content":LAYOUT}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(preview["saved"], false);
    assert!(
        preview["rendered"]
            .as_str()
            .unwrap()
            .contains("{{content}}")
    );
    assert!(!site.visit("/").await.text().contains("From the desk"));
    for bad in [
        "<main>No content slot</main>",
        "{{content}}{{content}}",
        "<!-- wp:unknown /--><!-- wp:post-content /-->",
        "<div id=\"{{siteTitle}}\">{{content}}</div>",
        "{{slot}}{{content}}",
    ] {
        site.api(&admin, "POST", HOME, json!({"content":bad}))
            .await
            .expect(400);
    }
    site.api(
        &admin,
        "POST",
        "template-parts/paper//header",
        json!({"content":"{{content}}"}),
    )
    .await
    .expect(400);
    site.api(
        &admin,
        "POST",
        "template-parts",
        json!({"slug":"header","content":{"raw":HEADER}}),
    )
    .await
    .expect(201);
    let saved = site
        .api(&admin, "POST", HOME, json!({"content":LAYOUT,"version":0}))
        .await
        .expect(200)
        .json();
    assert_eq!(saved["source"], "custom");
    assert_eq!(saved["content"]["raw"], LAYOUT);
    assert_eq!(saved["version"], 1);
    site.reset_server();
    let page = site.visit("/").await.expect(200).text();
    for word in [
        "My banner",
        "From the desk",
        "Hello world!",
        "Testing &amp; Notes",
    ] {
        assert!(page.contains(word), "{word}");
    }
    site.api(
        &admin,
        "POST",
        HOME,
        json!({"version":0,"content":"{{content}}"}),
    )
    .await
    .expect(409);
    let second = "{{header}}<main>Second version {{content}}</main>{{footer}}";
    site.api(&admin, "POST", HOME, json!({"version":1,"content":second}))
        .await
        .expect(200);
    assert!(site.visit("/").await.text().contains("Second version"));
    let previous = site
        .api(&admin, "GET", &format!("{HOME}/revisions"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(previous[0]["content"]["raw"], LAYOUT);
    site.api(
        &admin,
        "POST",
        &format!("{HOME}/revisions/1/restore"),
        json!({"version":2}),
    )
    .await
    .expect(200);
    assert!(site.visit("/").await.text().contains("From the desk"));
    site.api(
        &admin,
        "POST",
        "templates/paper//404",
        json!({"content":"<main>Custom missing page {{content}}</main>"}),
    )
    .await
    .expect(200);
    assert!(
        site.visit("/not-here/")
            .await
            .expect(404)
            .text()
            .contains("Custom missing page")
    );
    assert_eq!(
        site.visit("/wp-json/wp/v2/not-here")
            .await
            .expect(404)
            .json()["data"]["status"],
        404
    );
    let package = Package::parse(include_str!("../themes/dist/fieldnotes.wpr.json")).unwrap();
    package.install(&site.db(), false).unwrap();
    site.api(&admin, "POST", "settings", json!({"theme":"fieldnotes"}))
        .await
        .expect(200);
    let other = site.visit("/").await.expect(200).text();
    assert!(other.contains("THE JOURNAL") && !other.contains("My banner"));
    site.api(&admin, "POST", HOME, json!({"content":"{{content}}"}))
        .await
        .expect(404);
    site.api(
        &admin,
        "POST",
        "templates/fieldnotes//front-page",
        json!({"content":second}),
    )
    .await
    .expect(200);
    let themed = site.visit("/").await.expect(200).text();
    assert!(themed.contains("Second version") && themed.contains("assets/theme-runtime.js"));
    site.api(&admin, "POST", "settings", json!({"theme":"paper"}))
        .await
        .expect(200);
    assert!(site.visit("/").await.text().contains("From the desk"));
    site.api(
        &admin,
        "DELETE",
        &format!("{HOME}?force=true&version=1"),
        Value::Null,
    )
    .await
    .expect(409);
    site.api(
        &admin,
        "DELETE",
        &format!("{HOME}?force=true&version=3"),
        Value::Null,
    )
    .await
    .expect(200);
    let base = site.visit("/").await.expect(200).text();
    assert!(base.contains("My banner") && !base.contains("From the desk"));
}

#[tokio::test]
async fn typed_global_styles_are_scoped_versioned_and_self_hosted() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let password = wordpress_rust::auth::random();
    site.api(&admin,"POST","users",json!({"username":"editor","email":"editor@example.test","password":password,"roles":["editor"]})).await.expect(201);
    let editor = site.login("editor", &password).await;
    site.request(&editor, "GET", "/wp-admin/site-editor.php", &[], vec![])
        .await
        .expect(403);
    for route in [STYLE, HOME, "template-parts"] {
        site.api(&editor, "GET", route, Value::Null)
            .await
            .expect(403);
    }
    let current = site
        .api(&admin, "GET", STYLE, Value::Null)
        .await
        .expect(200)
        .json();
    let route = format!("global-styles/{}", current["id"]);
    assert!(
        !site
            .visit("/")
            .await
            .expect(200)
            .text()
            .contains("site-style.css")
    );
    for bad in [
        json!({"styles":{"color":{"text":"blue"}}}),
        json!({"styles":{"css":"Not CSS input"}}),
        json!({"settings":{"layout":{"wideSize":"5px"}}}),
        json!({"settings":{"layout":{"wideSize":"800px","contentSize":"900px"}}}),
    ] {
        site.api(&admin, "POST", &route, bad).await.expect(400);
    }
    let v1 = json!({"styles":{"color":{"background":"#f0eacf","text":"#203443"},"elements":{"link":{"color":{"text":"#246abc"}}},"typography":{"fontSize":"18px"}},"settings":{"layout":{"contentSize":"710px","wideSize":"1240px"}},"version":0});
    site.api(&admin, "POST", &route, v1.clone())
        .await
        .expect(200);
    site.api(&admin, "POST", &route, v1).await.expect(409);
    site.reset_server();
    assert!(
        site.visit("/")
            .await
            .expect(200)
            .text()
            .contains("/assets/site-style.css")
    );
    let css = site.visit("/assets/site-style.css").await;
    assert!(
        css.expect(200).headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/css")
    );
    for token in ["#f0eacf", "#203443", "#246abc", "18px", "710px", "1240px"] {
        assert!(css.text().contains(token), "{token}");
    }
    site.api(
        &admin,
        "PATCH",
        &route,
        json!({"styles":{"color":{"background":null}},"version":1}),
    )
    .await
    .expect(200);
    let updated = site
        .visit("/assets/site-style.css")
        .await
        .expect(200)
        .text();
    assert!(!updated.contains("#f0eacf") && updated.contains("#203443"));
    site.api(&admin, "POST", "settings", json!({"theme":"midnight"}))
        .await
        .expect(200);
    site.api(&admin, "GET", &route, Value::Null)
        .await
        .expect(404);
    assert!(
        site.visit("/assets/site-style.css")
            .await
            .expect(200)
            .text()
            .is_empty()
    );
    site.api(&admin, "POST", "settings", json!({"theme":"paper"}))
        .await
        .expect(200);
    site.api(
        &admin,
        "POST",
        &format!("{route}/revisions/1/restore"),
        json!({"version":2}),
    )
    .await
    .expect(200);
    assert!(
        site.visit("/assets/site-style.css")
            .await
            .text()
            .contains("#f0eacf")
    );
    site.api(&admin, "POST", &route, json!({"version":3,"reset":true}))
        .await
        .expect(200);
    assert!(
        !site
            .visit("/")
            .await
            .expect(200)
            .text()
            .contains("site-style.css")
    );
}

#[tokio::test]
async fn offline_design_import_requires_review_before_overriding_layouts() {
    use common::BASE;
    use wordpress_rust::mysql::{self, Options};
    let site = Site::new(true);
    let admin = site.admin().await;
    let fixture = include_str!("fixtures/wordpress-7.2.sql");
    let mut dump = fixture.to_owned();
    for (id, kind, slug, status, password, raw) in [
        (70, "wp_template", "front-page", "publish", "", LAYOUT),
        (71, "wp_template_part", "header", "publish", "", HEADER),
        (
            72,
            "wp_global_styles",
            "wp-global-styles-ipsum",
            "publish",
            "",
            r##"{"version":3,"isGlobalStylesUserThemeJSON":true,"styles":{"color":{"text":"#233264"}}}"##,
        ),
        (73, "wp_template_part", "footer", "draft", "", HEADER),
        (
            74,
            "wp_template",
            "front-page",
            "publish",
            "test-key",
            LAYOUT,
        ),
        (
            75,
            "wp_template",
            "single",
            "publish",
            "",
            "<!-- wp:unsupported-element /-->",
        ),
        (
            76,
            "wp_global_styles",
            "wp-global-styles-unsupported",
            "publish",
            "",
            r#"{"version":3,"styles":{"spacing":{"margin":"large"}}}"#,
        ),
    ] {
        dump.push_str(&format!("\nINSERT INTO lab_posts (ID,post_author,post_date_gmt,post_content,post_title,post_status,post_password,post_name,post_modified_gmt,post_parent,guid,post_type,comment_status) VALUES ({id},22,'2026-11-20 07:00:00','{raw}','Design {id}','{status}','{password}','{slug}','2026-11-21 07:00:00',0,'https://old.example.test/?p={id}','{kind}','closed');\n"));
    }
    let opts = Options {
        prefix: Some("lab_"),
        ..Default::default()
    };
    let report = mysql::import(&site.db(), BASE, &dump, &opts).unwrap();
    assert_eq!(report.content.design_records_private, 7);
    let before = site.visit("/").await.expect(200).text();
    assert!(
        !before.contains("From the desk")
            && !before.contains("My banner")
            && !before.contains("site-style.css")
    );
    site.visit("/wp-json/wp/v2/site-design-imports")
        .await
        .expect(401);
    let imports = site
        .api(&admin, "GET", "site-design-imports", Value::Null)
        .await
        .expect(200)
        .json();
    let items = imports.as_array().unwrap();
    assert_eq!(items.len(), 7);
    assert_eq!(items.iter().filter(|v| v["compatible"] == true).count(), 3);
    for id in 70..=76 {
        site.visit(&format!("/?p={id}")).await.expect(404);
        let route = format!("site-design-imports/{id}");
        let row = site
            .api(&admin, "GET", &route, Value::Null)
            .await
            .expect(200)
            .json();
        if id > 72 {
            assert!(row["reason"].is_string() && row["preview"].is_null());
            site.api(&admin, "POST", &route, json!({}))
                .await
                .expect(400);
            continue;
        }
        assert!(row["preview"].is_string());
        let mut data = json!({"target_theme":"paper","target":row["target"],"version":0,"source_digest":"changed"});
        site.api(&admin, "POST", &route, data.clone())
            .await
            .expect(409);
        data["source_digest"] = row["source_digest"].clone();
        site.api(&admin, "POST", &route, data.clone())
            .await
            .expect(200);
        site.api(&admin, "POST", &route, data).await.expect(409);
    }
    let after = site.visit("/").await.expect(200).text();
    assert!(
        after.contains("From the desk")
            && after.contains("My banner")
            && after.contains("site-style.css")
    );
    assert!(
        site.visit("/assets/site-style.css")
            .await
            .expect(200)
            .text()
            .contains("#233264")
    );
    assert_eq!(site.db().query_row("SELECT COUNT(*) FROM wp_posts WHERE ID BETWEEN 70 AND 76 AND post_status='private'",[],|r|r.get::<_,i64>(0)).unwrap(),7);
}
