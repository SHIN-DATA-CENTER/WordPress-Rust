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
                    html.contains(&format!("data-post-template=\"{key}\"")),
                    "{} {key}",
                    r.slug
                );
                if let Some(body) = item.get("body") {
                    assert!(!html.contains("Selected article body"), "{} {key}", r.slug);
                    assert_eq!(kind, "page");
                    assert_eq!(
                        choices.iter().find(|t| t["name"] == key).unwrap()["generated"],
                        true
                    );
                    match body["type"].as_str().unwrap() {
                        "recentPosts" => {
                            assert_eq!(body["count"], 3);
                            assert!(
                                html.contains("wpr-recent-posts") && html.contains("Test article")
                            );
                        }
                        "contributors" => assert!(
                            html.contains("class=\"contributors\"")
                                && html.contains("/author/admin/")
                        ),
                        "missingPage" => {
                            assert!(
                                html.contains("Page not found") && html.contains("Return home")
                            );
                            s.visit("/really-missing/").await.expect(404);
                        }
                        other => panic!("unexpected generated page: {other}"),
                    }
                } else {
                    assert!(html.contains("Selected article body"), "{} {key}", r.slug);
                }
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
    assert_eq!((templates, omitted), (24, 0));
    assert_eq!(combinations, 28);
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

#[tokio::test]
async fn generated_pages_preserve_source_obey_unlock_and_do_not_publish_hidden_posts() {
    let s = Site::new(true);
    let a = s.admin().await;
    let result = analyze(&shipped().join("twentytwentythree"), &Options::default()).unwrap();
    install(&s, &result.package);
    let page = publish(&s, &a, "pages", "Journal").await;
    let path = format!("pages/{page}");
    for name in ["Old", "Design", "Projects", "Notes"] {
        publish(&s, &a, "posts", name).await;
    }
    s.api(
        &a,
        "POST",
        "posts",
        json!({"status":"publish","title":"Protected sample","password":"other-password"}),
    )
    .await
    .expect(201);
    s.api(
        &a,
        "POST",
        "posts",
        json!({"status":"draft","title":"Draft sample"}),
    )
    .await
    .expect(201);
    let item = s
        .api(&a, "POST", &path, json!({"template":"blog-alternative"}))
        .await
        .expect(200)
        .json();
    assert_eq!(item["content"]["raw"], "Selected article body");
    let html = s.visit("/journal/").await.expect(200).text();
    assert!(html.contains("wpr-recent-posts"));
    for title in ["Design", "Projects", "Notes"] {
        assert!(html.contains(&format!(">{title}</a>")));
    }
    for hidden in [
        ">Old</a>",
        "Protected sample",
        "Draft sample",
        "Selected article body",
    ] {
        assert!(!html.contains(hidden));
    }
    assert!(html.find(">Notes</a>") < html.find(">Design</a>"));
    s.api(&a, "POST", &path, json!({"password":"test-local-password"}))
        .await
        .expect(200);
    let hidden = s.visit("/journal/").await.expect(200).text();
    assert!(!hidden.contains("wpr-recent-posts") && !hidden.contains("Selected article body"));
    s.api(&a, "POST", &path, json!({"password":"","template":"404"}))
        .await
        .expect(200);
    let display = s.visit("/journal/").await.expect(200).text();
    assert!(display.contains("Page not found"));
    assert_eq!(display.matches("role=\"search\"").count(), 1);
    s.visit("/unregistered/").await.expect(404);
    s.api(&a, "POST", &path, json!({"template":"default"}))
        .await
        .expect(200);
    assert!(
        s.visit("/journal/")
            .await
            .expect(200)
            .text()
            .contains("Selected article body")
    );
}

#[test]
fn generated_templates_reject_unknown_data_and_ambiguous_queries() {
    let result = analyze(&shipped().join("twentytwentythree"), &Options::default()).unwrap();
    let mut spec: Value = serde_json::from_str(&result.package).unwrap();
    for bad in [
        json!({"type":"recentPosts","count":21}),
        json!({"type":"recentPosts","count":0}),
        json!({"type":"recentPosts","count":3,"status":"private"}),
        json!({"type":"dynamic"}),
        json!({"type":"contributors","source":"remote"}),
    ] {
        let mut invalid = spec.clone();
        let item = invalid["customTemplates"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|t| t["name"] == "blog-alternative")
            .unwrap();
        item["body"] = bad;
        assert!(Package::parse(&invalid.to_string()).is_err());
    }
    let item = spec["customTemplates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["name"] == "blog-alternative")
        .unwrap();
    item["postTypes"] = json!(["post"]);
    assert!(Package::parse(&spec.to_string()).is_err());

    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join("templates")).unwrap();
    fs::write(
        d.path().join("style.css"),
        "/*\nTheme Name: Review\nLicense: GPL-2.0-or-later\n*/",
    )
    .unwrap();
    fs::write(
        d.path().join("theme.json"),
        r#"{"version":3,"customTemplates":[{"name":"filtered","title":"Filtered"}]}"#,
    )
    .unwrap();
    fs::write(d.path().join("templates/index.html"), "<!-- wp:query /-->").unwrap();
    let source =
        fs::read_to_string(shipped().join("twentytwentythree/templates/blog-alternative.html"))
            .unwrap();
    for altered in [
        source.replace("\"inherit\":false", "\"inherit\":true"),
        source.replace("\"search\":\"\"", "\"search\":\"filter\""),
        source.replace("\"perPage\":3", "\"perPage\":21"),
        source.replace(
            "<!-- /wp:post-template -->",
            "<!-- wp:post-content /--><!-- /wp:post-template -->",
        ),
        format!("{source}<!-- wp:post-content /-->"),
    ] {
        assert_ne!(source, altered);
        fs::write(d.path().join("templates/filtered.html"), altered).unwrap();
        let converted = analyze(d.path(), &Options::default()).unwrap();
        assert!(!converted.report.custom_templates.contains_key("filtered"));
        assert!(
            converted
                .report
                .excluded_custom_templates
                .contains_key("filtered")
        );
    }
}
