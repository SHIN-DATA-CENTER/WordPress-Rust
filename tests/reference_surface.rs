//! Measure the shipped definition surface separately from usable behavior.
//! A descriptor or method in this inventory does not establish WordPress parity.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

fn reference() -> BTreeMap<String, Value> {
    let mut upstream = BTreeMap::new();
    for item in fs::read_dir("wp-includes/blocks").unwrap() {
        let path = item.unwrap().path().join("block.json");
        if !path.is_file() {
            continue;
        }
        let value: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let name = value["name"].as_str().unwrap().to_owned();
        assert!(name.starts_with("core/"));
        assert!(upstream.insert(name, value).is_none());
    }
    assert_eq!(
        upstream.len(),
        115,
        "Reconcile the pinned 7.2 inventory when changing baseline"
    );
    upstream
}

#[tokio::test]
async fn editor_discovery_matches_all_shipped_block_metadata_not_a_render_score() {
    let s = Site::new(true);
    let a = s.admin().await;
    let origin = reference();
    let list = s
        .api(&a, "GET", "block-types/core", Value::Null)
        .await
        .expect(200)
        .json();
    let items = list.as_array().unwrap();
    assert_eq!(items.len(), origin.len());
    let mut seen = BTreeSet::new();
    let mut dynamic = BTreeSet::new();
    for block in items {
        let id = block["name"].as_str().unwrap();
        assert!(seen.insert(id));
        let src = &origin[id];
        for (key, api, default) in [
            ("apiVersion", "api_version", Value::Null),
            ("title", "title", Value::Null),
            ("attributes", "attributes", json!({})),
            ("supports", "supports", json!({})),
            ("parent", "parent", Value::Null),
            ("usesContext", "uses_context", json!([])),
            ("providesContext", "provides_context", json!({})),
            ("styles", "styles", json!([])),
        ] {
            assert_eq!(
                block.get(api).unwrap(),
                src.get(key).unwrap_or(&default),
                "{id} {api}"
            );
        }
        if block["is_dynamic"].as_bool().unwrap() {
            dynamic.insert(id);
        }
    }
    assert!(seen.iter().copied().eq(origin.keys().map(String::as_str)));
    for required in [
        "core/query",
        "core/query-title",
        "core/post-excerpt",
        "core/post-featured-image",
        "core/post-title",
        "core/post-content",
        "core/site-title",
        "core/search",
        "core/block",
    ] {
        assert!(dynamic.contains(required), "{required}");
    }
    println!(
        "{}",
        json!({"surface":"wp72/editor-definitions","pinned":origin.len(),"matched":seen.len(),"native_dynamic_flags":dynamic.len(),"render_equivalence_tested":false})
    );
}

#[tokio::test]
async fn key_routes_discoverable_options_and_read_permissions_are_distinct() {
    let s = Site::new(true);
    let a = s.admin().await;
    let g = Client::default();
    let guest = s
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    let admin = s
        .request(&a, "GET", "/wp-json/wp/v2?context=help", &[], vec![])
        .await
        .expect(200)
        .json();
    let public = guest["routes"].as_object().unwrap();
    let authorized = admin["routes"].as_object().unwrap();
    for key in [
        "posts",
        "pages",
        "media",
        "comments",
        "users",
        "settings",
        "categories",
        "tags",
        "search",
        "types",
        "statuses",
        "taxonomies",
        "block-types",
        "blocks",
        "navigation",
        "themes",
    ] {
        let path = format!("/wp/v2/{key}");
        assert!(
            public.contains_key(&path) && authorized.contains_key(&path),
            "{key}"
        );
    }
    for key in [
        "plugins",
        "templates",
        "template-parts",
        "site-design-imports",
        "site-design-imports/transfer",
        "widgets",
        "sidebars",
        "widget-types",
    ] {
        let path = format!("/wp/v2/{key}");
        assert!(
            !public.contains_key(&path) && authorized.contains_key(&path),
            "{key}"
        );
    }
    for key in [
        "posts",
        "pages",
        "media",
        "comments",
        "users",
        "settings",
        "categories",
        "tags",
        "types",
        "statuses",
        "taxonomies",
        "search",
        "block-types",
        "blocks",
        "navigation",
        "themes",
        "templates",
        "template-parts",
        "site-design-imports/transfer",
        "site-design-imports",
        "plugins",
        "widgets",
        "sidebars",
        "widget-types",
    ] {
        let path = format!("/wp/v2/{key}");
        let options = s
            .api(&a, "OPTIONS", key, Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(
            options["schema"]["properties"], authorized[&path]["schema"]["properties"],
            "schema: {key}"
        );
        assert!(
            options["schema"]["properties"]
                .as_object()
                .is_some_and(|m| !m.is_empty()),
            "{key}"
        );
    }
    for key in [
        "themes",
        "settings",
        "plugins",
        "block-types",
        "blocks",
        "navigation",
    ] {
        s.api(&g, "GET", key, Value::Null).await.expect(401);
        s.api(&a, "GET", key, Value::Null).await.expect(200);
    }
    println!(
        "{}",
        json!({"surface":"wp72/native-discovery","anonymous_patterns":public.len(),
        "admin_patterns":authorized.len(),"controller_pairs_checked":24,"full_reference_route_equivalence_tested":false})
    );
}

#[tokio::test]
async fn pinned_theme_property_names_are_discoverable_without_executing_the_controller() {
    // Count top-level schema names only. Types, nested values, support and
    // role-specific behavior still require separate fixtures.
    let file =
        fs::read_to_string("wp-includes/rest-api/endpoints/class-wp-rest-themes-controller.php")
            .unwrap();
    let schema = file
        .split_once("public function get_item_schema()")
        .unwrap()
        .1
        .split_once("public function get_collection_params()")
        .unwrap()
        .0;
    let reference = schema
        .lines()
        .filter_map(|line| {
            let (name, rest) = line.strip_prefix("\t\t\t\t'")?.split_once('\'')?;
            rest.trim().starts_with("=> array(").then_some(name)
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(reference.len(), 20);
    let s = Site::new(true);
    let schema = s
        .api(&Client::default(), "OPTIONS", "themes", Value::Null)
        .await
        .expect(200)
        .json();
    let actual = schema["schema"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .filter(|key| !key.starts_with("wpr_"))
        .collect::<BTreeSet<_>>();
    assert_eq!(actual, reference);
}
