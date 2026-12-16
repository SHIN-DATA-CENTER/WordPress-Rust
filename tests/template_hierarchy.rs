mod common;

use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::themes::{self, Package};

fn package(slug: &str, views: &[&str], wordpress: bool) -> Value {
    let mut templates = json!({});
    for view in views {
        templates[*view] = json!(format!(
            "<main id=\"content\" class=\"view-{view}\">{{{{content}}}}</main>"
        ));
    }
    let mut raw = json!({
        "apiVersion":1,"slug":slug,"name":"Synthetic","author":"Example","version":"1",
        "description":"Test fixture","templates":templates,"style":"main { color: #123; }",
        "script":"export function mount() {}"
    });
    if wordpress {
        raw["hierarchy"] = json!("wordpress");
    }
    raw
}

fn install(s: &Site, slug: &str, views: &[&str], wordpress: bool) {
    let p = Package::parse(&package(slug, views, wordpress).to_string()).unwrap();
    let db = s.db();
    p.install(&db, false).unwrap();
    themes::activate(&db, slug).unwrap();
}

async fn expect(s: &Site, route: &str, selected: &str, context: &str) -> String {
    let body = s.visit(route).await.expect(200).text();
    assert!(
        body.contains(&format!("class=\"view-{selected}\"")),
        "{route} did not use {selected}"
    );
    assert!(
        body.contains(&format!("data-view=\"{context}\"")),
        "{route} did not expose {context}"
    );
    assert!(!body.contains("front-static"));
    body
}

async fn publish(s: &Site, a: &Client, route: &str, title: &str) -> i64 {
    s.api(
        a,
        "POST",
        route,
        json!({"title":title,"status":"publish","content":format!("body of {title}")}),
    )
    .await
    .expect(201)
    .json()["id"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn posts_index_and_static_front_page_are_distinct_across_permalink_forms() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let welcome = publish(&s, &a, "pages", "Welcome").await;
    let blog = publish(&s, &a, "pages", "Journal").await;
    publish(&s, &a, "posts", "January").await;
    publish(&s, &a, "posts", "February").await;
    install(
        &s,
        "fifteen",
        &["index", "front", "home", "archive", "single", "page"],
        true,
    );
    expect(&s, "/", "front", "front").await;
    expect(&s, "/journal/", "page", "page").await;
    s.api(&a,"POST","settings",json!({"show_on_front":"page","page_on_front":welcome,"page_for_posts":blog,"posts_per_page":1})).await.expect(200);
    s.reset_server();
    for path in [
        "/".into(),
        format!("/?page_id={welcome}"),
        "/?pagename=welcome".into(),
    ] {
        let body = expect(&s, &path, "front", "front").await;
        assert!(body.contains("body of Welcome"));
    }
    for path in [
        "/journal/".into(),
        format!("/?page_id={blog}"),
        "/?pagename=journal".into(),
    ] {
        let body = expect(&s, &path, "home", "home").await;
        assert!(!body.contains("body of Journal"));
        assert!(body.contains("February") || body.contains("January"));
        if path.starts_with("/?") {
            assert!(body.contains(&format!("paged=2&amp;page_id={blog}")));
        }
    }
    expect(&s, &format!("/?paged=2&page_id={blog}"), "home", "home").await;
    install(
        &s,
        "fallbacks",
        &["index", "archive", "single", "singular", "page"],
        true,
    );
    expect(&s, "/", "page", "front").await;
    expect(&s, "/journal/", "index", "home").await;
    install(
        &s,
        "plain",
        &["index", "archive", "single", "singular"],
        true,
    );
    expect(&s, "/", "singular", "front").await;
    expect(&s, "/january/", "single", "single").await;
    s.api(&a, "POST", "settings", json!({"show_on_front":"posts"}))
        .await
        .expect(200);
    install(
        &s,
        "onlyhome",
        &["index", "archive", "home", "singular"],
        true,
    );
    expect(&s, "/", "home", "front").await;
    expect(&s, "/february/", "singular", "single").await;
}

#[tokio::test]
async fn archive_routes_and_edits_use_the_most_specific_resolvable_layout() {
    let s = Site::new(false);
    let a = s.admin().await;
    let tag = s
        .api(&a, "POST", "tags", json!({"name":"Trees"}))
        .await
        .expect(201)
        .json();
    s.api(
        &a,
        "POST",
        "posts",
        json!({"status":"publish","title":"Another","tags":[tag["id"]]}),
    )
    .await
    .expect(201);
    install(
        &s,
        "archives",
        &[
            "index", "archive", "category", "tag", "taxonomy", "author", "date", "search",
        ],
        true,
    );
    for (path, name) in [
        ("/category/uncategorized/", "category"),
        ("/?cat=1", "category"),
        ("/tag/trees/", "tag"),
        ("/?tag=trees", "tag"),
        ("/author/admin/", "author"),
        ("/?author=1", "author"),
        ("/?s=trees", "search"),
        ("/2025/10/", "date"),
        ("/?post_format=aside", "taxonomy"),
    ] {
        expect(&s, path, name, name).await;
    }
    let save = |view: &str, label: &str| {
        s.api(&a,"POST", "templates",
        json!({"slug":view,"theme":"archives","content":format!("<main class=\"view-{label}\">{{{{content}}}}</main>"),"version":0}))
    };
    save("archive", "edited").await.expect(201);
    expect(&s, "/category/uncategorized/", "category", "category").await;
    save("category", "override").await.expect(201);
    expect(&s, "/category/uncategorized/", "override", "category").await;
    s.api(
        &a,
        "DELETE",
        "templates/archives//category?force=true&version=1",
        Value::Null,
    )
    .await
    .expect(200);
    expect(&s, "/category/uncategorized/", "category", "category").await;
    install(&s, "unspecific", &["index", "archive"], true);
    expect(&s, "/tag/trees/", "archive", "tag").await;
    expect(&s, "/?s=trees", "index", "search").await;
    expect(&s, "/", "index", "front").await;
}

#[tokio::test]
async fn original_v1_packages_retain_the_documented_view_fallbacks() {
    let s = Site::new(false);
    install(&s, "older", &["index", "archive", "single"], false);
    expect(&s, "/", "archive", "front").await;
    expect(&s, "/?s=test", "archive", "search").await;
    expect(&s, "/sample-page/", "single", "page").await;
    expect(&s, "/category/uncategorized/", "archive", "archive").await;
    let mut raw = package("wrong", &["index"], false);
    raw["hierarchy"] = json!("other");
    assert!(Package::parse(&raw.to_string()).is_err());
    let raw = package("wrong", &["index", "front-static"], true);
    assert!(Package::parse(&raw.to_string()).is_err());
}

#[tokio::test]
async fn policy_selection_follows_the_saved_page_not_a_slug_or_url_hint() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let id = publish(&s, &a, "pages", "Notice").await;
    let off = publish(&s, &a, "pages", "Privacy Policy").await;
    publish(&s, &a, "posts", "Public News").await;
    install(
        &s,
        "legal",
        &["index", "front", "home", "page", "privacyPolicy"],
        true,
    );
    expect(&s, "/notice/", "page", "page").await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"page_for_privacy_policy":id}),
    )
    .await
    .expect(200);
    s.reset_server();
    for path in [
        "/notice/".to_owned(),
        format!("/?page_id={id}"),
        "/?pagename=notice".to_owned(),
    ] {
        let html = expect(&s, &path, "privacyPolicy", "privacyPolicy").await;
        assert!(html.contains("body of Notice"));
    }
    expect(&s, "/privacy-policy/", "page", "page").await;
    s.api(&a,"POST","templates",json!({"slug":"privacy-policy","theme":"legal","content":"<main class=\"view-edited\">{{content}}</main>","version":0})).await.expect(201);
    expect(&s, "/notice/", "edited", "privacyPolicy").await;
    let page = s
        .api(&a, "GET", &format!("pages/{id}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    let body = json!({"post_type":"page","id":id,"version":page["version"],"title":"Review","content":"Preview this policy"});
    let preview = s
        .request(
            &a,
            "POST",
            "/wp-admin/post-preview.php",
            &[("content-type", "application/json")],
            serde_json::to_vec(&body).unwrap(),
        )
        .await
        .expect(200)
        .text();
    assert!(preview.contains("view-edited") && preview.contains("Preview this policy"));
    assert!(
        !s.visit("/notice/")
            .await
            .expect(200)
            .text()
            .contains("Preview this policy")
    );
    s.api(
        &a,
        "DELETE",
        "templates/legal//privacy-policy?force=true&version=1",
        Value::Null,
    )
    .await
    .expect(200);
    expect(&s, "/notice/", "privacyPolicy", "privacyPolicy").await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"show_on_front":"page","page_on_front":id,"page_for_posts":off}),
    )
    .await
    .expect(200);
    expect(&s, "/", "front", "front").await;
    install(
        &s,
        "no-front",
        &["index", "privacyPolicy", "page", "home"],
        true,
    );
    expect(&s, "/", "privacyPolicy", "front").await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"page_for_privacy_policy":off}),
    )
    .await
    .expect(200);
    expect(&s, "/", "page", "front").await;
    let news = expect(&s, "/privacy-policy/", "home", "home").await;
    assert!(!news.contains("body of Privacy Policy"));
    assert!(news.contains("Public News"));
}

