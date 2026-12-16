mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{mysql, posts, terms, wxr};

#[tokio::test]
async fn writing_settings_discovery_and_independent_editor_defaults() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let anonymous = site
        .api(&Client::default(), "OPTIONS", "settings", Value::Null)
        .await;
    anonymous.expect(200);
    assert!(!anonymous.text().contains("admin@example.test"));
    assert!(!anonymous.headers.contains_key("allow"));
    let options = site.api(&admin, "OPTIONS", "settings", Value::Null).await;
    assert_eq!(options.headers["allow"], "GET, POST, PUT, PATCH");
    let schema = options.expect(200).json();
    let fields = schema["schema"]["properties"].as_object().unwrap();
    let initial = site
        .api(&admin, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    for key in initial.as_object().unwrap().keys() {
        assert!(fields.contains_key(key), "missing {key}")
    }
    assert_eq!(initial["default_post_format"], "0");
    assert_eq!(initial["use_smilies"], true);
    assert_eq!(fields["page_for_privacy_policy"]["type"], "integer");
    assert!(schema["endpoints"][1]["args"].get("url").is_none());
    let catalog = site
        .api(&admin, "GET", "?context=help", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(catalog["routes"]["/wp/v2/settings"], schema);
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"use_smilies":false,"default_post_format":"unknown"}),
    )
    .await
    .expect(400);
    assert_eq!(
        site.api(&admin, "GET", "settings", Value::Null)
            .await
            .json()["use_smilies"],
        true
    );
    let chosen = site
        .api(
            &admin,
            "POST",
            "settings?_fields=default_post_format,use_smilies",
            json!({"use_smilies":false,"default_post_format":"quote"}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(
        chosen,
        json!({"default_post_format":"quote","use_smilies":false})
    );
    let kind = site
        .api(&admin, "GET", "types/post", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(kind["wpr_default_post_format"], "quote");
    assert!(
        site.api(&Client::default(), "GET", "types/post", Value::Null)
            .await
            .expect(200)
            .json()
            .get("wpr_default_post_format")
            .is_none()
    );
    let ordinary = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"REST does not opt in"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(ordinary["format"], "standard");
}

#[tokio::test]
async fn format_changes_are_real_terms_and_export_canonical_relationships() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let row = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"status":"publish","title":"Photos","format":"image"}),
        )
        .await
        .expect(201)
        .json();
    let id = row["id"].as_i64().unwrap();
    let path = format!("posts/{id}");
    let terms_for = || terms::relationships(&site.db(), id, "post_format").unwrap();
    assert_eq!(terms_for().len(), 1);
    assert_eq!(
        terms::get(&site.db(), "post_format", terms_for()[0])
            .unwrap()
            .slug,
        "post-format-image"
    );
    site.api(&admin, "POST", &path, json!({"format":"aside"}))
        .await
        .expect(200);
    assert_eq!(terms_for().len(), 1);
    let export = || wxr::export(&site.db(), BASE).unwrap();
    let xml = export();
    assert_eq!(
        xml.matches("domain=\"post_format\" nicename=\"post-format-aside\"")
            .count(),
        1
    );
    assert!(!xml.contains("domain=\"post_format\" nicename=\"post-format-image\""));
    let imported = Site::new(true);
    wxr::import(&imported.db(), BASE, &xml, None, false).unwrap();
    assert_eq!(
        posts::get(&imported.db(), "post", id).unwrap().format,
        "aside"
    );
    // A legacy native database may have only the scalar, no taxonomy record.
    terms::assign(&site.db(), id, "post_format", &[]).unwrap();
    assert!(export().contains("domain=\"post_format\" nicename=\"post-format-aside\""));
    site.api(&admin, "POST", &path, json!({"format":"video"}))
        .await
        .expect(200);
    site.api(&admin, "POST", &path, json!({"format":"standard"}))
        .await
        .expect(200);
    assert!(terms_for().is_empty());
    assert!(!export().contains("domain=\"post_format\""));
}

#[tokio::test]
async fn smilies_are_a_display_filter_not_a_content_migration() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let source =
        r#"<!-- wp:paragraph --><p>Hello :) :mrgreen: <code>:-)</code></p><!-- /wp:paragraph -->"#;
    let post=site.api(&admin,"POST","posts",json!({"status":"publish","title":"Hello :)","content":source,"excerpt":"Short :D","comment_status":"open"})).await.expect(201).json();
    let id = post["id"].as_i64().unwrap();
    let path = format!("posts/{id}?context=edit");
    let url = post["link"].as_str().unwrap().strip_prefix(BASE).unwrap();
    assert_eq!(post["title"]["rendered"], "Hello :)");
    assert_eq!(post["content"]["raw"], source);
    assert!(
        post["excerpt"]["rendered"]
            .as_str()
            .unwrap()
            .contains("Short 😀")
    );
    let image = site.visit("/wp-includes/images/smilies/mrgreen.png").await;
    assert_eq!(
        image.expect(200).bytes.as_slice(),
        include_bytes!("../wp-includes/images/smilies/mrgreen.png")
    );
    assert_eq!(image.headers["content-type"], "image/png");
    let comment = site
        .api(
            &admin,
            "POST",
            "comments",
            json!({"post":id,"content":"Thanks ;)","status":"approved"}),
        )
        .await
        .expect(201)
        .json();
    assert!(
        comment["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("Thanks 😉")
    );
    let html = site.visit(url).await.expect(200).text();
    for expected in [
        "Hello 🙂",
        "class=\"wp-smiley\"",
        "<code>:-)</code>",
        "Thanks 😉",
    ] {
        assert!(html.contains(expected), "{expected}")
    }
    assert!(
        site.visit("/feed/")
            .await
            .expect(200)
            .text()
            .contains("Short 😀")
    );
    site.api(&admin, "POST", "settings", json!({"use_smilies":false}))
        .await
        .expect(200);
    let html = site.visit(url).await.expect(200).text();
    assert!(html.contains("Hello :) :mrgreen:") && html.contains("Thanks ;)"));
    assert!(!html.contains("wp-smiley"));
    let raw = site
        .api(&admin, "GET", &path, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(raw["content"]["raw"], source);
    assert_eq!(raw["version"], post["version"]);
    assert!(
        raw["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains(":mrgreen:")
    );
}

#[tokio::test]
async fn opted_in_sql_settings_keep_supported_writing_choices() {
    let s = Site::new(true);
    let mut sql = include_str!("fixtures/wordpress-7.2.sql").to_owned();
    sql.push_str("\nINSERT INTO lab_options(option_name,option_value) VALUES ('use_smilies','0'),('default_post_format','gallery');");
    mysql::import(
        &s.db(),
        BASE,
        &sql,
        &mysql::Options {
            prefix: Some("lab_"),
            settings: true,
            ..Default::default()
        },
    )
    .unwrap();
    let settings = s
        .api(&s.admin().await, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(settings["use_smilies"], false);
    assert_eq!(settings["default_post_format"], "gallery");
}
