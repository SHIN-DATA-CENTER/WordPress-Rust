//! Direct comparisons against the pinned files, never a PHP runtime.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};

async fn read(site: &Site, who: &Client, path: &str) -> Value {
    let result = site.api(who, "GET", path, Value::Null).await;
    result.expect(200);
    if path.starts_with("icon") {
        assert_eq!(result.headers["allow"], "GET");
    }
    result.json()
}

#[tokio::test]
async fn source_picker_can_load_only_pinned_thumbnails_without_a_session() {
    let site = Site::new(true);
    let a = site.admin().await;
    let names = read(&site, &a, "icons/core?_fields=name").await;
    for entry in names.as_array().unwrap() {
        let slug = entry["name"]
            .as_str()
            .unwrap()
            .strip_prefix("core/")
            .unwrap();
        let path = format!("/assets/core-icons/{slug}.svg");
        let response = site.visit(&path).await;
        let svg = response.expect(200).text();
        assert_eq!(
            response.headers["content-type"],
            "image/svg+xml; charset=utf-8"
        );
        assert_eq!(
            response.headers["content-security-policy"],
            "default-src 'none'; sandbox"
        );
        assert_eq!(response.headers["x-content-type-options"], "nosniff");
        assert!(
            svg.starts_with("<svg ") && svg.contains("fill=\"none\"") && !svg.contains("style=")
        );
        assert!(roxmltree::Document::parse(&svg).is_ok(), "{slug}");
    }
    let image = site
        .request(
            &Client::default(),
            "HEAD",
            "/assets/core-icons/at-symbol.svg",
            &[],
            vec![],
        )
        .await;
    assert!(image.expect(200).bytes.is_empty());
    for path in [
        "/assets/core-icons/wordpress.svg",
        "/assets/core-icons/core-admin/wordpress.svg",
        "/assets/core-icons/at-symbol.png",
    ] {
        site.visit(path).await.expect(404);
    }
}

#[tokio::test]
async fn all_public_artwork_and_labels_match_the_manifest_and_no_private_slug_is_discoverable() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let collections = read(&site, &admin, "icon-collections").await;
    assert_eq!(
        collections,
        json!([{"slug":"core","label":"WordPress","description":"Default icon collection."}])
    );
    assert_eq!(
        read(&site, &admin, "icon-collections/core?context=embed").await,
        collections[0]
    );
    let all = read(&site, &admin, "icons?context=edit").await;
    assert_eq!(
        all,
        read(&site, &admin, "icons/core?per_page=1&page=2").await
    );
    assert_eq!(
        all,
        read(&site, &admin, "icons?collection=core&context=embed").await
    );
    let entries = all.as_array().unwrap();
    let pinned =
        include_str!("../wp-includes/assets/icon-library-manifest.php").replace("\r\n", "\n");
    let public = pinned
        .split("\n\t),")
        .filter(|line| line.contains("array( 'core'"))
        .collect::<Vec<_>>();
    assert_eq!((public.len(), entries.len()), (91, 91));
    let mut seen = BTreeSet::new();
    for (expected, entry) in public.iter().zip(entries) {
        let slug = expected
            .split("\n\t'")
            .last()
            .unwrap()
            .split('\'')
            .next()
            .unwrap();
        assert!(seen.insert(slug));
        assert_eq!(entry["name"], format!("core/{slug}"));
        assert_eq!(entry["collection"], "core");
        assert_eq!(entry.as_object().unwrap().len(), 5);
        let label = entry["label"].as_str().unwrap();
        assert!(expected.contains(&format!("_x( '{label}', 'icon label' )")));
        let keywords = entry["keywords"].as_array().unwrap();
        assert_eq!(keywords.len(), expected.matches("'icon keyword'").count());
        for keyword in keywords {
            assert!(expected.contains(&format!(
                "_x( '{}', 'icon keyword' )",
                keyword.as_str().unwrap()
            )));
        }
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("wp-includes/images/icon-library")
            .join(format!("{slug}.svg"));
        let expected_svg = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        assert_eq!(entry["content"], expected_svg);
        let source = roxmltree::Document::parse(&expected_svg).unwrap();
        let root = source.root_element();
        assert_eq!(root.tag_name().name(), "svg");
        assert_eq!(root.attribute("viewBox"), Some("0 0 24 24"));
        assert_eq!(root.attribute("style"), Some("fill: none"));
        assert_eq!(root.attribute("stroke"), Some("currentColor"));
        assert_eq!(root.attribute("stroke-width"), Some("1.5"));
        for tag in root.descendants().filter(|n| n.is_element() && *n != root) {
            assert_eq!(tag.tag_name().name(), "path");
            assert!(tag.attributes().all(|a| matches!(
                (a.name(), a.value()),
                ("d", _)
                    | ("fill", "currentColor")
                    | ("stroke", "none")
                    | ("stroke-linejoin", "round")
                    | ("stroke-linecap", "round" | "square")
            )));
        }
    }
    assert!(seen.contains("arrow-down") && !seen.contains("wordpress"));
}

