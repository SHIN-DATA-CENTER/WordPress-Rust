mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::io::Cursor;
use wordpress_rust::{extensions, wxr};

fn register(site: &Site) {
    let mut fields = serde_json::Map::new();
    for key in [
        "label",
        "target",
        "url",
        "when",
        "alternative",
        "caption",
        "description",
        "image",
        "hidden",
    ] {
        fields.insert(key.into(),json!({"label":key,"type":if key=="image"{"integer"}else{"string"},"public":key!="hidden"}));
    }
    let manifest = json!({"api_version":1,"id":"booklinks","name":"Book links","version":"1.0.0","fields":{"post":fields}});
    extensions::install(&site.db(), manifest.to_string().as_bytes()).unwrap();
    extensions::command(&site.db(), &["activate".into(), "booklinks".into()]).unwrap();
}
async fn create(s: &Site, actor: &Client, route: &str, body: Value) -> Value {
    s.api(actor, "POST", route, body).await.expect(201).json()
}
fn embed(kind: &str, bindings: Value, fallback: &str) -> String {
    let attrs = json!({"metadata":{"bindings":bindings}});
    format!("<!-- wp:{kind} {attrs} -->{fallback}<!-- /wp:{kind} -->")
}
fn meta(key: &str) -> Value {
    json!({"source":"core/post-meta","args":{"key":key}})
}
fn field(name: &str) -> Value {
    json!({"source":"core/post-data","args":{"field":name}})
}
const BUTTON: &str = r#"<div class="wp-block-button"><a class="wp-block-button__link" href="/saved/?left=1&amp;right=2">Stored &amp; <strong>ready</strong></a></div>"#;
const IMAGE: &str = r#"<figure class="wp-block-image"><img src="/static/fallback.png" alt="Stored &amp; ready" title="Original"><figcaption>Saved &amp; here</figcaption></figure>"#;

