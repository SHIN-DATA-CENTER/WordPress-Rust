mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{extensions, wxr};

const LIBRARY: &[u8] = include_bytes!("../docs/examples/library.json");
const BOOK: &str = r#"<!-- wp:library/book-number {"label":"Shelf"} --><p>Stored fallback</p><!-- /wp:library/book-number -->"#;

async fn activate(s: &Site, a: &Client, active: bool) {
    let status = if active { "active" } else { "inactive" };
    let plugin = s
        .api(a, "POST", "plugins/library", json!({"status":status}))
        .await
        .expect(200)
        .json();
    assert_eq!(
        plugin["blocks"]["library/book-number"]["attributes"]["label"],
        "ISBN"
    );
    assert_eq!(plugin["status"], status);
}

async fn library(s: &Site) -> Client {
    let a = s.admin().await;
    extensions::install(&s.db(), LIBRARY).unwrap();
    activate(s, &a, true).await;
    a
}

async fn book(s: &Site, a: &Client, title: &str, isbn: &str, raw: &str) -> Value {
    s.api(
        a,
        "POST",
        "book",
        json!({
            "title":title,"status":"publish","content":raw,
            "meta":{"isbn":isbn,"review_score":74.81}
        }),
    )
    .await
    .expect(201)
    .json()
}

