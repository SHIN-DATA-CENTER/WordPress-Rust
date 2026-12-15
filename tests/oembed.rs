mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, data::Data, db};

const ENDPOINT: &str = "/wp-json/oembed/1.0/embed";
fn endpoint(url: &str) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("url", url)
        .finish();
    format!("{ENDPOINT}?{query}")
}
#[tokio::test]
async fn discovery_options_dimensions_and_both_representations_follow_core() {
    let s = Site::new(false);
    let root = s.visit("/wp-json/").await.expect(200).json();
    let namespace = s.visit("/wp-json/oembed/1.0/").await.expect(200).json();
    assert!(
        root["namespaces"]
            .as_array()
            .unwrap()
            .contains(&json!("oembed/1.0"))
    );
    assert_eq!(namespace["namespace"], "oembed/1.0");
    let route = &namespace["routes"]["/oembed/1.0/embed"];
    assert_eq!(root["routes"]["/oembed/1.0/embed"], *route);
    let options = s
        .request(&Client::default(), "OPTIONS", ENDPOINT, &[], vec![])
        .await;
    assert_eq!(options.expect(200).json(), *route);
    assert_eq!(options.headers["allow"], "GET");
    assert_eq!(route["endpoints"][0]["args"]["maxwidth"]["default"], 600);
    assert_eq!(route["endpoints"][0]["args"]["url"]["required"], true);
    s.visit(ENDPOINT).await.expect(400);
    let path = endpoint(&format!("{BASE}/hello-world/"));
    let front = s.visit("/hello-world/").await.expect(200).text();
    assert!(front.contains(&format!(
        r#"type="application/json+oembed" title="oEmbed (JSON)" href="{BASE}{path}""#
    )));
    assert!(front.contains(&format!(
        r#"type="text/xml+oembed" title="oEmbed (XML)" href="{BASE}{path}&amp;format=xml""#
    )));
    assert!(!s.visit("/").await.expect(200).text().contains("+oembed"));
    let item = s.visit(&path).await.expect(200).json();
    assert_eq!(item["version"], "1.0");
    assert_eq!(item["type"], "rich");
    assert_eq!(item["provider_name"], "Testing & Notes");
    assert_eq!(item["provider_url"], BASE);
    assert_eq!(item["author_url"], format!("{BASE}/author/admin/"));
    assert_eq!(item["title"], "Hello world!");
    let html = item["html"].as_str().unwrap();
    assert!(html.contains("Testing &amp; Notes") && html.contains("/hello-world/"));
    assert!(!html.contains("<iframe") && !html.contains("<script") && !html.contains("first post"));
    assert_eq!(item["width"], 600);
    assert_eq!(item["height"], 338);
    for (max, width, height) in [
        (0, 200, 200),
        (150, 200, 200),
        (-480, 480, 270),
        (513, 513, 289),
        (800, 600, 338),
    ] {
        let card = s
            .visit(&format!("{path}&maxwidth={max}&_fields=width,height"))
            .await
            .expect(200)
            .json();
        assert_eq!(card, json!({"width":width,"height":height}));
    }
    let xml = s.visit(&format!("{path}&format=xml")).await;
    assert_eq!(
        xml.expect(200).headers["content-type"],
        "text/xml; charset=utf-8"
    );
    let body = xml.text();
    assert!(body.contains("<provider_name>Testing &amp; Notes</provider_name>"));
    assert!(body.contains("<html>&lt;blockquote") && body.contains("<height>338</height>"));
    assert!(body.ends_with("</oembed>\n"));
    assert_eq!(
        s.visit(&format!("{path}&format=other"))
            .await
            .expect(200)
            .json(),
        item
    );
    let head = s
        .request(&Client::default(), "HEAD", &path, &[], vec![])
        .await;
    assert!(head.expect(200).bytes.is_empty());
    let plain = endpoint(&format!("{BASE}/?page_id=2")).replace(
        "/wp-json/oembed/1.0/embed?",
        "/?rest_route=/oembed/1.0/embed&",
    );
    assert_eq!(
        s.visit(&plain).await.expect(200).json()["title"],
        "Sample Page"
    );
    let channel = endpoint(&format!("{BASE}/?p=1"));
    assert_eq!(s.visit(&channel).await.expect(200).json(), item);
}
#[tokio::test]
async fn no_private_paths_external_resolution_or_preview_privileges() {
    let site = Site::new(false);
    let actor = site.admin().await;
    for (status, pwd) in [("draft", false), ("private", false), ("publish", true)] {
        let mut create = json!({"title":"Hidden marker","status":status,"content":"Body marker"});
        if pwd {
            create["password"] = json!(auth::random());
        }
        let p = site
            .api(&actor, "POST", "posts", create)
            .await
            .expect(201)
            .json();
        let request = endpoint(p["link"].as_str().unwrap());
        for as_user in [&actor, &Client::default()] {
            let denied = site.request(as_user, "GET", &request, &[], vec![]).await;
            assert_eq!(denied.expect(404).json()["code"], "oembed_invalid_url");
            assert!(!denied.text().contains("marker"));
        }
        if pwd {
            let path = p["link"].as_str().unwrap().strip_prefix(BASE).unwrap();
            assert!(
                !site
                    .visit(path)
                    .await
                    .expect(200)
                    .text()
                    .contains("+oembed")
            );
            assert!(
                !site
                    .request(&actor, "GET", path, &[], vec![])
                    .await
                    .expect(200)
                    .text()
                    .contains("+oembed")
            );
        }
    }
    for resource in [
        "https://example.test/hello-world/",
        "http://127.0.0.1:9999/hello-world/",
        "http://127.0.0.1:8787/?p=1&preview=1",
        "http://127.0.0.1:8787/feed/",
        "http://127.0.0.1:8787/wp-admin/",
        "/hello-world/",
        "http://127.0.0.1:8787/?page_id=1",
    ] {
        assert_eq!(
            site.visit(&endpoint(resource)).await.expect(404).json()["code"],
            "oembed_invalid_url"
        );
    }
    site.visit("/wp-json/oembed/1.0/proxy").await.expect(404);
}

