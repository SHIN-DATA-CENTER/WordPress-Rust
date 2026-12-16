mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};

#[tokio::test]
async fn all_seven_get_paths_match_discovery_including_item_keys_and_search_paging() {
    let site = Site::new(false);
    let guest = Client::default();
    let index = site
        .visit("/wp-json/?context=help")
        .await
        .expect(200)
        .json();
    let namespace = site
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    let brief = site.visit("/wp-json/wp/v2").await.expect(200).json();
    for (path, pattern, title) in [
        ("types", "types", "type"),
        ("types/post", r"types/(?P<type>[\w-]+)", "type"),
        ("taxonomies", "taxonomies", "taxonomy"),
        (
            "taxonomies/post_tag",
            r"taxonomies/(?P<taxonomy>[\w-]+)",
            "taxonomy",
        ),
        ("statuses", "statuses", "status"),
        ("statuses/publish", r"statuses/(?P<status>[\w-]+)", "status"),
        ("search", "search", "search-result"),
    ] {
        let key = format!("/wp/v2/{pattern}");
        let options = site.api(&guest, "OPTIONS", path, Value::Null).await;
        let desc = options.expect(200).json();
        assert_eq!(options.headers["allow"], "GET");
        assert_eq!(desc, index["routes"][&key], "{path}");
        assert_eq!(desc, namespace["routes"][&key]);
        assert!(brief["routes"][&key].get("schema").is_none());
        assert_eq!(desc["methods"], json!(["GET"]));
        assert_eq!(desc["schema"]["title"], title);
        if path.contains('/') {
            assert_eq!(desc["endpoints"][0]["args"][title]["required"], true);
        }
        let get = site.api(&guest, "GET", path, Value::Null).await;
        assert_eq!(get.expect(200).headers["allow"], "GET");
        let head = site.api(&guest, "HEAD", path, Value::Null).await;
        assert_eq!(head.expect(200).headers["allow"], "GET");
        assert!(head.bytes.is_empty());
        site.api(&guest, "POST", path, json!({})).await.expect(404);
        site.api(
            &guest,
            "GET",
            &format!("{path}?context=unexpected"),
            Value::Null,
        )
        .await
        .expect(400);
    }
    for bad in [
        "search/8",
        "types/page/1",
        "taxonomies/name/child",
        "statuses/a.b",
    ] {
        site.api(&guest, "GET", bad, Value::Null).await.expect(404);
        let out = site.api(&guest, "OPTIONS", bad, Value::Null).await;
        assert_eq!(out.expect(200).json(), json!([]));
        assert!(!out.headers.contains_key("allow"));
    }
    let args = &index["routes"]["/wp/v2/search"]["endpoints"][0]["args"];
    assert_eq!(args["context"]["enum"], json!(["view", "embed"]));
    assert_eq!(args["per_page"]["maximum"], 100);
    assert_eq!(args["type"]["enum"], json!(["post", "term", "post-format"]));
    let hits = site
        .api(
            &guest,
            "GET",
            "search?type=post&subtype=post&include=1&per_page=1&_fields=id,title",
            Value::Null,
        )
        .await;
    assert_eq!(hits.expect(200).headers["x-wp-total"], "1");
    assert_eq!(hits.json(), json!([{"id":1,"title":"Hello world!"}]));
    site.api(
        &guest,
        "GET",
        "search?type=post&subtype=category",
        Value::Null,
    )
    .await
    .expect(400);
}

