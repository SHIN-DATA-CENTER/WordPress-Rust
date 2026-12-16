mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::extensions;

#[tokio::test]
async fn native_and_builtin_term_schemas_follow_their_routes_and_batch_capabilities() {
    let s = Site::new(true);
    let g = Client::default();
    let a = s.admin().await;
    extensions::install(&s.db(), include_bytes!("../docs/examples/library.json")).unwrap();
    s.api(&a, "POST", "plugins/library", json!({"status":"active"}))
        .await
        .expect(200);
    let brief = s.visit("/wp-json/wp/v2").await.expect(200).json();
    let help = s
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    for (name, tax, parent, batch) in [
        ("categories", "category", true, true),
        ("tags", "post_tag", false, true),
        ("genre", "genre", true, false),
    ] {
        let path = format!("/wp/v2/{name}");
        assert!(brief["routes"][&path].get("schema").is_none());
        let desc = &help["routes"][&path];
        let anon = s.api(&g, "OPTIONS", name, Value::Null).await;
        assert_eq!(anon.expect(200).json(), *desc);
        assert_eq!(anon.headers["allow"], "GET");
        assert_eq!(desc["methods"], json!(["GET", "POST"]));
        assert_eq!(desc["schema"]["title"], tax);
        let fields = &desc["schema"]["properties"];
        assert_eq!(fields["taxonomy"]["enum"], json!([tax]));
        assert_eq!(fields.get("parent").is_some(), parent);
        assert_eq!(fields["meta"]["readonly"], true);
        let read = &desc["endpoints"][0]["args"];
        assert_eq!(read["per_page"]["maximum"], 100);
        assert_eq!(read["order"]["default"], "asc");
        assert_eq!(read.get("parent").is_some(), parent);
        let create = &desc["endpoints"][1];
        assert_eq!(create["args"]["name"]["required"], true);
        assert_eq!(create["args"].get("parent").is_some(), parent);
        assert_eq!(create.get("allow_batch").is_some(), batch);
        let options = s.api(&a, "OPTIONS", name, Value::Null).await;
        assert_eq!(options.expect(200).headers["allow"], "GET, POST");
        let record = s
            .api(&a, "POST", name, json!({"name":format!("Group {name}")}))
            .await
            .expect(201)
            .json();
        let item = format!("{name}/{}", record["id"]);
        let detail = s.api(&a, "OPTIONS", &item, Value::Null).await;
        let key = format!(r"{path}/(?P<id>[\d]+)");
        assert_eq!(detail.expect(200).json(), help["routes"][&key]);
        assert_eq!(detail.headers["allow"], "GET, POST, PUT, PATCH, DELETE");
        let endpoint = &detail.json()["endpoints"][2];
        assert_eq!(endpoint["args"]["force"]["required"], true);
        assert_eq!(endpoint.get("allow_batch").is_some(), batch);
        assert_eq!(
            s.api(&g, "GET", &item, Value::Null)
                .await
                .expect(200)
                .headers["allow"],
            "GET"
        );
        assert!(
            s.api(&g, "OPTIONS", &format!("{item}?context=edit"), Value::Null)
                .await
                .expect(200)
                .headers
                .get("allow")
                .is_none()
        );
        assert_eq!(
            s.api(&a, "OPTIONS", &format!("{item}/bad"), Value::Null)
                .await
                .expect(200)
                .json(),
            json!([])
        );
    }
    s.api(&a, "POST", "plugins/library", json!({"status":"inactive"}))
        .await
        .expect(200);
    assert!(
        s.visit("/wp-json/wp/v2").await.expect(200).json()["routes"]
            .get("/wp/v2/genre")
            .is_none()
    );
}

#[tokio::test]
async fn actions_match_methods_project_write_receipts_and_keep_the_default_category() {
    let s = Site::new(true);
    let a = s.admin().await;
    let g = Client::default();
    let settings = s
        .api(&a, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    let protected = format!("categories/{}", settings["default_category"]);
    let response = s.api(&a, "OPTIONS", &protected, Value::Null).await;
    assert_eq!(
        response.expect(200).headers["allow"],
        "GET, POST, PUT, PATCH"
    );
    s.api(
        &a,
        "DELETE",
        &format!("{protected}?force=true"),
        Value::Null,
    )
    .await
    .expect(403);
    for method in ["PATCH", "PUT", "DELETE"] {
        s.api(&a, method, "tags", json!({"name":"Not created"}))
            .await
            .expect(404);
    }
    assert_eq!(
        s.api(&a, "GET", "tags", Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    let created = s
        .api(&a, "POST", "tags?_fields=id,name", json!({"name":"Track"}))
        .await
        .expect(201)
        .json();
    let id = created["id"].as_i64().unwrap();
    assert_eq!(created, json!({"name":"Track","id":id}));
    let item = format!("tags/{id}");
    for invalid in [
        json!({"name":18}),
        json!({"slug":true}),
        json!({"parent":-1}),
        json!({"meta":{"private":"unregistered"}}),
    ] {
        s.api(&a, "PATCH", &item, invalid).await.expect(400);
    }
    s.api(&g, "POST", &item, json!({"name":"Other"}))
        .await
        .expect(401);
    let changed = s
        .api(
            &a,
            "PATCH",
            &format!("{item}?_fields=name"),
            json!({"name":"Music"}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(changed, json!({"name":"Music"}));
    s.api(&a, "DELETE", &item, Value::Null).await.expect(400);
    let receipt = s
        .api(
            &a,
            "DELETE",
            &format!("{item}?_fields=deleted,previous.name"),
            json!({"force":true}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(receipt, json!({"deleted":true,"previous":{"name":"Music"}}));
    let options = s.api(&a, "OPTIONS", &item, Value::Null).await;
    assert!(options.expect(200).headers.get("allow").is_none());
    s.api(&a, "GET", &item, Value::Null).await.expect(404);
}
