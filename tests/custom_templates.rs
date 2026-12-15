mod common;

use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use wordpress_rust::{
    theme_convert::{Options, analyze},
    themes::{self, Package},
    wxr,
};

fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("wp-content/themes")
}
fn install(s: &Site, raw: &str) {
    let p = Package::parse(raw).unwrap();
    let db = s.db();
    p.install(&db, false).unwrap();
    themes::activate(&db, &p.slug).unwrap();
}
async fn publish(s: &Site, a: &Client, path: &str, title: &str) -> i64 {
    s.api(
        a,
        "POST",
        path,
        json!({"title":title,"status":"publish","content":"Selected article body"}),
    )
    .await
    .expect(201)
    .json()["id"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn assigned_layouts_in_the_pinned_themes_are_selectable_only_with_their_declared_post_types()
{
    let mut s = Site::new(true);
    let a = s.admin().await;
    let page = publish(&s, &a, "pages", "Test page").await;
    let post = publish(&s, &a, "posts", "Test article").await;
    let mut dirs = fs::read_dir(shipped())
        .unwrap()
        .map(|p| p.unwrap().path())
        .filter(|p| p.join("style.css").is_file())
        .collect::<Vec<_>>();
    dirs.sort();
    assert_eq!(dirs.len(), 16);
    let (mut templates, mut combinations, mut omitted) = (0, 0, 0);
    for dir in dirs {
        let result = analyze(&dir, &Options::default()).unwrap();
        let r = &result.report;
        assert!(r.installable, "{}: {:?}", r.slug, r.fatal);
        println!(
            "assignments {}: {:?} excluded: {:?}",
            r.slug,
            r.custom_templates.keys().collect::<Vec<_>>(),
            r.excluded_custom_templates
        );
        if r.slug == "wp-ipsum" {
            assert!(r.custom_templates.contains_key("single-sidebar"));
            assert!(r.custom_templates.contains_key("page-no-title"));
            assert!(r.custom_templates.contains_key("page-sidebar"));
        }
        templates += r.custom_templates.len();
        omitted += r.excluded_custom_templates.len();
        install(&s, &result.package);
        s.reset_server();
        let spec = serde_json::from_str::<Value>(&result.package).unwrap();
        for (kind, endpoint, id, url) in [
            ("page", "pages", page, "/test-page/"),
            ("post", "posts", post, "/test-article/"),
        ] {
            let route = format!("types/{kind}");
            let info = s
                .api(&a, "GET", &route, Value::Null)
                .await
                .expect(200)
                .json();
            let choices = info["wpr_templates"].as_array().unwrap();
            assert!(!info["wpr_templates"].to_string().contains("{{content}}"));
            let entries = spec["customTemplates"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            for item in entries {
                let key = item["name"].as_str().unwrap();
                let offered = item["postTypes"].as_array().unwrap().contains(&json!(kind));
                assert_eq!(choices.iter().any(|v| v["name"] == key), offered);
                if !offered {
                    // Theme changes may leave this exact *old* inert value on the post.
                    let read = s
                        .api(
                            &a,
                            "GET",
                            &format!("{endpoint}/{id}?context=edit"),
                            Value::Null,
                        )
                        .await
                        .expect(200)
                        .json();
                    if read["template"] != key {
                        s.api(
                            &a,
                            "POST",
                            &format!("{endpoint}/{id}"),
                            json!({"template":key}),
                        )
                        .await
                        .expect(400);
                    }
                    assert!(
                        !s.visit(url)
                            .await
                            .expect(200)
                            .text()
                            .contains(&format!("data-post-template=\"{key}\""))
                    );
                    continue;
                }
                combinations += 1;
                s.api(
                    &a,
                    "POST",
                    &format!("{endpoint}/{id}"),
                    json!({"template":key}),
                )
                .await
                .expect(200);
                let html = s.visit(url).await.expect(200).text();
                assert!(
                    html.contains("Selected article body")
                        && html.contains(&format!("data-post-template=\"{key}\"")),
                    "{} {key}",
                    r.slug
                );
                assert_eq!(
                    html.contains(" data-hide-post-title"),
                    item["hideTitle"] == true
                );
                if r.slug == "wp-ipsum" && key == "page-no-title" {
                    assert_eq!(item["hideTitle"], true);
                }
                assert!(!html.contains("<?php"));
            }
        }
    }
    println!(
        "Applied {templates} registered layouts in {combinations} type/layout combinations; {omitted} unsupported registrations."
    );
    assert_eq!(templates + omitted, 24);
    assert!(templates >= 21 && combinations >= 25);
}

#[tokio::test]
async fn exported_selections_round_trip_and_remain_inert_until_a_matching_theme_is_active() {
    let s = Site::new(true);
    let a = s.admin().await;
    let fixture = analyze(&shipped().join("ipsum"), &Options::default()).unwrap();
    install(&s, &fixture.package);
    let post = publish(&s, &a, "pages", "River").await;
    let route = format!("pages/{post}");
    s.api(&a, "POST", &route, json!({"template":"single-sidebar"}))
        .await
        .expect(400);
    s.api(&a, "POST", &route, json!({"template":"missing"}))
        .await
        .expect(400);
    s.api(&a, "POST", &route, json!({"template":"page-no-title"}))
        .await
        .expect(200);
    let guest = s
        .api(&Client::default(), "GET", "types/page", Value::Null)
        .await
        .expect(200)
        .json();
    assert!(guest.get("wpr_templates").is_none());
    let xml = wxr::export(&s.db(), BASE).unwrap();
    assert!(xml.contains("_wp_page_template") && xml.contains("page-no-title"));
    let mut d = Site::new(true);
    wxr::import(&d.db(), BASE, &xml, None, false).unwrap();
    let b = d.admin().await;
    let read = d
        .api(&b, "GET", &route, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(read["template"], "page-no-title");
    assert!(
        !d.visit("/river/")
            .await
            .expect(200)
            .text()
            .contains("data-post-template=")
    );
    d.api(&b, "POST", &route, json!({"title":"Riverbank"}))
        .await
        .expect(200);
    install(&d, &fixture.package);
    d.reset_server();
    let rendered = d.visit("/river/").await.expect(200).text();
    assert!(
        rendered.contains("data-post-template=\"page-no-title\"") && rendered.contains("Riverbank")
    );
    d.api(
        &b,
        "POST",
        "settings",
        json!({"show_on_front":"page","page_on_front":post}),
    )
    .await
    .expect(200);
    assert!(
        d.visit("/")
            .await
            .expect(200)
            .text()
            .contains("data-post-template=")
    );
    let theme = fixture.report.slug;
    d.api(
        &b,
        "POST",
        &format!("templates/{theme}//front-page"),
        json!({"content":"<main>Front override {{content}}</main>"}),
    )
    .await
    .expect(200);
    let front = d.visit("/").await.expect(200).text();
    assert!(front.contains("Front override") && !front.contains("data-post-template="));
    d.api(&b, "POST", &route, json!({"template":"default"}))
        .await
        .expect(200);
    assert_eq!(
        d.api(&b, "GET", &route, Value::Null)
            .await
            .expect(200)
            .json()["template"],
        ""
    );
}

#[tokio::test]
async fn registration_and_layout_validation_are_required_for_classic_choices() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("style.css"),
        "/*\nTheme Name: Plain\nAuthor: Fixture\nLicense: GPL-2.0-or-later\n*/",
    )
    .unwrap();
    fs::write(dir.join("index.php"), "<?php the_content(); ?>").unwrap();
    fs::create_dir(dir.join("templates")).unwrap();
    fs::write(dir.join("templates/columns.php"),"<?php\n/**\n * Template Name: In columns\n * Template Post Type: post, page\n */\n?><div class=\"columns\"><?php the_content(); ?></div>").unwrap();
    fs::write(
        dir.join("templates/unknown.php"),
        "<?php\n/**\n * Template Name: Unavailable\n */\nrender_unknown(); ?>",
    )
    .unwrap();
    let built = analyze(dir, &Options::default()).unwrap();
    let key = "templates/columns.php";
    assert!(
        built
            .report
            .excluded_custom_templates
            .contains_key("templates/unknown.php")
    );
    assert_eq!(built.report.custom_templates[key], key);
    let s = Site::new(true);
    install(&s, &built.package);
    let a = s.admin().await;
    s.api(
        &a,
        "POST",
        "pages",
        json!({"template":key,"title":"Route","status":"publish","content":"In the page"}),
    )
    .await
    .expect(201);
    let page = s.visit("/route/").await.expect(200).text();
    assert!(
        page.contains("class=\"columns\"")
            && page.contains("In the page")
            && !page.contains("<?php")
    );
    let original = serde_json::from_str::<Value>(&built.package).unwrap();
    let mut duplicate = original.clone();
    duplicate["customTemplates"]
        .as_array_mut()
        .unwrap()
        .push(original["customTemplates"][0].clone());
    assert!(Package::parse(&duplicate.to_string()).is_err());
    for (field, value) in [
        ("name", json!("default")),
        ("name", json!("not a valid identifier")),
        ("postTypes", json!([])),
        ("postTypes", json!(["page", "page"])),
        ("layout", json!("No article slot")),
    ] {
        let mut invalid = original.clone();
        invalid["customTemplates"][0][field] = value;
        assert!(Package::parse(&invalid.to_string()).is_err());
    }
}

#[test]
fn child_layout_and_inherited_registration_are_resolved_independently() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("parent");
    let child = temp.path().join("child");
    for dir in [&parent, &child] {
        fs::create_dir_all(dir.join("templates")).unwrap();
    }
    fs::write(
        parent.join("style.css"),
        "/*\nTheme Name: Original\nLicense: GPL-2.0-or-later\n*/",
    )
    .unwrap();
    fs::write(
        child.join("style.css"),
        "/*\nTheme Name: Child\nTemplate: parent\nLicense: GPL-2.0-or-later\n*/",
    )
    .unwrap();
    fs::write(parent.join("templates/index.html"), "<!-- wp:query /-->").unwrap();
    fs::write(
        parent.join("templates/plain.html"),
        "<section>Parent<!-- wp:post-content /--></section>",
    )
    .unwrap();
    fs::write(
        parent.join("theme.json"),
        r#"{"version":3,"customTemplates":[{"name":"plain","title":"Plain"}]}"#,
    )
    .unwrap();
    fs::write(
        child.join("templates/plain.html"),
        "<section>Child<!-- wp:post-title /--><!-- wp:post-content /--></section>",
    )
    .unwrap();
    let options = Options {
        parent: Some(parent),
        ..Options::default()
    };
    let built = analyze(&child, &options).unwrap();
    assert!(built.report.installable, "{:?}", built.report.fatal);
    let spec: Value = serde_json::from_str(&built.package).unwrap();
    let choice = &spec["customTemplates"][0];
    assert_eq!(choice["postTypes"], json!(["page"]));
    assert!(choice["layout"].as_str().unwrap().contains("Child"));
    assert!(choice.get("hideTitle").is_none());
    fs::write(child.join("theme.json"),r#"{"version":3,"customTemplates":[{"name":"new","title":"New","postTypes":["post"]},{"name":"missing","title":"Absent"}]}"#).unwrap();
    fs::write(
        child.join("templates/new.html"),
        "<!-- wp:post-content /-->",
    )
    .unwrap();
    let updated = analyze(&child, &options).unwrap();
    assert!(updated.report.custom_templates.contains_key("new"));
    assert!(!updated.report.custom_templates.contains_key("plain"));
    assert!(
        updated
            .report
            .excluded_custom_templates
            .contains_key("missing")
    );
}