async fn upload(s: &Site, a: &Client, width: u32, height: u32) -> Value {
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let file = format!(r#"attachment; filename="mark-{width}x{height}.png""#);
    s.request(
        a,
        "POST",
        "/wp-json/wp/v2/media",
        &[
            ("content-type", "image/png"),
            ("content-disposition", &file),
        ],
        bytes.into_inner(),
    )
    .await
    .expect(201)
    .json()
}

#[tokio::test]
async fn post_data_and_registered_meta_replace_only_supported_content_and_urls() {
    let s = Site::new(true);
    register(&s);
    let a = s.admin().await;
    let source = [
        embed(
            "button",
            json!({"text":meta("label"),"url":meta("url"),"linkTarget":meta("target")}),
            BUTTON,
        ),
        embed("button", json!({"text":meta("label")}), BUTTON),
        embed("button", json!({"url":field("link")}), BUTTON),
        embed(
            "paragraph",
            json!({"content":field("date")}),
            "<p>unavailable</p>",
        ),
        embed(
            "list-item",
            json!({"content":{"source":"core/post-data","args":{"key":"link"}}}),
            "<li>missing</li>",
        ),
        embed("button", json!({"text":meta("hidden")}), BUTTON),
    ]
    .join("\n");
    let data = json!({"title":"Catalog","status":"publish","date":"2025-01-02T05:06:07Z","content":source,
        "meta":{"url":"/library/?p=1&view=full","target":"_blank","label":"Details & [gallery]","hidden":"Private editorial text"}});
    let created = create(&s, &a, "posts", data).await;
    assert_eq!(created["content"]["raw"], source);
    let html = created["content"]["rendered"].as_str().unwrap();
    for value in [
        "Details &amp; [gallery]",
        "/library/?p=1&amp;view=full",
        "target=\"_blank\"",
        "/saved/?left=1&amp;right=2",
        "Stored &amp; ready",
        "2025-01-02T05:06:07+00:00",
        &format!("{BASE}/catalog/"),
    ] {
        assert!(html.contains(value), "{value}: {html}");
    }
    assert!(!html.contains("&amp;amp;") && !html.contains("Private editorial text"));
    s.api(
        &a,
        "POST",
        "posts/1",
        json!({"slug":"latest","meta":{"label":"Updated"}}),
    )
    .await
    .expect(200);
    let html = s.visit("/latest/").await.expect(200).text();
    assert!(html.contains("Updated") && html.contains(&format!("{BASE}/latest/")));
    let feed = s.visit("/feed/").await.expect(200).text();
    assert!(feed.contains("Updated") && !feed.contains("Private editorial text"));
}

#[tokio::test]
async fn image_id_requires_a_public_image_and_keeps_fallback_caption_and_escaped_alternatives() {
    let s = Site::new(true);
    register(&s);
    let a = s.admin().await;
    let image = upload(&s, &a, 60, 40).await;
    let url = image["source_url"]
        .as_str()
        .unwrap()
        .trim_start_matches(BASE);
    let source = [
        embed(
            "image",
            json!({"id":meta("image"),"title":meta("description"),"alt":meta("alternative")}),
            IMAGE,
        ),
        embed(
            "image",
            json!({"url":meta("url"),"caption":meta("caption")}),
            IMAGE,
        ),
    ]
    .join("\n");
    let data = json!({"title":"Poster","status":"publish","content":source,"meta":{"image":image["id"],"url":"/theme/cover.png","description":"Skyline","alternative":"Poster & sunlight","caption":"At <noon> [gallery]"}});
    let post = create(&s, &a, "posts", data).await;
    let view = post["content"]["rendered"].as_str().unwrap();
    for key in [
        url,
        "width=\"60\"",
        "height=\"40\"",
        "Poster &amp; sunlight",
        "Skyline",
        "/theme/cover.png",
        "Saved &amp; here",
        "Stored &amp; ready",
        "At &lt;noon&gt; [gallery]",
    ] {
        assert!(view.contains(key), "{key}: {view}");
    }
    // Simulate a private rehydrated attachment: a normal REST upload
    // cannot be switched to this import-only state from the public API.
    s.db()
        .execute(
            "UPDATE wp_posts SET post_status='private' WHERE ID=? AND post_type='attachment'",
            [image["id"].as_i64().unwrap()],
        )
        .unwrap();
    let html = s.visit("/poster/").await.expect(200).text();
    assert!(
        !html.contains(url)
            && !html.contains("Poster &amp; sunlight")
            && html.contains("/static/fallback.png")
    );
}

#[tokio::test]
async fn bound_dates_follow_site_format_and_same_time_modified_is_intentionally_empty() {
    let s = Site::new(true);
    register(&s);
    let a = s.admin().await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"timezone":"Asia/Tokyo","date_format":"Y-m-d H:i"}),
    )
    .await
    .expect(200);
    let body = [
        embed("post-date", json!({"datetime":meta("when")}), ""),
        embed("post-date", json!({"datetime":field("modified")}), ""),
        embed("post-date", json!({"datetime":field("date")}), ""),
    ]
    .join("");
    let post=create(&s,&a,"posts",json!({"title":"Time","date":"2025-02-01T09:00:00","status":"publish","content":body,"meta":{"when":"2025-02-01T16:00:00Z"}})).await;
    s.db()
        .execute(
            "UPDATE wp_posts SET post_modified=post_date WHERE ID=?",
            [post["id"].as_i64().unwrap()],
        )
        .unwrap();
    let rendered = s.visit("/wp-json/wp/v2/posts/1").await.expect(200).json();
    let html = rendered["content"]["rendered"].as_str().unwrap();
    assert!(
        html.contains("2025-02-02 01:00") && html.contains("2025-02-01 09:00"),
        "{html}"
    );
    assert_eq!(html.matches("wp-block-post-date").count(), 2);
    s.db()
        .execute(
            "UPDATE wp_posts SET post_modified='2025-02-02 00:15:00' WHERE ID=1",
            [],
        )
        .unwrap();
    let changed = s.visit("/time/").await.expect(200).text();
    assert!(changed.contains("2025-02-02 09:15"));
}

