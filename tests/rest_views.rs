//! Contract and trust boundaries of native data-view metadata.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use wordpress_rust::{auth, db, extensions};
const PATHS: [&str; 3] = ["view-config", "entity-fields", "entity-actions"];
async fn read(s: &Site, a: &Client, path: &str) -> Value {
    s.api(a, "GET", path, Value::Null).await.expect(200).json()
}
fn by_id<'a>(items: &'a Value, id: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == id)
        .unwrap_or_else(|| panic!("missing {id}"))
}
fn ids(items: &Value) -> BTreeSet<&str> {
    let rows = items.as_array().unwrap();
    let result: BTreeSet<_> = rows
        .iter()
        .map(|f| {
            assert_eq!(f["origin"]["registeredBy"], "core");
            assert!(!f["label"].as_str().unwrap().is_empty());
            f["id"].as_str().unwrap()
        })
        .collect();
    assert_eq!(rows.len(), result.len());
    result
}
#[tokio::test]
async fn page_presets_and_forms_agree_with_pinned_ids_and_localized_descriptors() {
    let s = Site::new(true);
    let a = s.admin().await;
    let pin = include_str!("../wp-includes/view-config.php");
    let version = include_str!("../wp-includes/class-wp-view-config-data.php");
    let source = include_str!("../wp-includes/build/scripts/core-actions/index.php");
    assert!(version.contains("const LATEST_VERSION = 1;"));
    let config = read(&s, &a, "view-config?kind=postType&name=page").await;
    assert_eq!(config["version"], 1);
    assert_eq!(
        config["default_view"],
        json!({"type":"list","filters":[],"perPage":20,
        "sort":{"field":"title","direction":"asc"},"showLevels":true,"titleField":"title",
        "mediaField":"featured_media","fields":["author","status"]})
    );
    assert_eq!(
        config["default_layouts"]["table"]["layout"]["styles"]["author"]["align"],
        "start"
    );
    assert_eq!(config["default_layouts"]["grid"], json!({}));
    let views = config["view_list"].as_array().unwrap();
    assert_eq!(views.len(), 7);
    assert_eq!(views[0]["slug"], "all");
    let pages = pin
        .split_once("function _wp_get_entity_view_config_posttype_page(")
        .unwrap()
        .1
        .split_once("function _wp_get_entity_view_config_posttype_wp_block(")
        .unwrap()
        .0;
    for (i, (slug, status)) in [
        ("published", "publish"),
        ("future", "future"),
        ("drafts", "draft"),
        ("pending", "pending"),
        ("private", "private"),
        ("trash", "trash"),
    ]
    .iter()
    .enumerate()
    {
        let row = &views[i + 1];
        assert_eq!(row["slug"], *slug);
        assert!(
            pages.contains(&format!("'slug'  => '{slug}'"))
                && pages.contains(&format!("'value'    => '{status}'"))
        );
        assert_eq!(
            row["view"]["filters"],
            json!([{"field":"status","operator":"isAny","value":status,"isLocked":true}])
        );
    }
    let fields = read(&s, &a, "entity-fields?kind=postType&name=page").await;
    let actions = read(&s, &a, "entity-actions?kind=postType&name=page").await;
    for data in [&fields, &actions] {
        assert_eq!(data["script_modules"], json!([]));
        assert_eq!(data["kind"], "postType");
        assert_eq!(data["name"], "page");
    }
    let all = ids(&fields["fields"]);
    assert!(!all.contains("sticky") && !all.contains("excerpt") && all.contains("parent"));
    let title = by_id(&fields["fields"], "title");
    assert_eq!(title["label"], "Title");
    assert_eq!(title["enableHiding"], false);
    assert_eq!(title["origin"]["updatedBy"], json!([]));
    assert_eq!(by_id(&fields["fields"], "author")["type"], "integer");
    assert_eq!(
        by_id(&fields["fields"], "status")["elements"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    let action_ids = ids(&actions["actions"]);
    for id in [
        "order-pages",
        "view-post",
        "rename-post",
        "view-post-revisions",
        "move-to-trash",
        "restore",
        "permanently-delete",
    ] {
        assert!(source.contains(&format!("'post_type_supports/{id}'")) && action_ids.contains(id));
    }
    assert_eq!(
        by_id(&actions["actions"], "order-pages")["modalFocusOnMount"],
        "firstContentElement"
    );
    let projection = read(
        &s,
        &a,
        "view-config?kind=postType&name=page&_fields=version,default_view.perPage",
    )
    .await;
    assert_eq!(
        projection,
        json!({"version":1,"default_view":{"perPage":20}})
    );
    db::set(&s.db(), "WPLANG", "ja").unwrap();
    let fields = read(&s, &a, "entity-fields?kind=postType&name=page").await;
    assert_eq!(by_id(&fields["fields"], "title")["label"], "タイトル");
    let actions = read(&s, &a, "entity-actions?kind=postType&name=page").await;
    assert_eq!(
        by_id(&actions["actions"], "rename-post")["label"],
        "名前を変更"
    );
    let page = read(&s, &a, "view-config?kind=postType&name=page").await;
    assert_eq!(page["view_list"][3]["title"], "下書き");
    s.api(&a, "POST", "users/me", json!({"locale":"en_US"}))
        .await
        .expect(200);
    let actions = read(&s, &a, "entity-actions?kind=postType&name=page").await;
    assert_eq!(by_id(&actions["actions"], "rename-post")["label"], "Rename");
}

#[tokio::test]
async fn metadata_is_read_only_and_permissions_apply_to_each_entity_not_just_the_root() {
    let s = Site::new(true);
    let a = s.admin().await;
    let mut clients = vec![Client::default()];
    for role in ["subscriber", "contributor", "author", "editor"] {
        let password = auth::random();
        let login = format!("list-{role}");
        s.api(&a,"POST","users",json!({"username":login,"email":format!("{role}@example.test"),"roles":[role],"password":password})).await.expect(201);
        clients.push(s.login(&login, &password).await);
    }
    clients.push(a);
    let admin = clients.last().unwrap();
    for ep in PATHS {
        let opt = s.api(&clients[0], "OPTIONS", ep, Value::Null).await;
        let descriptor = opt.expect(200).json();
        assert!(opt.headers.get("allow").is_none());
        assert_eq!(descriptor["methods"], json!(["GET"]));
        for key in ["kind", "name"] {
            assert_eq!(descriptor["endpoints"][0]["args"][key]["required"], true);
        }
        for q in ["", "?kind=postType", "?name=page"] {
            s.api(admin, "GET", &format!("{ep}{q}"), Value::Null)
                .await
                .expect(400);
        }
        for q in [
            "kind=postType&name=pages",
            "kind=taxonomy&name=unknown",
            "kind=root&name=admin",
            "kind=bogus&name=post",
        ] {
            let reply = s.api(admin, "GET", &format!("{ep}?{q}"), Value::Null).await;
            assert!(
                reply.expect(404).json()["code"]
                    .as_str()
                    .unwrap()
                    .ends_with("_invalid_entity")
            );
        }
        s.api(
            admin,
            "POST",
            &format!("{ep}?kind=root&name=site"),
            json!({"title":"not a write"}),
        )
        .await
        .expect(404);
        s.api(admin, "GET", &format!("{ep}/unexpected"), Value::Null)
            .await
            .expect(404);
        for (kind, name, floor) in [
            ("postType", "post", 2),
            ("postType", "attachment", 3),
            ("postType", "page", 4),
            ("postType", "wp_block", 4),
            ("postType", "wp_navigation", 4),
            ("taxonomy", "category", 4),
            ("taxonomy", "post_tag", 4),
            ("root", "site", 5),
        ] {
            let path = format!("{ep}?kind={kind}&name={name}");
            for (rank, who) in clients.iter().enumerate() {
                let expected = if rank >= floor {
                    200
                } else if rank == 0 {
                    401
                } else {
                    403
                };
                let opt = s.api(who, "OPTIONS", &path, Value::Null).await;
                opt.expect(200);
                assert_eq!(
                    opt.headers.contains_key("allow"),
                    expected == 200,
                    "{rank} {path}"
                );
                let get = s.api(who, "GET", &path, Value::Null).await;
                let head = s.api(who, "HEAD", &path, Value::Null).await;
                assert_eq!(get.status, expected, "{rank} {path}");
                assert_eq!(get.headers.get("allow"), head.headers.get("allow"));
                assert!(head.bytes.is_empty() && head.status == expected);
                if expected == 200 {
                    assert_eq!(get.headers["allow"], "GET");
                    assert_eq!(get.json()["name"], name);
                } else {
                    assert_eq!(get.json()["code"], "rest_cannot_read");
                }
            }
        }
    }
    assert_ne!(read(&s, admin, "settings").await["title"], "not a write");
}

#[tokio::test]
async fn registered_types_media_patterns_and_site_identity_have_distinct_contracts() {
    let s = Site::new(true);
    let a = s.admin().await;
    let manifest: Value =
        serde_json::from_slice(include_bytes!("../docs/examples/library.json")).unwrap();
    for active in [false, true] {
        db::set(
            &s.db(),
            "_wpr_plugins_v1",
            &json!([{"active":active,"manifest":manifest}]).to_string(),
        )
        .unwrap();
        for (kind, name) in [("postType", "book"), ("taxonomy", "genre")] {
            for ep in PATHS {
                let res = s
                    .api(
                        &a,
                        "GET",
                        &format!("{ep}?kind={kind}&name={name}"),
                        Value::Null,
                    )
                    .await;
                res.expect(if active { 200 } else { 404 });
                if active && kind == "taxonomy" && ep != "view-config" {
                    let key = ep.strip_prefix("entity-").unwrap();
                    assert_eq!(res.json()[key], json!([]));
                }
            }
        }
    }
    for name in [
        "post",
        "page",
        "attachment",
        "wp_block",
        "wp_navigation",
        "book",
    ] {
        let config = read(&s, &a, &format!("view-config?kind=postType&name={name}")).await;
        let data = read(&s, &a, &format!("entity-fields?kind=postType&name={name}")).await;
        let fields = ids(&data["fields"]);
        let ops = read(&s, &a, &format!("entity-actions?kind=postType&name={name}")).await;
        let actions = ids(&ops["actions"]);
        assert!(actions.contains("rename-post") && fields.contains("title"));
        assert_eq!(actions.contains("move-to-trash"), name != "attachment");
        for item in config["form"]["fields"].as_array().unwrap() {
            let id = item
                .as_str()
                .unwrap_or_else(|| item["id"].as_str().unwrap());
            assert!(id == "revisions" || fields.contains(id), "{name}: {id}");
        }
        match name {
            "post" => assert!(fields.contains("sticky") && fields.contains("format")),
            "attachment" => assert!(
                fields.contains("alt_text")
                    && fields.contains("attached_to")
                    && !fields.contains("status")
            ),
            "wp_block" => {
                assert!(actions.contains("export-pattern") && fields.contains("sync-status"))
            }
            "wp_navigation" => {
                assert!(!fields.contains("status") && !actions.contains("view-post"))
            }
            "book" => assert!(
                fields.contains("excerpt")
                    && !fields.contains("sticky")
                    && !fields.contains("isbn")
            ),
            _ => {}
        }
    }
    let form = read(&s, &a, "view-config?kind=root&name=site").await;
    assert_eq!(
        form["form"]["fields"],
        json!(["title", "description", "site_logo", "site_icon"])
    );
    let site = read(&s, &a, "entity-fields?kind=root&name=site").await;
    assert_eq!(
        ids(&site["fields"]),
        BTreeSet::from(["title", "description", "site_logo", "site_icon"])
    );
    assert_eq!(by_id(&site["fields"], "site_icon")["type"], "media");
    assert_eq!(
        read(&s, &a, "entity-actions?kind=root&name=site").await["actions"],
        json!([])
    );
}

#[tokio::test]
async fn metadata_cannot_shadow_preexisting_native_routes_including_disabled_plugins() {
    let s = Site::new(true);
    let a = s.admin().await;
    for ep in PATHS {
        db::set(&s.db(), "_wpr_plugins_v1", "[]").unwrap();
        let manifest = json!({"api_version":1,"id":"legacy","name":"Legacy","version":"1.0.0","post_types":{(ep):"Legacy records"}});
        let error =
            extensions::install(&s.db(), &serde_json::to_vec(&manifest).unwrap()).unwrap_err();
        assert_eq!(error.0.as_u16(), 409);
        for active in [false, true] {
            db::set(
                &s.db(),
                "_wpr_plugins_v1",
                &json!([{"active":active,"manifest":manifest}]).to_string(),
            )
            .unwrap();
            let index = read(&s, &a, "?context=help").await;
            for path in PATHS {
                assert_eq!(
                    index["routes"].get(format!("/wp/v2/{path}")).is_some(),
                    active && ep == path
                );
                let res = s.api(&a, "GET", path, Value::Null).await;
                if active && ep == path {
                    assert!(res.expect(200).json().is_array());
                } else {
                    res.expect(404);
                }
            }
        }
    }
}