#[tokio::test]
async fn icon_routes_require_editing_permission_and_search_names_labels_and_keywords_only() {
    let s = Site::new(true);
    let g = Client::default();
    let a = s.admin().await;
    let registry =
        include_str!("../wp-includes/rest-api/endpoints/class-wp-rest-icons-controller.php");
    let collections = include_str!(
        "../wp-includes/rest-api/endpoints/class-wp-rest-icon-collections-controller.php"
    );
    for source in [registry, collections] {
        assert!(source.contains("current_user_can( 'edit_posts' )"));
        assert!(source.contains("! $collection['public']"));
    }
    for path in [
        "icons",
        "icons/core",
        "icons/core/arrow-down",
        "icon-collections",
        "icon-collections/core",
    ] {
        let guest = s.api(&g, "OPTIONS", path, Value::Null).await;
        let schema = guest.expect(200).json();
        assert!(!guest.headers.contains_key("allow"));
        let admin = s.api(&a, "OPTIONS", path, Value::Null).await;
        assert_eq!(admin.expect(200).json(), schema);
        assert_eq!(admin.headers["allow"], "GET");
        assert_eq!(schema["methods"], json!(["GET"]));
        let fields = schema["schema"]["properties"].as_object().unwrap();
        assert_eq!(fields.len(), if path.starts_with("icons") { 5 } else { 3 });
        assert!(fields.values().all(|v| v["readonly"] == true));
        let denied = s.api(&g, "GET", path, Value::Null).await;
        assert_eq!(denied.expect(401).json()["code"], "rest_cannot_view");
        s.api(&a, "POST", path, json!({})).await.expect(404);
    }
    assert_eq!(
        read(&s, &a, "icons?search=EMAIL&_fields=name").await,
        json!([{"name":"core/at-symbol"},{"name":"core/envelope"}])
    );
    assert_eq!(
        read(
            &s,
            &a,
            "icons/core?search=Star+Filled&_fields=name,keywords"
        )
        .await,
        json!([{"name":"core/star-filled","keywords":["favorite"]}])
    );
    assert_eq!(
        read(&s, &a, "icons/core/arrow-down?_fields=keywords,label").await,
        json!({"keywords":[],"label":"Arrow Down"})
    );
    assert_eq!(read(&s, &a, "icons?search=stroke-width").await, json!([]));
    for path in [
        "icons/core-admin",
        "icons/core-admin/wordpress",
        "icons?collection=core-admin",
        "icons/core/wordpress",
        "icon-collections/core-admin",
        "icons/unknown",
    ] {
        let not_found = s.api(&a, "GET", path, Value::Null).await;
        let code = if path.matches('/').count() == 2 {
            "rest_icon_not_found"
        } else {
            "rest_icon_collection_not_found"
        };
        assert_eq!(not_found.expect(404).json()["code"], code);
    }
    for path in [
        "icons?collection=Uppercase",
        "icons?context=custom",
        "icon-collections?per_page=101",
    ] {
        s.api(&a, "GET", path, Value::Null).await.expect(400);
    }
    for path in [
        "icons/core/Bad",
        "icons/-foo",
        "icons/core/another/part",
        "icon-collections/core/icon",
    ] {
        assert_eq!(
            s.api(&a, "OPTIONS", path, Value::Null)
                .await
                .expect(200)
                .json(),
            json!([])
        );
        s.api(&a, "GET", path, Value::Null).await.expect(404);
    }
}

