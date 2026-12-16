//! Synthetic, in-process discovery and manifests. No PHP, plugin downloads,
//! remote site or stored customer credentials.
mod common;

use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use wordpress_rust::extensions;

fn sample(pattern: &str) -> String {
    if pattern == "/wp/v2" {
        return String::new();
    }
    let template = if pattern.starts_with("/wp/v2/template-parts/") {
        "header"
    } else {
        "index"
    };
    let mut path = pattern
        .strip_prefix("/wp/v2/")
        .expect("local v2 route")
        .to_owned();
    for (capture, example) in [
        ("(?P<id>(?:[a-z0-9-]+//?)?[a-z0-9-]+)", template),
        ("(?P<parent>(?:[a-z0-9-]+//?)?[a-z0-9-]+)", template),
        (r"(?P<user_id>(?:[\d]+|me))", "me"),
        (r"(?P<uuid>[\w\-]+)", "example-key"),
        ("(?P<name>[a-z0-9-]+/[a-z0-9-]+)", "core/paragraph"),
        ("(?P<collection>[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?)", "core"),
        ("(?P<slug>[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?)", "core"),
        (
            "(?P<name>[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?/[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?)",
            "core/arrow-down",
        ),
        ("(?P<name>[a-zA-Z0-9_-]+)", "paragraph"),
        ("(?P<location>[a-zA-Z0-9_-]+)", "primary"),
        ("(?P<namespace>[a-zA-Z0-9_-]+)", "core"),
        (r"(?P<id>[\d]+)", "1"),
        (r"(?P<parent>[\d]+)", "1"),
        ("(?P<id>[0-9]+)", "1"),
        (r"(?P<font_family_id>[\d]+)", "1"),
        ("(?P<parent>[0-9]+)", "1"),
        ("(?P<id>block-[1-9][0-9]*)", "block-1"),
        ("(?P<id>block)", "block"),
        ("(?P<id>sidebar-1|wp_inactive_widgets)", "sidebar-1"),
        ("(?P<stylesheet>[a-z][a-z0-9-]{0,47})", "paper"),
        ("(?P<stylesheet>[a-z0-9-]+)", "paper"),
        (r"(?P<type>[\w-]+)", "post"),
        (r"(?P<status>[\w-]+)", "publish"),
        (r"(?P<taxonomy>[\w-]+)", "category"),
        ("(?P<plugin>[a-z0-9_-]+)", "library"),
        ("(?P<slug>[a-z0-9-]+)", "example"),
    ] {
        path = path.replace(capture, example);
    }
    assert!(
        !path.contains("(?P"),
        "Add an explicit example for {pattern}"
    );
    path
}

async fn catalogue(s: &Site, who: &Client, min: usize) -> usize {
    let index = s
        .request(who, "GET", "/wp-json/wp/v2?context=help", &[], vec![])
        .await
        .expect(200)
        .json();
    let routes = index["routes"].as_object().unwrap();
    assert!(routes.len() >= min);
    let mut examples = BTreeSet::new();
    for (pattern, reference) in routes {
        let path = sample(pattern);
        assert!(examples.insert(path.clone()), "Overlapping sample: {path}");
        let options = s.api(who, "OPTIONS", &path, Value::Null).await;
        assert_eq!(
            options.status,
            200,
            "{pattern} → {path}: {}",
            options.text()
        );
        let descriptor = options.json();
        for key in ["namespace", "methods", "endpoints", "schema"] {
            assert_eq!(
                descriptor[key], reference[key],
                "{pattern} → {path} ({key})"
            );
        }
        let methods = reference["methods"].as_array().unwrap();
        assert!(!methods.is_empty());
        if let Some(allow) = options.headers.get("allow") {
            for allowed in allow.to_str().unwrap().split(',').map(str::trim) {
                assert!(
                    methods.iter().any(|m| m == allowed),
                    "{pattern}: Allow advertised {allowed}"
                );
            }
        }
    }
    examples.len()
}

#[tokio::test]
async fn every_advertised_pattern_matches_an_options_handler_for_the_same_caller() {
    let s = Site::new(true);
    let public = catalogue(&s, &Client::default(), 71).await;
    let a = s.admin().await;
    let admin = catalogue(&s, &a, 110).await;
    let mut roles = json!({});
    for role in ["subscriber", "contributor", "author", "editor"] {
        let password = wordpress_rust::auth::random();
        let name = format!("discovery-{role}");
        s.api(&a,"POST","users",json!({"username":name,"email":format!("{role}@example.test"),"roles":[role],"password":password})).await.expect(201);
        let who = s.login(&name, &password).await;
        let n = catalogue(&s, &who, public).await;
        assert!(n < admin);
        roles[role] = json!(n);
        for path in ["plugins", "site-design-imports", "network/sites"] {
            s.api(&who, "OPTIONS", path, Value::Null).await.expect(403);
        }
    }
    extensions::install(&s.db(), include_bytes!("../docs/examples/library.json")).unwrap();
    s.api(&a, "POST", "plugins/library", json!({"status":"active"}))
        .await
        .expect(200);
    let library = catalogue(&s, &a, admin + 1).await;
    println!(
        "{}",
        json!({"native_options":{"anonymous":public,"admin":admin,"roles":roles,"admin_with_library":library},"full_php_parity":false})
    );
}

