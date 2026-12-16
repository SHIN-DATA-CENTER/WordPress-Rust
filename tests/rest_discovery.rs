mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};

#[tokio::test]
async fn index_and_options_identify_collection_item_and_history_separately() {
    let s = Site::new(true);
    let guest = Client::default();
    let index = s.visit("/wp-json/").await.expect(200).json();
    let help = s
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    for (base, kind, own, other) in [
        ("posts", "post", "categories", "parent"),
        ("pages", "page", "parent", "categories"),
    ] {
        let route = format!("/wp/v2/{base}");
        let summary = &index["routes"][&route];
        assert_eq!(summary["methods"], json!(["GET", "POST"]));
        assert!(summary.get("schema").is_none());
        assert_eq!(
            summary["_links"]["self"][0]["href"],
            format!("{BASE}/wp-json{route}")
        );
        let options = s.api(&guest, "OPTIONS", base, Value::Null).await;
        let detail = options.expect(200).json();
        assert_eq!(detail, help["routes"][&route]);
        assert_eq!(detail["endpoints"][0]["methods"], json!(["GET"]));
        assert_eq!(detail["endpoints"][1]["methods"], json!(["POST"]));
        let args = &detail["endpoints"][0]["args"];
        assert_eq!(args["per_page"]["default"], 10);
        assert_eq!(args["per_page"]["maximum"], 100);
        assert_eq!(args["context"]["default"], "view");
        assert_eq!(args["status"]["default"], "publish");
        let schema = &detail["schema"];
        assert_eq!(schema["title"], kind);
        assert_eq!(schema["properties"]["id"]["readonly"], true);
        assert!(schema["properties"][own].is_object());
        assert!(schema["properties"].get(other).is_none());
        assert!(schema["properties"].get("password").is_none());
        let item = format!(r"{route}/(?P<id>[\d]+)");
        let describe = s
            .api(&guest, "OPTIONS", &format!("{base}/123"), Value::Null)
            .await;
        let schema = describe.expect(200).json();
        assert_eq!(schema, help["routes"][&item]);
        assert_eq!(
            schema["endpoints"][1]["methods"],
            json!(["POST", "PUT", "PATCH"])
        );
        assert_eq!(schema["endpoints"][2]["args"]["force"]["default"], false);
        assert!(!describe.headers.contains_key("allow"));
        let history = format!(r"{route}/(?P<parent>[\d]+)/revisions");
        assert_eq!(index["routes"][history]["methods"], json!(["GET"]));
        let autosaves = format!("{item}/autosaves");
        assert_eq!(
            index["routes"][autosaves]["methods"],
            json!(["GET", "POST"])
        );
    }
    let opts = s
        .request(
            &guest,
            "OPTIONS",
            "/?rest_route=/wp/v2/posts&_fields=methods,schema.title",
            &[],
            vec![],
        )
        .await;
    assert_eq!(
        opts.expect(200).json(),
        json!({"methods":["GET","POST"],"schema":{"title":"post"}})
    );
    for bad in [
        "posts/one",
        "pages/1/invalid",
        "posts/3/revisions/1/invalid",
    ] {
        let res = s.api(&guest, "OPTIONS", bad, Value::Null).await;
        assert_eq!(res.expect(200).json(), json!([]));
        assert!(!res.headers.contains_key("allow"));
    }
}