#[tokio::test]
async fn dynamic_navigation_follows_public_targets_and_remaps_imported_references() {
    let s = Site::new(true);
    let a = s.admin().await;
    let page = create(&s, &a, "pages", json!({"title":"Atlas","status":"publish"})).await;
    let tag = create(&s, &a, "tags", json!({"name":"Dawn"})).await;
    let item = |id: &Value, kind: &str, src: &str, label: &str| {
        let attrs = json!({"id":id,"type":kind,"label":label,"url":"/old-target/","metadata":{"bindings":{"url":{"source":src,"args":{"field":"link"}}}}});
        format!("<!-- wp:navigation-link {attrs} /-->")
    };
    let html = format!(
        "<!-- wp:navigation -->{}{}<!-- /wp:navigation -->",
        item(&page["id"], "page", "core/post-data", "Read Atlas"),
        item(&tag["id"], "tag", "core/term-data", "At Dawn")
    );
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Menu","status":"publish","tags":[tag["id"]],"content":html}),
    )
    .await;
    let body = s.visit("/menu/").await.expect(200).text();
    assert!(
        body.contains("/atlas/") && body.contains("/tag/dawn/") && !body.contains("old-target")
    );
    let xml = wxr::export(&s.db(), BASE).unwrap();
    let dest = Site::new(true);
    let admin = dest.admin().await;
    create(
        &dest,
        &admin,
        "pages",
        json!({"title":"Other","status":"publish"}),
    )
    .await;
    create(&dest, &admin, "tags", json!({"name":"Night"})).await;
    wxr::import(&dest.db(), "http://localhost:8838", &xml, None, false).unwrap();
    let page = dest.visit("/menu/").await.expect(200).text();
    // The site header can link to /other/ independently of the block.
    let imported = page
        .split_once("wp-block-navigation__container")
        .expect("menu")
        .1
        .split_once("</ul>")
        .unwrap()
        .0;
    for link in ["/atlas/", "/tag/dawn/"] {
        assert!(imported.contains(link), "{link}");
    }
    assert!(
        !imported.contains("/other/") && !imported.contains("/tag/night/"),
        "{imported}"
    );
    s.api(&a, "POST", "pages/1", json!({"status":"draft"}))
        .await
        .expect(200);
    let after = s.visit("/menu/").await.expect(200).text();
    assert!(
        !after.contains("Read Atlas")
            && !after.contains("/old-target/")
            && after.contains("At Dawn")
    );
}

#[tokio::test]
async fn imported_metadata_does_not_select_an_unrelated_same_numbered_local_image() {
    let s = Site::new(true);
    register(&s);
    let a = s.admin().await;
    let source = embed(
        "image",
        json!({"id":meta("image"),"alt":meta("alternative")}),
        IMAGE,
    );
    create(&s,&a,"posts",json!({"title":"Import","content":source,"status":"publish","meta":{"image":2,"alternative":"Not mapped"}})).await;
    let xml = wxr::export(&s.db(), BASE).unwrap();
    let dst = Site::new(true);
    register(&dst);
    let target = dst.admin().await;
    create(
        &dst,
        &target,
        "posts",
        json!({"title":"Existing","status":"publish"}),
    )
    .await;
    let two = upload(&dst, &target, 50, 30).await;
    assert_eq!(two["id"], 2);
    wxr::import(&dst.db(), "http://localhost:8838", &xml, None, false).unwrap();
    let view = dst.visit("/import/").await.expect(200).text();
    assert!(view.contains("/static/fallback.png"));
    assert!(
        !view.contains("Not mapped")
            && !view.contains(two["source_url"].as_str().unwrap().trim_start_matches(BASE))
    );
}

#[tokio::test]
async fn query_loop_bindings_use_each_row_context_not_the_page_or_another_post() {
    let s = Site::new(true);
    register(&s);
    let a = s.admin().await;
    for (title, label) in [("Field", "First route"), ("Hill", "Second route")] {
        create(
            &s,
            &a,
            "posts",
            json!({"title":title,"status":"publish","meta":{"label":label}}),
        )
        .await;
    }
    let button = embed(
        "button",
        json!({"text":meta("label"),"url":field("link")}),
        BUTTON,
    );
    let content = format!(
        "<!-- wp:query --><!-- wp:post-template -->{button}<!-- /wp:post-template --><!-- /wp:query -->"
    );
    create(
        &s,
        &a,
        "pages",
        json!({"title":"Shelf","status":"publish","content":content}),
    )
    .await;
    let page = s.visit("/shelf/").await.expect(200).text();
    for (path, title) in [("/field/", "First route"), ("/hill/", "Second route")] {
        assert!(
            page.split("<a ")
                .filter_map(|x| x.split_once('>'))
                .any(|(attr, value)| attr.contains(path) && value.starts_with(title)),
            "{path}: {title}"
        );
    }
}
