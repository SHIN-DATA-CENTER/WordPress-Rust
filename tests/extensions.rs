mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::{path::Path, process::Command};
use wordpress_rust::{extensions, wxr};
const MANIFEST: &[u8] = include_bytes!("../docs/examples/library.json");
fn command(site: &Site, args: &[&str]) -> String {
    let r = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .args(args)
        .env("WP_SITE", "")
        .env("WP_ORIGIN", BASE)
        .env("WP_DATA_DIR", site.temp.path())
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    String::from_utf8(r.stdout).unwrap()
}
fn install(site: &Site) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/examples/library.json");
    command(site, &["plugin", "install", source.to_str().unwrap()]);
    assert!(command(site, &["plugin", "list"]).contains("inactive"));
    command(site, &["plugin", "activate", "library"]);
}

#[tokio::test]
async fn declarative_types_fields_taxonomy_and_visibility_are_persistent() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    site.api(&guest, "GET", "book", Value::Null)
        .await
        .expect(404);
    install(&site);
    site.reset_server();
    let admin_html = site
        .request(
            &admin,
            "GET",
            "/wp-admin/edit.php?post_type=book",
            &[],
            vec![],
        )
        .await
        .expect(200)
        .text();
    assert!(
        admin_html.contains("post_type=book")
            && admin_html.contains("taxonomy=genre")
            && admin_html.contains(">Plugins</a>")
    );
    let index = site.visit("/wp-json/").await.expect(200).json();
    for route in ["/wp/v2/genre", "/wp/v2/book"] {
        assert!(index["routes"][route]["methods"].is_array());
    }
    let types = site
        .api(&guest, "GET", "types/book", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(types["taxonomies"], json!(["genre"]));
    assert_eq!(types["archive"], format!("{BASE}/book/"));
    let taxes = site
        .api(&guest, "GET", "taxonomies?type=book", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(taxes.as_object().unwrap().len(), 1);
    assert_eq!(taxes["genre"]["types"], json!(["book"]));
    assert_eq!(
        taxes["genre"]["_links"]["wp:items"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/genre")
    );
    let opts = site
        .api(&guest, "OPTIONS", "search", Value::Null)
        .await
        .expect(200)
        .json();
    let kinds = opts["endpoints"][0]["args"]["subtype"]["items"]["enum"]
        .as_array()
        .unwrap();
    assert!(kinds.contains(&json!("book")) && kinds.contains(&json!("genre")));
    assert!(types["meta_fields"]["review_score"].is_null());
    assert_eq!(
        site.api(&admin, "GET", "types/book", Value::Null)
            .await
            .expect(200)
            .json()["meta_fields"]["review_score"]["type"],
        "number"
    );
    let category = site
        .api(&admin, "POST", "genre", json!({"name":"Science Fiction"}))
        .await
        .expect(201)
        .json();
    let genre = category["id"].as_i64().unwrap();
    let child = site
        .api(
            &admin,
            "POST",
            "genre",
            json!({"name":"Space","parent":genre}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(child["parent"], genre);
    let created=site.api(&admin,"POST","book",json!({"title":"A story","content":"Orbiting chapter","genre":[genre],"status":"publish","comment_status":"open","meta":{"isbn":"001-002","year":2026,"recommended":true,"review_score":4.75}})).await.expect(201).json();
    assert_eq!(created["meta"]["review_score"], 4.75);
    assert_eq!(created["type"], "book");
    assert_eq!(created["link"], format!("{BASE}/book/a-story/"));
    assert_eq!(created["genre"], json!([genre]));
    site.api(
        &admin,
        "POST",
        "book",
        json!({"title":"Not public","status":"private"}),
    )
    .await
    .expect(201);
    site.api(
        &admin,
        "POST",
        "book",
        json!({"title":"Other","status":"publish"}),
    )
    .await
    .expect(201);
    let public = site
        .api(&guest, "GET", "book/1?_embed=1", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(
        public["meta"],
        json!({"isbn":"001-002","year":2026,"recommended":true})
    );
    assert_eq!(public["_embedded"]["wp:term"][0][0]["id"], genre);
    assert_eq!(public["_links"]["wp:term"][0]["taxonomy"], "genre");
    for (route, id) in [
        (format!("book?genre={genre}"), 1),
        (
            format!("book?genre[terms][]={genre}&genre[include_children]=true&genre[operator]=OR"),
            1,
        ),
        (format!("book?genre_exclude={genre}"), 3),
        ("search?subtype=book&search=Orbiting".into(), 1),
    ] {
        let records = site
            .api(&guest, "GET", &route, Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(records.as_array().unwrap().len(), 1);
        assert_eq!(records[0]["id"], id);
    }
    for path in [
        "/book/",
        "/?post_type=book",
        "/book/feed/",
        "/book/feed/atom/",
        "/?post_type=book&feed=rss2",
        "/author/admin/",
        "/genre/science-fiction/",
        "/?s=Orbiting",
        "/wp-sitemap-posts-book-1.xml",
        "/sitemap.xml",
    ] {
        let html = site.visit(path).await.expect(200).text();
        assert!(html.contains("/book/a-story/"), "{path}");
        assert!(!html.contains("Not public") && !html.contains("4.75"));
    }
    let html = site.visit("/book/a-story/").await.expect(200).text();
    assert!(
        html.contains("<dd>001-002</dd>")
            && html.contains("Edition year")
            && html.contains("/genre/science-fiction/")
    );
    assert!(!html.contains("4.75"));
    site.api(
        &admin,
        "POST",
        "comments",
        json!({"post":1,"content":"Review"}),
    )
    .await
    .expect(201);
    site.api(&admin,"POST","posts",json!({"title":"List","status":"publish","meta":{"source":"Catalogue"},"content":r#"<!-- wp:query {"query":{"postType":"book"}} --><!-- wp:post-template --><!-- wp:post-title {"isLink":true} /--><!-- /wp:post-template --><!-- /wp:query -->"#})).await.expect(201);
    let list = site.visit("/list/").await.expect(200).text();
    assert!(list.contains("Catalogue") && list.contains("A story") && !list.contains("Not public"));
    for invalid in [
        json!({"year":"2026"}),
        json!({"hidden":"unexpected"}),
        json!({"recommended":1}),
        json!({"_private":"no"}),
    ] {
        site.api(
            &admin,
            "POST",
            "book/1",
            json!({"title":"Not saved","meta":invalid}),
        )
        .await
        .expect(400);
    }
    site.api(
        &admin,
        "POST",
        "book/1",
        json!({"slug":"revised","meta":{"isbn":null}}),
    )
    .await
    .expect(200);
    site.visit("/book/a-story/").await.expect(301);
    let updated = site.visit("/book/revised/").await.expect(200).text();
    assert!(updated.contains("A story") && !updated.contains("001-002"));
    let export = wxr::export(&site.db(), BASE).unwrap();
    let dest = Site::new(true);
    let before = wxr::import(&dest.db(), "http://localhost:8838", &export, None, true).unwrap();
    assert_eq!(before.unsupported_types_private, 3);
    install(&dest);
    let after = wxr::import(&dest.db(), "http://localhost:8838", &export, None, false).unwrap();
    assert_eq!(after.unsupported_types_private, 0);
    let imported = dest.visit("/book/revised/").await.expect(200).text();
    assert!(
        imported.contains("Edition year")
            && imported.contains("Science Fiction")
            && !imported.contains("4.75")
    );
    site.api(
        &admin,
        "POST",
        "plugins/library",
        json!({"status":"inactive"}),
    )
    .await
    .expect(200);
    for path in [
        "/wp-json/wp/v2/book/1",
        "/book/",
        "/book/revised/",
        "/?p=1",
        "/genre/science-fiction/",
        "/wp-admin/edit.php?post_type=book",
    ] {
        site.request(&admin, "GET", path, &[], vec![])
            .await
            .expect(404);
    }
    assert!(
        !site
            .visit("/list/")
            .await
            .expect(200)
            .text()
            .contains("Catalogue")
    );
    assert_eq!(
        site.visit("/wp-json/wp/v2/comments")
            .await
            .expect(200)
            .json(),
        json!([])
    );
    command(&site, &["plugin", "activate", "library"]);
    assert!(
        site.visit("/book/revised/")
            .await
            .expect(200)
            .text()
            .contains("Edition year")
    );
}

#[tokio::test]
async fn registry_is_closed_to_unreviewed_data_and_respects_roles() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let key = wordpress_rust::auth::random();
    site.api(&admin,"POST","users",json!({"username":"writer","email":"author@example.test","password":key,"roles":["author"]})).await.expect(201);
    let writer = site.login("writer", &key).await;
    for update in [
        json!({"api_version":2}),
        json!({"runtime":"php"}),
        json!({"post_types":{"posts":"Built-in"}}),
        json!({"taxonomies":{"title":{"label":"Title","types":["post"]}}}),
        json!({"fields":{"post":{"_hidden":{"type":"string","label":"Blocked"}}}}),
        json!({"fields":{"book":{"key":{"type":"string","label":"A","display":true}}}}),
    ] {
        let mut data: Value = serde_json::from_slice(MANIFEST).unwrap();
        data.as_object_mut()
            .unwrap()
            .extend(update.as_object().unwrap().clone());
        assert!(extensions::install(&site.db(), &serde_json::to_vec(&data).unwrap()).is_err());
    }
    extensions::install(&site.db(), MANIFEST).unwrap();
    assert!(extensions::install(&site.db(), MANIFEST).is_err());
    site.api(&writer, "GET", "plugins", Value::Null)
        .await
        .expect(403);
    site.api(
        &writer,
        "POST",
        "plugins/library",
        json!({"status":"active"}),
    )
    .await
    .expect(403);
    site.api(&admin, "GET", "book", Value::Null)
        .await
        .expect(404);
    site.api(
        &admin,
        "POST",
        "plugins/library",
        json!({"status":"active"}),
    )
    .await
    .expect(200);
    site.api(&writer, "POST", "book", json!({"title":"No"}))
        .await
        .expect(403);
    site.api(&writer, "POST", "genre", json!({"name":"No"}))
        .await
        .expect(403);
    site.request(
        &writer,
        "GET",
        "/wp-admin/post-new.php?post_type=book",
        &[],
        vec![],
    )
    .await
    .expect(403);
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"permalink_structure":"/book/%postname%/"}),
    )
    .await
    .expect(409);
    let normal=site.api(&writer,"POST","posts",json!({"title":"Book","status":"publish","meta":{"source":"From the shelf"},"password":"synthetic-working-password"})).await.expect(201).json();
    assert_eq!(normal["slug"], "book-2");
    assert_eq!(
        site.visit("/wp-json/wp/v2/posts/1")
            .await
            .expect(200)
            .json()["meta"],
        json!({})
    );
    assert!(
        !site
            .visit("/book-2/")
            .await
            .expect(200)
            .text()
            .contains("From the shelf")
    );
}

#[tokio::test]
async fn only_registered_public_scalar_fields_can_bind_to_block_text() {
    let site = Site::new(true);
    let admin = site.admin().await;
    install(&site);
    let body = r#"<!-- wp:heading {"level":3,"metadata":{"bindings":{"content":{"source":"core/post-meta","args":{"key":"year"}}}}} --><h3>Default year</h3><!-- /wp:heading -->
<!-- wp:paragraph {"metadata":{"bindings":{"content":{"source":"core/post-meta","args":{"key":"isbn"}}}}} --><p>Default ISBN</p><!-- /wp:paragraph -->
<!-- wp:paragraph {"metadata":{"bindings":{"content":{"source":"core/post-meta","args":{"key":"review_score"}}}}} --><p>Private fallback</p><!-- /wp:paragraph -->"#;
    let created=site.api(&admin,"POST","book",json!({"title":"Bound","status":"publish","content":body,"meta":{"isbn":"A <chapter> & [gallery]","year":2025,"review_score":1.237}})).await.expect(201).json();
    assert_eq!(created["content"]["raw"], body);
    let rendered = created["content"]["rendered"].as_str().unwrap();
    assert!(
        rendered.contains("<h3")
            && rendered.contains(">2025</h3>")
            && rendered.contains("Private fallback")
    );
    assert!(rendered.contains("A &lt;chapter&gt; &amp; [gallery]"));
    assert!(!rendered.contains("1.237"));
    site.api(&admin, "POST", "book/1", json!({"meta":{"year":2026}}))
        .await
        .expect(200);
    assert!(
        site.visit("/book/bound/")
            .await
            .expect(200)
            .text()
            .contains(">2026</h3>")
    );
    site.db()
        .execute(
            "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(1,'year','2027')",
            [],
        )
        .unwrap();
    let result = site.visit("/wp-json/wp/v2/book/1").await.expect(200).json();
    assert!(
        result["meta"]["year"].is_null()
            && result["content"]["rendered"]
                .as_str()
                .unwrap()
                .contains("Default year")
    );
    site.api(&admin, "POST", "book/1", json!({"meta":{"year":2028}}))
        .await
        .expect(409);
    site.api(
        &admin,
        "POST",
        "book/1",
        json!({"password":"protected-test-key"}),
    )
    .await
    .expect(200);
    let locked = site.visit("/wp-json/wp/v2/book/1").await.expect(200).json();
    assert_eq!(locked["meta"], json!({}));
    assert_eq!(locked["content"]["rendered"], "");
}

#[tokio::test]
async fn extension_rest_discovery_matches_active_public_fields_and_assigned_taxonomies() {
    let site = Site::new(true);
    install(&site);
    let guest = Client::default();
    let admin = site.admin().await;
    let route = "/wp/v2/book";
    let index = site
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    let info = &index["routes"][route];
    assert_eq!(info["methods"], json!(["GET", "POST"]));
    assert_eq!(info["schema"]["title"], "book");
    assert_eq!(
        info["schema"]["properties"]["genre"]["items"]["type"],
        "integer"
    );
    assert_eq!(
        info["schema"]["properties"]["meta"]["properties"]["year"]["type"],
        "integer"
    );
    let read = &info["endpoints"][0]["args"];
    for key in ["genre", "genre_exclude"] {
        assert_eq!(read[key]["type"], json!(["object", "array"]));
        let fields = &read[key]["oneOf"][1]["properties"];
        assert_eq!(fields["include_children"]["default"], false);
        assert_eq!(fields.get("operator").is_some(), key == "genre");
    }
    assert_eq!(info["endpoints"][1]["args"]["genre"]["type"], "array");
    assert_eq!(
        info["endpoints"][1]["args"]["meta"]["properties"]["isbn"]["type"],
        json!(["string", "null"])
    );
    assert_eq!(
        index["routes"]["/wp/v2/posts"]["schema"]["properties"]["meta"]["properties"]["source"]["type"],
        "string"
    );
    assert!(
        index["routes"]["/wp/v2/pages"]["schema"]["properties"]["meta"]
            .get("properties")
            .is_none()
    );
    assert!(!info.to_string().contains("review_score"));
    assert_eq!(info["endpoints"][1]["allow_batch"]["v1"], true);
    for (actor, allow) in [(&guest, "GET"), (&admin, "GET, POST")] {
        let options = site.api(actor, "OPTIONS", "book", Value::Null).await;
        assert_eq!(options.expect(200).json(), *info);
        assert_eq!(options.headers["allow"], allow);
    }
    let book = site
        .api(
            &admin,
            "POST",
            "book",
            json!({"title":"Shared","status":"publish","meta":{"isbn":"test","review_score":3.5}}),
        )
        .await
        .expect(201)
        .json();
    let item = format!("book/{}", book["id"]);
    assert_eq!(
        site.api(&guest, "OPTIONS", &item, Value::Null)
            .await
            .expect(200)
            .headers["allow"],
        "GET"
    );
    let edit = site.api(&admin, "OPTIONS", &item, Value::Null).await;
    assert_eq!(edit.headers["allow"], "GET, POST, PUT, PATCH, DELETE");
    assert_eq!(edit.json(), index["routes"][r"/wp/v2/book/(?P<id>[\d]+)"]);
    site.api(&admin, "PUT", "book", json!({"title":"Do not create"}))
        .await
        .expect(404);
    assert_eq!(
        site.api(&guest, "GET", "book", Value::Null)
            .await
            .expect(200)
            .json()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    command(&site, &["plugin", "deactivate", "library"]);
    let after = site
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    assert!(after["routes"].get(route).is_none());
    assert!(
        after["routes"]["/wp/v2/posts"]["schema"]["properties"]["meta"]
            .get("properties")
            .is_none()
    );
    site.api(&admin, "GET", &item, Value::Null)
        .await
        .expect(404);
}