#[tokio::test]
async fn keyed_collections_support_projection_type_filters_links_and_terse_embed_context() {
    let s = Site::new(true);
    let g = Client::default();
    let projected = s
        .api(
            &g,
            "GET",
            "types?_fields=post.name,page.rest_base",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(
        projected,
        json!({"post":{"name":"Posts"},"page":{"rest_base":"pages"}})
    );
    let page = s
        .api(&g, "GET", "types/page?context=embed", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(page["icon"], "dashicons-admin-page");
    assert_eq!(page["rest_base"], "pages");
    assert_eq!(
        page["_links"]["wp:items"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/pages")
    );
    for key in [
        "description",
        "hierarchical",
        "taxonomies",
        "supports",
        "labels",
        "capabilities",
        "meta_fields",
        "wpr_templates",
    ] {
        assert!(page.get(key).is_none(), "{key}");
    }
    let taxes = s
        .api(&g, "GET", "taxonomies?type=post", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(taxes.as_object().unwrap().len(), 2);
    let tags = &taxes["post_tag"];
    assert_eq!(
        tags["_links"]["collection"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/taxonomies")
    );
    assert_eq!(
        tags["_links"]["wp:items"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/tags")
    );
    assert_eq!(tags["types"], json!(["post"]));
    assert!(tags.get("visibility").is_none());
    for unknown in ["page", "posts", "not-installed"] {
        assert_eq!(
            s.api(
                &g,
                "GET",
                &format!("taxonomies?type={unknown}"),
                Value::Null
            )
            .await
            .expect(200)
            .json(),
            json!({})
        );
    }
    let brief = s
        .api(&g, "GET", "taxonomies/category?context=embed", Value::Null)
        .await
        .expect(200)
        .json();
    assert!(brief.get("types").is_none());
    assert_eq!(brief["slug"], "category");
    for (path, code) in [
        ("types/ghost", "rest_type_invalid"),
        ("statuses/absent", "rest_status_invalid"),
        ("taxonomies/absent", "rest_taxonomy_invalid"),
    ] {
        assert_eq!(
            s.api(&g, "GET", path, Value::Null).await.expect(404).json()["code"],
            code
        );
        let options = s.api(&g, "OPTIONS", path, Value::Null).await;
        assert_eq!(options.status, 200);
        assert!(!options.headers.contains_key("allow"));
    }
}

#[tokio::test]
async fn edit_scope_and_status_visibility_follow_the_requesting_identity() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let db = s.db();
    let mut actors = vec![("guest", Client::default())];
    for role in ["subscriber", "contributor", "author", "editor"] {
        db.execute(
            "INSERT INTO wp_users(user_login,user_pass,user_email,user_nicename,display_name,role)
         SELECT ?1,user_pass,?1||'@example.test',?1,?1,?1 FROM wp_users WHERE ID=1",
            [role],
        )
        .unwrap();
        actors.push((role, s.login(role, &s.password).await));
    }
    actors.push(("administrator", admin));
    for (name, a) in actors {
        let writer = !matches!(name, "guest" | "subscriber");
        let editor = matches!(name, "editor" | "administrator");
        let upload = editor || name == "author";
        let denied = if name == "guest" { 401 } else { 403 };
        for (ep, can) in [
            ("types?context=edit", writer),
            ("types/post?context=edit", writer),
            ("types/page?context=edit", editor),
            ("types/attachment?context=edit", upload),
            ("taxonomies?context=edit", writer),
            ("taxonomies/category?context=edit", writer),
            ("statuses?context=edit", writer),
            ("statuses/draft", writer),
            ("statuses/inherit", false),
            ("statuses/trash", writer),
            ("statuses/publish", true),
        ] {
            let options = s.api(&a, "OPTIONS", ep, Value::Null).await;
            assert_eq!(
                options.expect(200).headers.contains_key("allow"),
                can,
                "{ep} {name}"
            );
            let got = s.api(&a, "GET", ep, Value::Null).await;
            assert_eq!(got.status, if can { 200 } else { denied }, "{ep} {name}");
        }
        let visible = s
            .api(&a, "GET", "statuses", Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(
            visible.as_object().unwrap().len(),
            if writer { 6 } else { 1 }
        );
        assert_eq!(visible["publish"]["public"], true);
        assert!(visible["publish"].get("protected").is_none());
        assert_eq!(
            visible["publish"]["_links"]["archives"][0]["href"],
            format!("{BASE}/wp-json/wp/v2/posts")
        );
        if !writer {
            continue;
        }
        let edit = s
            .api(&a, "GET", "types?context=edit", Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(edit.get("page").is_some(), editor);
        assert_eq!(edit.get("attachment").is_some(), upload);
        assert_eq!(edit.get("wp_navigation").is_some(), editor);
        assert_eq!(edit["post"]["supports"]["revisions"], true);
        assert_eq!(edit["post"]["labels"]["singular_name"], "Post");
        assert_eq!(edit["post"]["visibility"]["show_ui"], true);
        let statuses = s
            .api(&a, "GET", "statuses?context=edit", Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(statuses["draft"]["protected"], true);
        assert_eq!(statuses["pending"]["date_floating"], true);
        assert_eq!(statuses["draft"]["date_floating"], true);
        assert_eq!(statuses["publish"]["date_floating"], false);
        assert_eq!(statuses["trash"]["show_in_list"], false);
        assert_eq!(statuses["private"]["private"], true);
        assert_eq!(
            statuses["draft"]["_links"]["archives"][0]["href"],
            format!("{BASE}/wp-json/wp/v2/posts?status=draft")
        );
        assert!(statuses.get("inherit").is_none());
        let tag=s.api(&a,"GET","taxonomies/post_tag?context=edit&_fields=labels.singular_name,capabilities.assign_terms",Value::Null).await.expect(200).json();
        assert_eq!(
            tag,
            json!({"labels":{"singular_name":"Tag"},"capabilities":{"assign_terms":"edit_posts"}})
        );
    }
}