#[tokio::test]
async fn taxonomy_filters_explain_both_forms_without_widening_writes() {
    let site = Site::new(true);
    let guest = Client::default();
    let options = site
        .api(&guest, "OPTIONS", "posts", Value::Null)
        .await
        .expect(200)
        .json();
    let index = site.visit("/wp-json/").await.expect(200).json();
    let args = &options["endpoints"][0]["args"];
    for (key, hierarchical) in [("categories", true), ("tags", false)] {
        for exclude in [false, true] {
            let filter = if exclude {
                format!("{key}_exclude")
            } else {
                key.to_string()
            };
            let schema = &args[&filter];
            assert_eq!(
                schema,
                &index["routes"]["/wp/v2/posts"]["endpoints"][0]["args"][&filter]
            );
            assert_eq!(schema["type"], json!(["object", "array"]));
            assert_eq!(schema["oneOf"][0]["items"]["type"], "integer");
            let object = &schema["oneOf"][1];
            assert_eq!(object["type"], "object");
            assert_eq!(object["additionalProperties"], false);
            let props = &object["properties"];
            assert_eq!(props["terms"]["default"], json!([]));
            assert_eq!(props["terms"]["items"]["type"], "integer");
            assert_eq!(props.get("include_children").is_some(), hierarchical);
            if hierarchical {
                assert_eq!(props["include_children"]["default"], false)
            }
            if exclude {
                assert!(props.get("operator").is_none());
            } else {
                assert_eq!(props["operator"]["enum"], json!(["AND", "OR"]));
                assert_eq!(props["operator"]["default"], "OR");
            }
        }
        for write in [
            &options["endpoints"][1]["args"],
            &options["schema"]["properties"],
        ] {
            assert_eq!(write[key]["type"], "array");
            assert!(write[key].get("oneOf").is_none());
            assert!(write.get(format!("{key}_exclude")).is_none());
        }
    }
    let pages = site
        .api(&guest, "OPTIONS", "pages", Value::Null)
        .await
        .expect(200)
        .json();
    assert!(pages["endpoints"][0]["args"].get("categories").is_none());
}

#[tokio::test]
async fn allow_reflects_real_user_context_not_an_unconditional_method_list() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let guest = Client::default();
    let mut no_nonce = admin.clone();
    no_nonce.nonce.clear();
    let passwd = wordpress_rust::auth::random();
    s.api(&admin,"POST","users", json!({"username":"helper","email":"helper@example.test","password":passwd,"roles":["contributor"]})).await.expect(201);
    let helper = s.login("helper", &passwd).await;
    let create = s
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Available", "status":"publish"}),
        )
        .await;
    create.expect(201);
    assert_eq!(create.headers["allow"], "GET, POST");
    s.api(&helper, "POST", "posts", json!({"title":"Not public"}))
        .await
        .expect(201);
    for method in ["OPTIONS", "GET", "HEAD"] {
        for actor in [&guest, &no_nonce] {
            let collection = s.api(actor, method, "posts", Value::Null).await;
            collection.expect(200);
            assert_eq!(collection.headers["allow"], "GET");
            let item = s.api(actor, method, "posts/1", Value::Null).await;
            assert_eq!(item.expect(200).headers["allow"], "GET");
            if method == "HEAD" {
                assert!(item.bytes.is_empty());
            }
        }
        for (actor, resource, allow) in [
            (&admin, "posts/1", "GET, POST, PUT, PATCH, DELETE"),
            (&helper, "posts/1", "GET"),
            (&helper, "posts/2", "GET, POST, PUT, PATCH, DELETE"),
            (&helper, "posts", "GET, POST"),
            (&helper, "pages", "GET"),
            (&admin, "pages", "GET, POST"),
        ] {
            let response = s.api(actor, method, resource, Value::Null).await;
            assert_eq!(response.expect(200).headers["allow"], allow);
        }
    }
    for path in [
        "posts/2",
        "posts?context=edit",
        "posts/1?context=edit",
        "posts/1/revisions",
    ] {
        let response = s.api(&guest, "OPTIONS", path, Value::Null).await;
        assert!(!response.expect(200).headers.contains_key("allow"));
        assert!(!response.text().contains("Not public"));
    }
    let envelope = s
        .api(&guest, "GET", "posts?_envelope=1&_fields=id", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(envelope["headers"]["Allow"], "GET");
    assert_eq!(envelope["body"], json!([{"id":1}]));
    s.api(&guest, "GET", "posts/2", Value::Null)
        .await
        .expect(404);
    s.api(
        &helper,
        "PATCH",
        "posts/1",
        json!({"title":"Cannot change"}),
    )
    .await
    .expect(403);
    let draft = s
        .api(
            &helper,
            "POST",
            "posts/2/autosaves",
            json!({"title":"Helper copy"}),
        )
        .await
        .expect(201)
        .json();
    let draft_route = format!("posts/2/autosaves/{}", draft["id"]);
    // Even an administrator does not own the contributor's private autosave.
    let hidden = s.api(&admin, "OPTIONS", &draft_route, Value::Null).await;
    assert!(!hidden.expect(200).headers.contains_key("allow"));
    let own = s.api(&helper, "OPTIONS", &draft_route, Value::Null).await;
    assert_eq!(own.expect(200).headers["allow"], "GET, DELETE");
    s.api(&helper, "DELETE", &draft_route, Value::Null)
        .await
        .expect(200);
}