#[tokio::test]
async fn previews_allow_only_bundled_public_icons_and_do_not_copy_unreviewed_styles() {
    let site = Site::new(true);
    let admin = site.admin().await;
    assert_eq!(
        read(&site, &admin, "block-types/core/icon").await["is_dynamic"],
        true
    );
    let path = "block-renderer/core/icon";
    for name in [
        "core-admin/wordpress",
        "core/wordpress",
        "core-admin/arrow-down",
        "other/star",
        "",
    ] {
        let preview = site
            .api(&admin, "POST", path, json!({"attributes":{"icon":name}}))
            .await;
        assert_eq!(preview.expect(200).json(), json!({"rendered":""}));
    }
    let preview=read(&site,&admin,"block-renderer/core/icon?attributes[icon]=core/arrow-down&attributes[rotation]=90&attributes[flipHorizontal]=true").await;
    let html = preview["rendered"].as_str().unwrap();
    assert!(html.contains("aria-hidden=\"true\" focusable=\"false\""));
    assert!(html.contains("rotate(90) scale(-1 1)"));
    let preview=site.api(&admin,"POST",path,json!({"attributes":{
        "icon":"core/at-symbol","ariaLabel":"One \"&\" two","align":"center",
        "flipVertical":true,"rotation":-45,"style":{"dimensions":{"width":"42px"},"color":{"text":"ignored_value"}},
        "content":"ignored_value","className":"ignored_value"
    }})).await.expect(200).json();
    let html = preview["rendered"].as_str().unwrap();
    let tree = roxmltree::Document::parse(html).unwrap();
    let div = tree.root_element();
    assert_eq!(div.attribute("class"), Some("wp-block-icon aligncenter"));
    let svg = div.first_element_child().unwrap();
    assert_eq!(svg.attribute("role"), Some("img"));
    assert_eq!(svg.attribute("aria-label"), Some("One \"&\" two"));
    assert_eq!(svg.attribute("width"), Some("42"));
    assert!(!html.contains("ignored_value") && !html.contains("style="));
    assert!(html.contains("rotate(-45) scale(1 -1)"));
}

#[tokio::test]
async fn synced_icons_survive_a_saved_page_and_never_grant_raw_svg_to_posts() {
    let s = Site::new(true);
    let a = s.admin().await;
    let raw = r#"<!-- wp:icon {"icon":"core/star-filled","ariaLabel":"Favorite"} /-->"#;
    let synced = s
        .api(
            &a,
            "POST",
            "blocks",
            json!({"title":"Star","content":raw,"status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let content = format!(
        r#"<!-- wp:block {{"ref":{}}} /--><!-- wp:icon {{"icon":"core-admin/wordpress"}} /--><svg class="custom-inline"></svg>"#,
        synced["id"]
    );
    let page = s
        .api(
            &a,
            "POST",
            "pages",
            json!({"title":"Stars","slug":"stars","content":content,"status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let url = format!("/wp-json/wp/v2/pages/{}", page["id"]);
    let rendered = s.visit(&url).await.expect(200).json()["content"]["rendered"]
        .as_str()
        .unwrap()
        .to_owned();
    let public = s.visit("/stars/").await.expect(200).text();
    for html in [rendered, public] {
        assert_eq!(html.matches("class=\"wp-block-icon\"").count(), 1);
        assert!(html.contains("role=\"img\" aria-label=\"Favorite\""));
        assert!(
            !html.contains("custom-inline")
                && !html.contains("wpr-control-")
                && !html.contains("core-admin/wordpress")
        );
    }
    let id = &synced["id"];
    assert_eq!(
        read(&s, &a, &format!("blocks/{id}?context=edit")).await["content"]["raw"],
        raw
    );
}