#[tokio::test]
async fn privileged_collections_do_not_advertise_an_unusable_create_or_generic_options_route() {
    let s = Site::new(true);
    let a = s.admin().await;
    let guest = Client::default();
    for path in [
        "plugins",
        "plugins/library",
        "site-design-imports",
        "site-design-imports/8",
    ] {
        s.api(&guest, "OPTIONS", path, Value::Null)
            .await
            .expect(401);
        let response = s.api(&a, "OPTIONS", path, Value::Null).await;
        let item = response.expect(200).json();
        assert_eq!(item["namespace"], "wp/v2");
        if !path.contains('/') {
            assert_eq!(response.headers["allow"], "GET");
            s.api(&a, "POST", path, json!({})).await.expect(404);
        } else {
            assert_eq!(item["methods"][1], "POST");
        }
    }
    for path in [
        "plugins/library/other",
        "site-design-imports/no-id",
        "site-design-imports/2/preview",
    ] {
        s.api(&a, "OPTIONS", path, Value::Null).await.expect(404);
    }
    let response = s
        .api(&a, "OPTIONS", "site-design-imports/8", Value::Null)
        .await
        .json();
    for arg in ["target_theme", "target", "source_digest", "version"] {
        assert_eq!(response["endpoints"][1]["args"][arg]["required"], true);
    }
    s.api(&a, "OPTIONS", "network/sites", Value::Null)
        .await
        .expect(403);
}

#[tokio::test]
async fn plugin_filters_shapes_and_conditional_changes_follow_local_manifest_state() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let lib = include_bytes!("../docs/examples/library.json");
    extensions::install(&s.db(), lib).unwrap();
    extensions::install(&s.db(), br#"{"api_version":1,"id":"palette","name":"Colour Palette","version":"2.0","post_types":{"swatch":"Swatches"}}"#).unwrap();
    let first = s
        .api(&a, "GET", "plugins/library", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(first["network_only"], false);
    assert_eq!(
        first["_links"]["self"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/plugins/library")
    );
    let rev = first["wpr_revision"].as_str().unwrap();
    assert_eq!(rev.len(), 64);
    for bad in [
        json!({}),
        json!({"status":"network-active"}),
        json!({"status":"active","wpr_revision":"?!"}),
    ] {
        s.api(&a, "POST", "plugins/library", bad).await.expect(400);
    }
    let changed = s
        .api(
            &a,
            "PATCH",
            "plugins/library",
            json!({"status":"active","wpr_revision":rev}),
        )
        .await
        .expect(200)
        .json();
    assert_ne!(changed["wpr_revision"], rev);
    assert_eq!(changed["status"], "active");
    s.api(
        &a,
        "PUT",
        "plugins/library",
        json!({"status":"inactive","wpr_revision":rev}),
    )
    .await
    .expect(409);
    s.reset_server();
    for (filter, count) in [
        ("status=any", 2),
        ("status=active,inactive", 2),
        ("status[]=active&status[]=inactive", 2),
        ("status=active", 1),
        ("status=inactive", 1),
        ("search=Colour", 1),
        ("search=colour", 0),
        ("search=Colour&status=active", 0),
        ("search=palette", 1),
    ] {
        let rows = s
            .api(
                &a,
                "GET",
                &format!("plugins?{filter}&_fields=plugin,status"),
                Value::Null,
            )
            .await
            .expect(200)
            .json();
        assert_eq!(rows.as_array().unwrap().len(), count, "{filter}");
        for row in rows.as_array().unwrap() {
            assert_eq!(row.as_object().unwrap().len(), 2);
        }
    }
    for filter in ["status=active,any", "status=network-active", "context=help"] {
        s.api(&a, "GET", &format!("plugins?{filter}"), Value::Null)
            .await
            .expect(400);
    }
    let fresh = s
        .api(
            &a,
            "GET",
            "plugins/library?context=edit&_fields=status,wpr_revision",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(fresh["status"], "active");
    assert_eq!(fresh["wpr_revision"], changed["wpr_revision"]);
    let stopped = s
        .api(
            &a,
            "PUT",
            "plugins/library?_fields=status",
            json!({"status":"inactive","wpr_revision":fresh["wpr_revision"]}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(stopped, json!({"status":"inactive"}));
    s.api(&a, "DELETE", "plugins/library", json!({"force":true}))
        .await
        .expect(404);
    s.api(&a, "GET", "plugins/library", Value::Null)
        .await
        .expect(200);
}