#[tokio::test]
async fn local_blocks_and_classic_shortcodes_follow_public_records_without_recursion() {
    let s = Site::new(false);
    let actor = s.admin().await;
    let link = format!("{BASE}/sample-page/");
    let block = format!(
        r#"<!-- wp:embed {{"url":"{link}"}} --><figure class="wp-block-embed"><div>{link}</div><figcaption>See <em>our reference</em> &amp; notes</figcaption></figure><!-- /wp:embed -->"#
    );
    let body = format!(
        r#"{block}
[embed width="420"]{link}[/embed]
<code>[embed]{link}[/embed]</code>
[[embed]{link}[/embed]]
<!-- wp:embed {{"url":"https://example.test/"}} --><figure>External source</figure><!-- /wp:embed -->"#
    );
    s.db()
        .execute("UPDATE wp_posts SET post_content=? WHERE ID=1", [&body])
        .unwrap();
    s.db()
        .execute("UPDATE wp_posts SET post_content=? WHERE ID=2", [&block])
        .unwrap();
    let page = s.visit("/hello-world/").await.expect(200).text();
    assert_eq!(page.matches("wp-embedded-content").count(), 2);
    assert!(page.contains("<figcaption>See our reference &amp; notes</figcaption>"));
    assert!(page.contains("External source"));
    assert!(page.contains("<code>[embed]"));
    assert!(page.contains("is-provider-wordpress"));
    let card = s
        .api(
            &actor,
            "POST",
            "block-renderer/core/embed",
            json!({"attributes":{"url":link,"caption":"Details"}}),
        )
        .await
        .expect(200)
        .json();
    assert!(card["rendered"].as_str().unwrap().contains("Sample Page"));
    let nested = s.visit("/sample-page/").await.expect(200).text();
    assert_eq!(nested.matches("wp-embedded-content").count(), 1);
    let article = s
        .api(&actor, "GET", "posts/1?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(article["content"]["raw"], body);
    assert!(
        article["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("wp-embedded-content")
    );
    s.db()
        .execute("UPDATE wp_posts SET post_status='private' WHERE ID=2", [])
        .unwrap();
    let page = s.request(&actor, "GET", "/hello-world/", &[], vec![]).await;
    assert!(!page.expect(200).text().contains("wp-embedded-content"));
}

#[tokio::test]
async fn public_thumbnail_fields_disappear_together_when_the_file_becomes_private() {
    let s = Site::new(true);
    let a = s.admin().await;
    let mut bytes = std::io::Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(160, 220)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let headers = [
        ("content-type", "image/png"),
        ("content-disposition", "attachment; filename=embed.png"),
    ];
    let image = s
        .request(
            &a,
            "POST",
            "/wp-json/wp/v2/media",
            &headers,
            bytes.into_inner(),
        )
        .await
        .expect(201)
        .json();
    let article = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Gallery","status":"publish","featured_media":image["id"]}),
        )
        .await
        .expect(201)
        .json();
    let path = endpoint(article["link"].as_str().unwrap());
    let card = s.visit(&path).await.expect(200).json();
    assert_eq!(card["thumbnail_url"], image["source_url"]);
    assert_eq!(card["thumbnail_width"], 160);
    assert_eq!(card["thumbnail_height"], 220);
    s.db()
        .execute(
            "UPDATE wp_posts SET post_status='private' WHERE ID=?",
            [image["id"].as_i64().unwrap()],
        )
        .unwrap();
    let hidden = s
        .request(&a, "GET", &path, &[], vec![])
        .await
        .expect(200)
        .json();
    for field in ["thumbnail_url", "thumbnail_width", "thumbnail_height"] {
        assert!(hidden.get(field).is_none());
    }
}

#[tokio::test]
async fn subsite_paths_are_resolved_only_by_their_own_provider() {
    let site = Site::new(false);
    let mut d = Data::default();
    d.set("title", "Library");
    d.set("user", "manager");
    d.set("email", "manager@example.test");
    let base = format!("{BASE}/sites/books");
    db::install(
        &db::site_path(site.temp.path(), "books").unwrap(),
        &base,
        &d,
        &auth::random(),
    )
    .unwrap();
    let local = endpoint(&format!("{base}/hello-world/"));
    let main = endpoint(&format!("{BASE}/hello-world/"));
    let child = format!("/sites/books{local}");
    let item = site.visit(&child).await.expect(200).json();
    assert_eq!(item["provider_url"], base);
    assert_eq!(item["provider_name"], "Library");
    site.visit(&local).await.expect(404);
    site.visit(&format!("/sites/books{main}")).await.expect(404);
    assert_eq!(
        site.visit(&main).await.expect(200).json()["provider_url"],
        BASE
    );
    let html = site
        .visit("/sites/books/hello-world/")
        .await
        .expect(200)
        .text();
    assert!(html.contains(&format!("{BASE}{child}")));
}