#[tokio::test]
async fn a_prior_per_page_choice_survives_and_is_only_shadowed_by_the_specific_route() {
    let s = Site::new(true);
    let a = s.admin().await;
    let install_with_choice = |slug, views: &[&str]| {
        let mut raw = package(slug, views, true);
        raw["customTemplates"] = json!([{"name":"privacy-policy","title":"Old choice","postTypes":["page"],"layout":"<main class=\"view-custom\">{{content}}</main>"}]);
        let db = s.db();
        Package::parse(&raw.to_string())
            .unwrap()
            .install(&db, false)
            .unwrap();
        themes::activate(&db, slug).unwrap();
    };
    install_with_choice("compat", &["index", "page"]);
    let saved=s.api(&a,"POST","pages",json!({"title":"Terms","status":"publish","template":"privacy-policy","content":"Existing terms"})).await.expect(201).json();
    s.api(
        &a,
        "POST",
        "settings",
        json!({"page_for_privacy_policy":saved["id"]}),
    )
    .await
    .expect(200);
    expect(&s, "/terms/", "custom", "page").await;
    install_with_choice("priority", &["index", "page", "privacyPolicy"]);
    let result = expect(&s, "/terms/", "privacyPolicy", "privacyPolicy").await;
    assert!(!result.contains("data-post-template="));
    s.api(&a, "POST", "settings", json!({"page_for_privacy_policy":0}))
        .await
        .expect(200);
    let restored = expect(&s, "/terms/", "custom", "page").await;
    assert!(restored.contains("data-post-template=\"privacy-policy\""));
}
