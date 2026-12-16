mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, db, extensions, themes::Package};

const ACTIVE: &str = "sidebar-1";
const TRAY: &str = "wp_inactive_widgets";
async fn add(s: &Site, a: &Client, zone: &str, content: &str, version: i64) -> Value {
    let result=s.api(a,"POST","widgets",json!({"id_base":"block","sidebar":zone,"instance":{"raw":{"content":content}},"wpr_version":version})).await;
    let item = result.expect(201).json();
    assert_eq!(
        result.headers["location"],
        format!(
            "{BASE}/wp-json/wp/v2/widgets/{}",
            item["id"].as_str().unwrap()
        )
    );
    assert_eq!(item["instance"]["raw"]["content"], content);
    assert_eq!(item["wpr_version"], version + 1);
    item
}

#[tokio::test]
async fn widget_and_area_discovery_is_confined_to_site_managers() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let guest = Client::default();
    let password = auth::random();
    s.api(&admin,"POST","users",json!({"username":"reporter","email":"reporter@example.test","password":password,"roles":["editor"]})).await.expect(201);
    let editor = s.login("reporter", &password).await;
    let mut checked = 0;
    for (path, methods, title) in [
        ("widgets", "GET, POST", "widget"),
        ("widgets/block-1", "GET, POST, PUT, PATCH, DELETE", "widget"),
        ("sidebars", "GET", "sidebar"),
        ("sidebars/sidebar-1", "GET, POST, PUT, PATCH", "sidebar"),
        (
            "sidebars/wp_inactive_widgets",
            "GET, POST, PUT, PATCH",
            "sidebar",
        ),
        ("widget-types", "GET", "widget-type"),
        ("widget-types/block", "GET", "widget-type"),
    ] {
        for (actor, status) in [(&guest, 401), (&editor, 403)] {
            for method in ["GET", "OPTIONS", "POST", "DELETE"] {
                s.api(actor, method, path, Value::Null).await.expect(status);
                checked += 1;
            }
        }
        let resp = s.api(&admin, "OPTIONS", path, Value::Null).await;
        let options = resp.expect(200).json();
        assert_eq!(options["schema"]["title"], title);
        assert_eq!(resp.headers["allow"], methods);
        let announced = options["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|v| v["methods"].as_array().unwrap())
            .map(|x| x.as_str().unwrap())
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(announced, methods);
    }
    assert_eq!(checked, 56);
    s.api(&admin, "GET", "widgets/block-1", Value::Null)
        .await
        .expect(404);
    s.api(&admin, "GET", "widgets/block-01", Value::Null)
        .await
        .expect(404);
    s.api(&admin, "GET", "widget-types/text", Value::Null)
        .await
        .expect(404);
    s.api(&admin, "POST", "widget-types/block", json!({}))
        .await
        .expect(404);
    s.api(&admin, "GET", "widgets?context=unknown", Value::Null)
        .await
        .expect(400);
    let types = s
        .api(&admin, "GET", "widget-types?_fields=id", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(types, json!([{"id":"block"}]));
    let detail = s
        .api(&admin, "GET", "widget-types/block", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(detail["is_multi"], true);
    let head = s.api(&admin, "HEAD", "sidebars", Value::Null).await;
    assert!(head.expect(200).bytes.is_empty());
    let areas = s
        .api(
            &admin,
            "GET",
            "sidebars?_fields=id,status,wpr_version",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(
        areas,
        json!([{"id":ACTIVE,"status":"active","wpr_version":0},{"id":TRAY,"status":"inactive","wpr_version":0}])
    );
    s.request(&editor, "GET", "/wp-admin/widgets.php", &[], vec![])
        .await
        .expect(403);
    db::set(&s.db(), "WPLANG", "ja").unwrap();
    let html = s
        .request(&admin, "GET", "/wp-admin/widgets.php", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(
        html.contains("data-page=\"widgets\"")
            && html.contains("data-widgets-catalog=")
            && html.contains("ウィジェットを保存")
    );
}

#[tokio::test]
async fn ordered_public_content_private_tray_and_pattern_remain_independent_across_themes_and_restart()
 {
    let mut s = Site::new(true);
    let admin = s.admin().await;
    let pattern = s
        .api(
            &admin,
            "POST",
            "blocks",
            json!({"title":"Sidebar","status":"publish","content":"<p>First pattern</p>"}),
        )
        .await
        .expect(201)
        .json();
    s.api(
        &admin,
        "POST",
        "settings",
        json!({"sidebar_pattern":pattern["id"]}),
    )
    .await
    .expect(200);
    add(
        &s,
        &admin,
        ACTIVE,
        "<!-- wp:paragraph --><p>Alpha</p><!-- /wp:paragraph -->",
        0,
    )
    .await;
    let second = add(
        &s,
        &admin,
        TRAY,
        r#"<!-- wp:search {"label":"Beta query"} /-->"#,
        1,
    )
    .await;
    assert_eq!(second["rendered"], "");
    let third = add(&s, &admin, TRAY, "<h2>Private tray record</h2>", 2).await;
    assert_eq!(third["id"], "block-3");
    let page = s.visit("/").await.expect(200).text();
    assert!(
        page.contains("Alpha")
            && !page.contains("Beta query")
            && !page.contains("Private tray record")
    );
    let auth = s
        .api(
            &admin,
            "GET",
            "widgets?context=edit&sidebar=wp_inactive_widgets&_fields=instance.raw.content",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(auth.as_array().unwrap().len(), 2);
    assert!(auth[0].get("id").is_none());
    assert_eq!(auth[1]["instance"], third["instance"]);
    let read = s
        .api(&admin, "GET", "widgets/block-1?context=embed", Value::Null)
        .await
        .expect(200)
        .json();
    assert!(read.get("instance").is_none() && read.get("rendered_form").is_none());
    assert!(read["rendered"].as_str().unwrap().contains("Alpha"));
    let order = s
        .api(
            &admin,
            "PUT",
            "sidebars/sidebar-1",
            json!({"widgets":["block-2","block-1"],"wpr_version":3}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(order["wpr_version"], 4);
    for source in [
        include_str!("../themes/dist/fieldnotes.wpr.json"),
        include_str!("../themes/dist/afterhours.wpr.json"),
    ] {
        Package::parse(source)
            .unwrap()
            .install(&s.db(), false)
            .unwrap();
    }
    s.reset_server();
    for name in ["paper", "fieldnotes", "afterhours", "midnight"] {
        wordpress_rust::themes::activate(&s.db(), name).unwrap();
        let page = s.visit("/").await.expect(200).text();
        let aside = page
            .split_once("<aside class=\"wpr-widget-area\"")
            .unwrap()
            .1
            .split_once("</aside>")
            .unwrap()
            .0;
        assert!(aside.find("First pattern").unwrap() < aside.find("Beta query").unwrap());
        assert!(aside.find("Beta query").unwrap() < aside.find("Alpha").unwrap());
        assert!(!page.contains("Private tray record"));
    }
    let moved = s
        .api(
            &admin,
            "POST",
            "sidebars/sidebar-1",
            json!({"widgets":["block-1"],"wpr_version":4}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(moved["wpr_version"], 5);
    let inactive = s
        .api(&admin, "GET", "sidebars/wp_inactive_widgets", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(inactive["widgets"], json!(["block-3", "block-2"]));
    let changed = s
        .api(
            &admin,
            "PATCH",
            "widgets/block-1",
            json!({"instance":{"raw":{"content":"<p>Updated alpha</p>"}},"wpr_version":5}),
        )
        .await
        .expect(200)
        .json();
    assert!(
        changed["rendered"]
            .as_str()
            .unwrap()
            .contains("Updated alpha")
    );
    s.api(&admin, "POST", "settings", json!({"sidebar_pattern":0}))
        .await
        .expect(200);
    let page = s.visit("/").await.expect(200).text();
    assert!(!page.contains("First pattern") && page.contains("Updated alpha"));
    let moved = s
        .api(
            &admin,
            "DELETE",
            "widgets/block-1?wpr_version=6",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(moved["sidebar"], TRAY);
    assert_eq!(moved["rendered"], "");
    assert!(
        !s.visit("/")
            .await
            .expect(200)
            .text()
            .contains("wpr-widget-area")
    );
    let replaced = s
        .api(
            &admin,
            "POST",
            "widgets/block-1",
            json!({"sidebar":ACTIVE,"wpr_version":7}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(replaced["wpr_version"], 8);
    let deleted = s
        .api(
            &admin,
            "DELETE",
            "widgets/block-1?force=true&wpr_version=8",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["previous"], replaced);
    s.api(&admin, "GET", "widgets/block-1", Value::Null)
        .await
        .expect(404);
    assert_eq!(
        add(&s, &admin, TRAY, "<p>Next</p>", 9).await["id"],
        "block-4"
    );
}

#[tokio::test]
async fn stale_saves_malformed_legacy_inputs_and_ambiguous_orders_do_not_change_the_lists() {
    let s = Site::new(true);
    let a = s.admin().await;
    let base = add(&s, &a, TRAY, "<p>Held</p>", 0).await;
    let saved = s
        .api(&a, "GET", "sidebars", Value::Null)
        .await
        .expect(200)
        .json();
    for input in [
        json!({"id_base":"text","sidebar":ACTIVE,"instance":{"raw":{"content":"html"}}}),
        json!({"id_base":"block","sidebar":ACTIVE,"instance":{"encoded":"legacy"}}),
        json!({"id_base":"block","sidebar":"unknown","instance":{"raw":{"content":"html"}}}),
        json!({"id_base":"block","sidebar":ACTIVE,"instance":{"raw":{"content":"<!-- wp:query /-->"}}}),
        json!({"id_base":"block","sidebar":ACTIVE,"instance":{"raw":{"content":"<!-- wp:group -->"}}}),
        json!({"id_base":"block","sidebar":ACTIVE,"instance":{"raw":{"content":"a".repeat(32769)}}}),
        json!({"id_base":"block","sidebar":ACTIVE,"instance":{"raw":{"content":"<!-- wp:search /-->".repeat(97)}}}),
        json!({"id_base":"block","sidebar":ACTIVE,"form_data":"unsupported"}),
    ] {
        s.api(&a, "POST", "widgets", input).await.expect(400);
    }
    for body in [
        json!(["block-1", "block-1"]),
        json!(["block-2"]),
        json!(["x"]),
        json!([1]),
        json!({}),
    ] {
        s.api(&a, "POST", "sidebars/sidebar-1", json!({"widgets":body}))
            .await
            .expect(400);
    }
    s.api(
        &a,
        "PATCH",
        "sidebars/wp_inactive_widgets",
        json!({"widgets":[]}),
    )
    .await
    .expect(400);
    s.api(
        &a,
        "DELETE",
        "widgets/block-1?force=true&wpr_version=0",
        Value::Null,
    )
    .await
    .expect(409);
    s.api(
        &a,
        "PATCH",
        "widgets/block-1",
        json!({"sidebar":ACTIVE,"wpr_version":0}),
    )
    .await
    .expect(409);
    s.api(
        &a,
        "PATCH",
        "sidebars/sidebar-1",
        json!({"widgets":["block-1"],"wpr_version":0}),
    )
    .await
    .expect(409);
    assert_eq!(
        s.api(&a, "GET", "widgets/block-1?context=edit", Value::Null)
            .await
            .expect(200)
            .json(),
        base
    );
    assert_eq!(
        s.api(&a, "GET", "sidebars", Value::Null)
            .await
            .expect(200)
            .json(),
        saved
    );
    assert!(!s.visit("/").await.expect(200).text().contains("Held"));
}

#[tokio::test]
async fn previously_installed_extension_routes_are_never_silently_shadowed() {
    let s = Site::new(true);
    let a = s.admin().await;
    let manifest = json!({"api_version":1,"id":"legacy","name":"Legacy","version":"1.0.0","post_types":{"widgets":"Widgets"}});
    assert!(extensions::install(&s.db(), &serde_json::to_vec(&manifest).unwrap()).is_err());
    db::set(
        &s.db(),
        "_wpr_plugins_v1",
        &json!([{"active":true,"manifest":manifest}]).to_string(),
    )
    .unwrap();
    let index = s
        .request(&a, "GET", "/wp-json/wp/v2?context=help", &[], vec![])
        .await
        .expect(200)
        .json();
    assert!(index["routes"].get("/wp/v2/widgets").is_some());
    assert!(index["routes"].get("/wp/v2/sidebars").is_none());
    let item = s
        .api(
            &a,
            "POST",
            "widgets",
            json!({"title":"Legacy item","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(item["type"], "widgets");
    s.request(&a, "GET", "/wp-admin/widgets.php", &[], vec![])
        .await
        .expect(404);
    s.api(&a, "GET", "sidebars", Value::Null).await.expect(404);
}
