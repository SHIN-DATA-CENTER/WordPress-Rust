mod common;
use common::{Client, Site};
use serde_json::{Value, json};

#[tokio::test]
async fn index_and_options_describe_real_editor_paths_without_granting_read_access() {
    let site = Site::new(true);
    let guest = Client::default();
    let admin = site.admin().await;
    let help = site
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    let routes = help["routes"].as_object().unwrap();
    assert!(!routes.contains_key("/wp/v2/block-renderer"));
    for (endpoint, pattern, allowed) in [
        ("block-types", "block-types", "GET"),
        (
            "block-types/core",
            "block-types/(?P<namespace>[a-zA-Z0-9_-]+)",
            "GET",
        ),
        (
            "block-types/core/site-title",
            "block-types/(?P<namespace>[a-zA-Z0-9_-]+)/(?P<name>[a-zA-Z0-9_-]+)",
            "GET",
        ),
        (
            "block-renderer/core/site-title",
            "block-renderer/(?P<name>[a-z0-9-]+/[a-z0-9-]+)",
            "GET, POST",
        ),
    ] {
        let shape = &routes[&format!("/wp/v2/{pattern}")];
        let public = site.api(&guest, "OPTIONS", endpoint, Value::Null).await;
        assert_eq!(&public.expect(200).json(), shape);
        assert!(!public.headers.contains_key("allow"));
        site.api(&guest, "GET", endpoint, Value::Null)
            .await
            .expect(401);
        let options = site.api(&admin, "OPTIONS", endpoint, Value::Null).await;
        assert_eq!(options.expect(200).headers["allow"], allowed);
        assert_eq!(
            options.json()["endpoints"][0]["args"]["context"]["default"],
            "view"
        );
        let get = site.api(&admin, "GET", endpoint, Value::Null).await;
        assert_eq!(get.expect(200).headers["allow"], allowed);
    }
    for bad in [
        "block-types/core/paragraph/other",
        "block-renderer",
        "block-renderer/core",
        "block-renderer/core/para_graph",
    ] {
        assert_eq!(
            site.api(&admin, "OPTIONS", bad, Value::Null)
                .await
                .expect(200)
                .json(),
            json!([])
        );
        site.api(&admin, "GET", bad, Value::Null).await.expect(404);
    }
}

#[tokio::test]
async fn preview_permissions_distinguish_static_types_and_project_both_read_methods() {
    let site = Site::new(true);
    let user = site.admin().await;
    for endpoint in [
        "block-types/missing",
        "block-types/core/not-there",
        "block-renderer/core/paragraph",
        "block-renderer/core/site-title?post_id=777",
    ] {
        let options = site.api(&user, "OPTIONS", endpoint, Value::Null).await;
        assert!(
            !options.expect(200).headers.contains_key("allow"),
            "{endpoint}"
        );
        site.api(&user, "GET", endpoint, Value::Null)
            .await
            .expect(404);
    }
    let target = "block-renderer/core/site-title";
    for method in ["GET", "POST"] {
        assert_eq!(
            site.api(
                &user,
                method,
                &format!("{target}?_fields=absent"),
                Value::Null
            )
            .await
            .expect(200)
            .json(),
            json!({})
        );
        site.api(&user, method, &format!("{target}?post_id=-1"), Value::Null)
            .await
            .expect(400);
    }
    let post = site
        .api(
            &user,
            "POST",
            target,
            json!({"context":"edit","attributes":{"isLink":false,"level":3}}),
        )
        .await;
    assert_eq!(post.expect(200).headers["allow"], "GET, POST");
    assert!(post.json()["rendered"].as_str().unwrap().contains("<h3"));
    site.api(&user, "POST", target, json!({"attributes":[1]}))
        .await
        .expect(400);
    site.api(&user, "POST", target, json!({"context":"private"}))
        .await
        .expect(400);
    site.api(&user, "GET", "block-types?context=private", Value::Null)
        .await
        .expect(400);
    site.api(&user, "POST", "block-types/core", json!({}))
        .await
        .expect(404);
    site.api(&user, "DELETE", target, Value::Null)
        .await
        .expect(404);
}