#[tokio::test]
async fn permanent_revision_deletion_requires_force_and_edit_permission() {
    let site = Site::new(true);
    let admin = site.admin().await;
    site.api(&admin, "POST", "pages", json!({"title":"Original page"}))
        .await
        .expect(201);
    site.api(&admin, "PATCH", "pages/1", json!({"title":"New page"}))
        .await
        .expect(200);
    let path = "pages/1/revisions/1";
    let options = site
        .api(&admin, "OPTIONS", path, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(options["endpoints"][1]["args"]["force"]["default"], false);
    for suffix in ["", "?force=false"] {
        let reply = site
            .api(&admin, "DELETE", &format!("{path}{suffix}"), Value::Null)
            .await;
        assert_eq!(reply.expect(501).json()["code"], "rest_trash_not_supported");
    }
    let force = format!("{path}?force=true");
    site.api(&Client::default(), "DELETE", &force, Value::Null)
        .await
        .expect(401);
    site.api(&admin, "GET", path, Value::Null).await.expect(200);
    let deleted = site
        .api(&admin, "DELETE", &force, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["previous"]["title"]["raw"], "Original page");
    site.api(&admin, "GET", path, Value::Null).await.expect(404);
}

#[tokio::test]
async fn unregistered_methods_cannot_mutate_posts_or_history() {
    let s = Site::new(true);
    let admin = s.admin().await;
    for method in ["PUT", "PATCH", "DELETE"] {
        s.api(&admin, method, "posts", json!({"title":"Should not exist"}))
            .await
            .expect(404);
    }
    s.api(
        &admin,
        "POST",
        "posts?_method=PATCH",
        json!({"title":"Still not created"}),
    )
    .await
    .expect(404);
    assert_eq!(
        s.api(&admin, "GET", "posts?status=any", Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    s.api(&admin, "POST", "posts", json!({"title":"First"}))
        .await
        .expect(201);
    s.api(&admin, "PUT", "posts/1", json!({"title":"Second"}))
        .await
        .expect(200);
    for (path, expected) in [
        ("posts/1/revisions", "GET"),
        ("posts/1/revisions/1", "GET, DELETE"),
        ("posts/1/autosaves", "GET, POST"),
    ] {
        let r = s.api(&admin, "OPTIONS", path, Value::Null).await;
        assert_eq!(r.expect(200).headers["allow"], expected);
    }
    s.api(
        &admin,
        "PATCH",
        "posts/1/autosaves",
        json!({"title":"Not an autosave"}),
    )
    .await
    .expect(404);
    s.api(&admin, "DELETE", "posts/1/revisions/1/restore", Value::Null)
        .await
        .expect(404);
    let old = s
        .api(&admin, "GET", "posts/1/revisions/1", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(old["title"]["raw"], "First");
    let current = s
        .api(&admin, "GET", "posts/1", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(current["title"]["raw"], Value::Null);
    assert_eq!(current["title"]["rendered"], "Second");
}

#[tokio::test]
async fn empty_fields_is_an_unfiltered_response_not_an_empty_object() {
    let s = Site::new(true);
    let admin = s.admin().await;
    s.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"A post","status":"publish"}),
    )
    .await
    .expect(201);
    for route in ["posts", "posts/1", "pages", "types/post"] {
        let url = format!("/wp-json/wp/v2/{route}");
        let base = s.visit(&url).await.expect(200).json();
        for query in ["?_fields=", "?_fields=%20,%20"] {
            assert_eq!(
                s.visit(&format!("{url}{query}")).await.expect(200).json(),
                base
            );
        }
    }
}

#[tokio::test]
async fn navigation_and_pattern_discovery_respect_editor_only_content_and_history() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let index = site
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    for (ep, kind) in [("blocks", "wp_block"), ("navigation", "wp_navigation")] {
        let path = format!("/wp/v2/{ep}");
        let shape = &index["routes"][&path];
        let options = site.api(&guest, "OPTIONS", ep, Value::Null).await;
        assert_eq!(options.expect(200).json(), *shape);
        assert!(!options.headers.contains_key("allow"));
        assert_eq!(shape["methods"], json!(["GET", "POST"]));
        assert_eq!(shape["schema"]["title"], kind);
        assert_eq!(shape["endpoints"][1]["allow_batch"]["v1"], true);
        let sync = "wp_pattern_sync_status";
        if ep == "blocks" {
            assert_eq!(shape["schema"]["properties"][sync]["readonly"], true);
            assert_eq!(
                shape["endpoints"][1]["args"]["meta"]["properties"][sync]["enum"],
                json!(["partial", "unsynced", null])
            );
        } else {
            assert!(!shape.to_string().contains(sync))
        }
        site.api(&guest, "GET", ep, Value::Null).await.expect(401);
        assert_eq!(
            site.api(&admin, "OPTIONS", ep, Value::Null)
                .await
                .expect(200)
                .headers["allow"],
            "GET, POST"
        );
        let create = site
            .api(
                &admin,
                "POST",
                ep,
                json!({"title":"Editorial","status":"publish",
          "content":"<!-- wp:paragraph --><p>Saved view</p><!-- /wp:paragraph -->"}),
            )
            .await;
        let row = create.expect(201).json();
        assert_eq!(create.headers["allow"], "GET, POST");
        let item = format!("{ep}/{}", row["id"]);
        site.api(&guest, "GET", &item, Value::Null)
            .await
            .expect(404);
        for (suffix, shape, methods) in [
            ("", r"/(?P<id>[\d]+)", "GET, POST, PUT, PATCH, DELETE"),
            ("/autosaves", r"/(?P<id>[\d]+)/autosaves", "GET, POST"),
            ("/revisions", r"/(?P<parent>[\d]+)/revisions", "GET"),
        ] {
            let route = format!("{item}{suffix}");
            let key = format!("{path}{shape}");
            let untrusted = site.api(&guest, "OPTIONS", &route, Value::Null).await;
            assert!(!untrusted.headers.contains_key("allow"));
            let authorized = site.api(&admin, "OPTIONS", &route, Value::Null).await;
            assert_eq!(authorized.expect(200).json(), index["routes"][key]);
            assert_eq!(authorized.headers["allow"], methods);
            assert_eq!(authorized.text().contains("allow_batch"), suffix.is_empty());
        }
        let saved = site
            .api(
                &admin,
                "POST",
                &format!("{item}/autosaves"),
                json!({
            "version":row["version"],"autosave_id":0,"title":"Work in progress"}),
            )
            .await
            .expect(201)
            .json();
        let working = format!("{item}/autosaves/{}", saved["id"]);
        assert_eq!(
            site.api(&admin, "GET", &working, Value::Null)
                .await
                .expect(200)
                .json()["title"]["raw"],
            "Work in progress"
        );
        let edit=site.api(&admin,"PATCH",&item,json!({"version":row["version"],"autosave_id":saved["id"],"title":"Published edit"})).await.expect(200).json();
        assert_eq!(edit["title"]["raw"], "Published edit");
        let previous = site
            .api(&admin, "GET", &format!("{item}/revisions"), Value::Null)
            .await
            .expect(200)
            .json();
        let restore = format!("{item}/revisions/{}/restore", previous[0]["id"]);
        assert_eq!(
            site.api(&admin, "OPTIONS", &restore, Value::Null)
                .await
                .expect(200)
                .headers["allow"],
            "POST"
        );
        assert_eq!(
            site.api(&admin, "POST", &restore, json!({"version":edit["version"]}))
                .await
                .expect(200)
                .json()["title"]["raw"],
            "Editorial"
        );
        let wrong = site
            .api(&admin, "OPTIONS", &format!("{item}/unrelated"), Value::Null)
            .await;
        assert_eq!(wrong.expect(200).json(), json!([]));
        assert!(!wrong.headers.contains_key("allow"));
        site.api(&admin, "DELETE", ep, Value::Null)
            .await
            .expect(404);
    }
}