#[tokio::test]
async fn manifest_blocks_are_typed_authorized_and_render_using_the_bound_record() {
    let mut s = Site::new(true);
    let a = library(&s).await;
    let row = book(&s, &a, "Manual", "A & B", BOOK).await;
    let id = row["id"].as_i64().unwrap();
    let expected = r#"<div class="wp-block-library-book-number">Shelf: A &amp; B</div>"#;
    assert_eq!(row["content"]["raw"], BOOK);
    s.reset_server();
    let guest = Client::default();
    let public = s
        .api(&guest, "GET", &format!("book/{id}"), Value::Null)
        .await
        .expect(200)
        .json();
    assert!(
        public["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains(expected),
        "{public}"
    );
    assert!(!public.to_string().contains("74.81"));
    let html = s.visit("/book/manual/").await.expect(200).text();
    assert!(
        html.contains(expected) && !html.contains("74.81") && !html.contains("Stored fallback"),
        "{html}"
    );
    let name = "library/book-number";
    let preview = format!("block-renderer/{name}");
    for route in [
        "block-types/library",
        "block-types/library/book-number",
        &preview,
    ] {
        s.api(&guest, "GET", route, Value::Null).await.expect(401);
    }
    let types = s
        .api(&a, "GET", "block-types/library?_fields=name", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(types, json!([{"name":name},{"name":"library/source"}]));
    let all = s
        .api(&a, "GET", "block-types?_fields=name", Value::Null)
        .await
        .expect(200)
        .json();
    assert!(all.as_array().unwrap().contains(&json!({"name":name})));
    let ty = s
        .api(&a, "GET", "block-types/library/book-number", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(ty["wpr_post_type"], "book");
    assert_eq!(ty["is_dynamic"], true);
    assert_eq!(ty["attributes"]["label"]["type"], "string");
    assert_eq!(ty["attributes"]["label"]["default"], "ISBN");
    let editor = s
        .api(&a, "GET", "types/book", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(
        editor["wpr_blocks"],
        json!([{"name":name,"title":"Book number"}])
    );
    let public = s
        .api(&guest, "GET", "types/book", Value::Null)
        .await
        .expect(200)
        .json();
    assert!(public.get("wpr_blocks").is_none());
    let result = s
        .api(&a, "POST", &preview, json!({"post_id":id}))
        .await
        .expect(200)
        .json();
    assert!(
        result["rendered"]
            .as_str()
            .unwrap()
            .contains("ISBN: A &amp; B"),
        "{result}"
    );
    let result = s
        .api(
            &a,
            "GET",
            &format!("{preview}?post_id={id}&attributes%5Blabel%5D=Shelf"),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert!(
        result["rendered"].as_str().unwrap().contains(expected),
        "{result}"
    );
    for bad in [
        json!({}),
        json!({"post_id":id,"attributes":{"label":3}}),
        json!({"post_id":id,"attributes":{"other":"extra"}}),
    ] {
        s.api(&a, "POST", &preview, bad).await.expect(400);
    }
    s.api(
        &a,
        "POST",
        "block-renderer/library/source",
        json!({"post_id":id}),
    )
    .await
    .expect(400);
    let pwd = "Synthetic user for a test only";
    s.api(&a,"POST","users",json!({"username":"writer","email":"writer@example.test","roles":["contributor"],"password":pwd})).await.expect(201);
    let writer = s.login("writer", pwd).await;
    s.api(&writer, "POST", &preview, json!({"post_id":id}))
        .await
        .expect(403);
}

#[tokio::test]
async fn a_saved_fallback_survives_missing_data_deactivation_and_nested_markup() {
    let s = Site::new(true);
    let a = library(&s).await;
    let raw = concat!(
        "<!-- wp:library/source --><p>Archive fallback</p><!-- /wp:library/source -->",
        "<!-- wp:library/source --><!-- wp:paragraph --><p>Keep nested</p><!-- /wp:paragraph --><!-- /wp:library/source -->",
        "<!-- wp:library/source {\"unknown\":\"value\"} --><p>Unsupported attr</p><!-- /wp:library/source -->",
        "<!-- wp:library/book-number --><p>Different type</p><!-- /wp:library/book-number -->"
    );
    let row = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Read","status":"publish","content":raw}),
        )
        .await
        .expect(201)
        .json();
    let route = format!("posts/{}", row["id"]);
    let before = s.visit("/read/").await.expect(200).text();
    assert!(before.contains("Archive fallback") && !before.contains("wp-block-library-source"));
    let edit = s
        .api(
            &a,
            "POST",
            &route,
            json!({"meta":{"source":"Kyoto <news> & [reading_source]"}}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(edit["content"]["raw"], raw);
    for enabled in [true, false, true] {
        activate(&s, &a, enabled).await;
        let html = s.visit("/read/").await.expect(200).text();
        assert_eq!(
            html.matches("wp-block-library-source").count(),
            usize::from(enabled),
            "{html}"
        );
        assert_eq!(html.contains("Archive fallback"), !enabled);
        assert_eq!(
            html.contains("Read · Kyoto &lt;news&gt; &amp; [reading_source]"),
            enabled
        );
        assert!(
            html.contains("Unsupported attr")
                && html.contains("Keep nested")
                && html.contains("Different type")
        );
        s.api(&a, "GET", "block-types/library/source", Value::Null)
            .await
            .expect(if enabled { 200 } else { 404 });
        let saved = s
            .api(&a, "GET", &format!("{route}?context=edit"), Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(saved["content"]["raw"], raw);
    }
    s.api(&a, "POST", &route, json!({"password":"private notes"}))
        .await
        .expect(200);
    let protected = s
        .api(&Client::default(), "GET", &route, Value::Null)
        .await
        .expect(200)
        .text();
    assert!(!protected.contains("Kyoto") && !protected.contains("wp-block-library-source"));
}

#[tokio::test]
async fn wxr_preserves_dynamic_context_in_a_query_loop_without_exporting_extensions() {
    let s = Site::new(true);
    let a = library(&s).await;
    book(&s, &a, "Tales", "A2", BOOK).await;
    book(&s, &a, "Prose", "B3", BOOK).await;
    let list = r#"<!-- wp:query {"query":{"postType":"book"}} --><!-- wp:post-template --><!-- wp:library/book-number /--><!-- /wp:post-template --><!-- /wp:query -->"#;
    s.api(
        &a,
        "POST",
        "posts",
        json!({"title":"Catalogue","content":list,"status":"publish"}),
    )
    .await
    .expect(201);
    let export = wxr::export(&s.db(), BASE).unwrap();
    let dest = Site::new(true);
    let _other = library(&dest).await;
    wxr::import(&dest.db(), "http://localhost:8838", &export, None, false).unwrap();
    for site in [&s, &dest] {
        let html = site.visit("/catalogue/").await.expect(200).text();
        assert!(
            html.contains("ISBN: A2") && html.contains("ISBN: B3"),
            "{html}"
        );
        assert_eq!(html.matches("wp-block-library-book-number").count(), 2);
        assert!(
            site.visit("/book/tales/")
                .await
                .expect(200)
                .text()
                .contains("Shelf: A2")
        );
    }
}

#[test]
fn registration_is_bounded_namespace_owned_and_tied_to_a_public_local_schema() {
    let s = Site::new(true);
    let base: Value = serde_json::from_slice(LIBRARY).unwrap();
    let valid = &base["blocks"]["library/book-number"];
    let rejected = |manifest: &Value| {
        assert!(
            extensions::install(&s.db(), &serde_json::to_vec(manifest).unwrap()).is_err(),
            "{manifest}"
        );
    };
    for (name, change) in [
        ("wrong/book", json!({})),
        ("library/no--slug", json!({})),
        ("library/under_score", json!({})),
        ("library/book", json!({"template":"{{meta:review_score}}"})),
        ("library/book", json!({"template":"{{meta:source}}"})),
        ("library/book", json!({"template":"<b>{{title}}</b>"})),
        ("library/book", json!({"post_type":"unregistered"})),
        ("library/book", json!({"attributes":{"label":1}})),
        ("library/book", json!({"callback":"handler"})),
    ] {
        let mut m = base.clone();
        let mut def = valid.clone();
        def.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        m["blocks"] = json!({(name):def});
        rejected(&m);
    }
    for id in ["core", "wordpress", "wpr", "wp", "core-embed"] {
        let mut m = base.clone();
        m["id"] = json!(id);
        m["blocks"] = json!({(format!("{id}/label")):valid});
        rejected(&m);
    }
    let mut m = base.clone();
    m["blocks"] = json!({});
    for i in 0..65 {
        m["blocks"][format!("library/label-{i}")] = valid.clone();
    }
    rejected(&m);
    extensions::install(&s.db(), LIBRARY).unwrap();
}
