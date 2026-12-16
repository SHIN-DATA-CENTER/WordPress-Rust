mod common;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{BASE, Client, Reply, Site};
use serde_json::{Value, json};

const PATH: &str = "/wp-json/batch/v1";
async fn submit(site: &Site, actor: &Client, body: Value) -> Reply {
    site.request(
        actor,
        "POST",
        PATH,
        &[("content-type", "application/json")],
        body.to_string().into_bytes(),
    )
    .await
}
fn statuses(value: &Value) -> Vec<u64> {
    value["responses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["status"].as_u64().unwrap_or_default())
        .collect()
}
fn posts(site: &Site) -> i64 {
    site.db()
        .query_row(
            "SELECT COUNT(*) FROM wp_posts WHERE post_type IN ('post','page')",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn discovery_and_ordered_receipts_match_the_offered_core_subset() {
    let site = Site::new(true);
    let guest = Client::default();
    let info = site.visit("/wp-json/").await.expect(200).json();
    let route = &info["routes"]["/batch/v1"];
    assert_eq!(route["endpoints"][0]["args"]["requests"]["maxItems"], 25);
    let opts = site.request(&guest, "OPTIONS", PATH, &[], vec![]).await;
    assert_eq!(opts.expect(200).json(), *route);
    assert_eq!(opts.headers["allow"], "POST");
    let ns = site.visit("/wp-json/wp/v2").await.expect(200).json();
    assert!(ns["routes"].get("/batch/v1").is_none());
    for ep in ["posts", "pages", "categories", "tags"] {
        for suffix in ["", r"/(?P<id>[\d]+)"] {
            let block = &info["routes"][&format!("/wp/v2/{ep}{suffix}")];
            assert_eq!(block["endpoints"][1]["allow_batch"]["v1"], true);
            assert!(block["endpoints"][0].get("allow_batch").is_none());
        }
    }
    let admin = site.admin().await;
    let reply=submit(&site,&admin,json!({"requests":[
        {"path":"/wp/v2/categories","headers":{"Content-Type":["application/json"]},"body":{"name":"Theory"}},
        {"path":"/wp/v2/tags/","body":{"name":"Archive"}},
        {"path":"/wp/v2/posts","body":{"title":{"raw":"Post one"},"status":"publish","categories":[2],"tags":[3]}},
        {"path":"/wp/v2/pages","body":{"title":"About","status":"publish"}},
        {"path":"/wp/v2/posts/1","method":"PATCH","body":{"title":"Post two","version":1}},
        {"path":"/wp/v2/pages/2","method":"PUT","body":{"title":"Contact","version":1}},
        {"path":"/wp/v2/categories/2","method":"PUT","body":{"name":"Practice"}},
        {"path":"/wp/v2/tags/3?force=true","method":"DELETE"},
        {"path":"/wp/v2/pages/2","method":"DELETE","body":{"version":2}}
    ]})).await;
    let value = reply.expect(207).json();
    assert_eq!(
        statuses(&value),
        [201, 201, 201, 201, 200, 200, 200, 200, 200],
        "{value}"
    );
    let results = &value["responses"];
    assert_eq!(
        results[2]["headers"]["Location"],
        format!("{BASE}/wp-json/wp/v2/posts/1")
    );
    assert_eq!(results[2]["body"]["tags"], json!([3]));
    assert_eq!(results[4]["body"]["title"]["raw"], "Post two");
    assert_eq!(results[6]["body"]["name"], "Practice");
    assert_eq!(results[7]["body"]["deleted"], true);
    assert_eq!(results[8]["body"]["status"], "trash");
    assert!(
        site.visit("/post-one/")
            .await
            .expect(200)
            .text()
            .contains("Post two")
    );
    assert_eq!(posts(&site), 2);
}

#[tokio::test]
async fn strict_preflight_keeps_valid_entries_null_but_normal_runs_allowed_entries() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let mut data = json!({"validation":"require-all-validate","requests":[
        {"path":"/wp/v2/posts","body":{"title":"Ready"}},
        {"path":"/wp/v2/categories","body":{"description":"No name"}},
        {"path":"/wp/v2/posts","body":{"title":"Later","status":"unknown"}},
        {"path":"/wp/v2/pages","body":{"title":{"title":"not raw"}}},
        {"path":"/wp/v2/posts","body":{"title":"Another"}},
        {"path":"/wp/v2/users","body":{"name":"Not handled"}},
        {"path":"/wp/v2/pages/1","method":"DELETE","body":{"force":true,"version":0}}
    ]});
    let strict = submit(&site, &admin, data.clone()).await.expect(207).json();
    assert_eq!(strict["failed"], "validation");
    assert_eq!(statuses(&strict), [0, 400, 400, 400, 0, 400, 400]);
    assert!(strict["responses"][0].is_null());
    assert_eq!(
        strict["responses"][5]["body"]["code"],
        "rest_batch_not_allowed"
    );
    assert_eq!(posts(&site), 0);
    data["validation"] = json!("normal");
    let normal = submit(&site, &admin, data).await.expect(207).json();
    assert_eq!(statuses(&normal), [201, 400, 400, 400, 201, 400, 400]);
    assert!(normal.get("failed").is_none());
    assert_eq!(posts(&site), 2);
}

#[tokio::test]
async fn strict_execution_retains_individual_authorization_and_compare_and_swap() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let password = wordpress_rust::auth::random();
    site.api(&admin,"POST","users",json!({"username":"writer","email":"writer@example.test","password":password,"roles":["contributor"]})).await.expect(201);
    let author = site.login("writer", &password).await;
    let data = json!({"validation":"require-all-validate","requests":[
        {"path":"/wp/v2/posts","body":{"title":"Draft"}},
        {"path":"/wp/v2/pages","body":{"title":"Denied"}},
        {"path":"/wp/v2/categories","body":{"name":"Denied"}},
        {"path":"/wp/v2/posts/1","body":{"status":"publish"}},
        {"path":"/wp/v2/posts/1","body":{"version":1,"title":"Updated"}},
        {"path":"/wp/v2/posts/1","method":"DELETE","body":{"version":1}},
        {"path":"/wp/v2/posts/99","method":"PATCH","body":{"title":"Missing"}}
    ]});
    submit(&site, &Client::default(), data.clone())
        .await
        .expect(401);
    submit(
        &site,
        &Client {
            cookie: admin.cookie.clone(),
            ..Client::default()
        },
        data.clone(),
    )
    .await
    .expect(403);
    assert_eq!(posts(&site), 0);
    let value = submit(&site, &author, data).await.expect(207).json();
    assert_eq!(
        statuses(&value),
        [201, 403, 403, 403, 200, 409, 404],
        "{value}"
    );
    assert!(value.get("failed").is_none());
    assert_eq!(posts(&site), 1);
    let saved = site
        .api(&author, "GET", "posts/1?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(saved["title"]["raw"], "Updated");
    assert_eq!(saved["status"], "draft");
    assert_eq!(saved["version"], 2);
}

#[tokio::test]
async fn rejects_malformed_batches_before_writing_and_restricts_the_routing_boundary() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let valid = json!({"path":"/wp/v2/posts","body":{"title":"A post"}});
    for bad in [
        json!({}),
        json!({"requests":42}),
        json!({"requests":vec![valid.clone();26]}),
        json!({"validation":"different","requests":[valid.clone()]}),
        json!({"validate":"require-all-validate","requests":[valid.clone()]}),
        json!({"requests":[valid.clone(),{"method":"GET","path":"/wp/v2/posts"}]}),
        json!({"requests":[valid.clone(),{"path":"/wp/v2/posts","body":[]}]}),
        json!({"requests":[valid.clone(),{"path":false}]}),
    ] {
        submit(&site, &admin, bad).await.expect(400);
    }
    let huge =
        json!({"requests":[{"path":"/wp/v2/posts","body":{"content":"x".repeat(2*1024*1024)}}]});
    submit(&site, &admin, huge).await.expect(413);
    let data = json!({"requests":[
        {"path":"/sites/other/wp-json/wp/v2/posts","body":{"title":"Cross-site"}},
        {"path":"https://example.test/wp/v2/posts","body":{"title":"Must be internal"}},
        {"path":"/batch/v1","body":{"requests":[]}},
        {"path":"/wp/v2/posts/1?force=false&force=true","method":"DELETE"},
        {"path":"/wp/v2/posts/1?force=false","method":"DELETE","body":{"force":true}},
        {"path":"/wp/v2/posts","headers":{"X-WP-Nonce":"fixture"},"body":{"title":"Unaudited"}},
        {"path":"/wp/v2/posts","headers":{"Authorization":"unused"},"body":{"title":"Not sent"}},
        {"path":"/wp/v2/posts?_method=PUT","body":{"title":"Override"}},
        {"path":"/wp/v2/plugins/placeholder","body":{"status":"active"}},
        {"path":"/wp/v2/posts","body":{"title":"No credentials","password":"sensitive-value"}},
        {"path":"/wp/v2/posts/2/revisions","body":{"title":"History"}},
        {"path":"/wp/v2/network/sites","body":{"name":"Unrelated"}}
    ]});
    let body = submit(&site, &admin, data).await.expect(207).json();
    assert_eq!(statuses(&body), [400; 12]);
    assert!(!body.to_string().contains("sensitive-value"));
    assert_eq!(posts(&site), 0);
}

#[tokio::test]
async fn supports_application_identity_and_enveloped_rest_route_with_real_outer_status() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let key = site
        .api(
            &admin,
            "POST",
            "users/me/application-passwords",
            json!({"name":"Batch integration"}),
        )
        .await
        .expect(201)
        .json();
    let token = key["password"].as_str().unwrap();
    let basic = Client {
        basic: format!("Basic {}", STANDARD.encode(format!("admin:{token}"))),
        ..Default::default()
    };
    let request = json!({"requests":[{"path":"/wp/v2/posts","body":{"title":"One"}},{"path":"/wp/v2/tags","body":{"name":"Tagged"}}]});
    let response = site
        .request(
            &basic,
            "POST",
            "/?rest_route=/batch/v1&_envelope=1",
            &[("content-type", "application/json")],
            request.to_string().into_bytes(),
        )
        .await;
    let value = response.expect(200).json();
    assert_eq!(value["status"], 207);
    assert_eq!(statuses(&value["body"]), [201, 201]);
    assert!(!response.text().contains(token));
    assert_eq!(posts(&site), 1);
}

#[tokio::test]
async fn subsite_batch_uses_only_the_site_of_the_authenticated_outer_request() {
    use wordpress_rust::{auth, data::Data, db};
    let site = Site::new(true);
    let mut setup = Data::default();
    setup.set("title", "Journal");
    setup.set("user", "local");
    setup.set("email", "local@example.test");
    setup.set("empty", true);
    let pass = auth::random();
    let dbfile = db::site_path(site.temp.path(), "journal").unwrap();
    db::install(&dbfile, &format!("{BASE}/sites/journal"), &setup, &pass).unwrap();
    let login = site
        .request(
            &Client::default(),
            "POST",
            "/sites/journal/wp-login.php",
            &[("content-type", "application/json")],
            json!({"log":"local","pwd":pass}).to_string().into_bytes(),
        )
        .await;
    let mut member = Client {
        cookie: login.expect(303).headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned(),
        ..Default::default()
    };
    member.nonce = site
        .request(
            &member,
            "GET",
            "/sites/journal/wp-admin/admin-ajax.php?action=rest-nonce",
            &[],
            vec![],
        )
        .await
        .expect(200)
        .text();
    let data = json!({"requests":[{"path":"/wp/v2/posts","body":{"title":"Journal only","status":"publish"}}]});
    submit(&site, &member, data.clone()).await.expect(401);
    let response = site
        .request(
            &member,
            "POST",
            "/sites/journal/wp-json/batch/v1",
            &[("content-type", "application/json")],
            data.to_string().into_bytes(),
        )
        .await;
    let result = response.expect(207).json();
    assert_eq!(statuses(&result), [201]);
    assert_eq!(
        result["responses"][0]["headers"]["Location"],
        format!("{BASE}/sites/journal/wp-json/wp/v2/posts/1")
    );
    assert_eq!(posts(&site), 0);
    assert!(
        site.visit("/sites/journal/journal-only/")
            .await
            .expect(200)
            .text()
            .contains("Journal only")
    );
}

#[tokio::test]
async fn output_cutoff_retains_last_committed_receipt_and_stops_before_the_next_write() {
    let site = Site::new(true);
    let admin = site.admin().await;
    site.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Large draft","content":"a".repeat(1024*1024)}),
    )
    .await
    .expect(201);
    let edits=(0..12).map(|index|json!({"path":"/wp/v2/posts/1","method":"PATCH","body":{"title":format!("Edit {index}")}})).collect::<Vec<_>>();
    let receipts = submit(&site, &admin, json!({"requests":edits}))
        .await
        .expect(207)
        .json();
    let status = statuses(&receipts);
    let completed = status.iter().take_while(|&&s| s == 200).count();
    assert!(completed > 0 && completed < status.len());
    assert!(status[completed..].iter().all(|&s| s == 413));
    let (title, version): (String, i64) = site
        .db()
        .query_row(
            "SELECT post_title,version FROM wp_posts WHERE ID=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(title, format!("Edit {}", completed - 1));
    assert_eq!(
        receipts["responses"][completed - 1]["body"]["version"],
        version
    );
}

#[tokio::test]
async fn native_editor_resource_batches_validate_taxonomies_roles_and_active_registrations() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let password = wordpress_rust::auth::random();
    site.api(&admin,"POST","users",json!({"username":"writer","email":"writer@example.test","password":password,"roles":["contributor"]})).await.expect(201);
    let writer = site.login("writer", &password).await;
    wordpress_rust::extensions::install(
        &site.db(),
        include_bytes!("../docs/examples/library.json"),
    )
    .unwrap();
    site.api(
        &admin,
        "POST",
        "plugins/library",
        json!({"status":"active"}),
    )
    .await
    .expect(200);
    let payload = json!({"validation":"require-all-validate","requests":[
        {"path":"/wp/v2/blocks","body":{"title":"Reusable","status":"draft","content":"<!-- wp:paragraph --><p>Saved</p><!-- /wp:paragraph -->"}},
        {"path":"/wp/v2/navigation","body":{"title":"Sections","status":"draft","content":"<!-- wp:home-link /-->"}},
        {"path":"/wp/v2/genre","body":{"name":"Adventure"}},
        {"path":"/wp/v2/book","body":{"title":"Mountain trails","status":"publish"}}
    ]});
    let denied = submit(&site, &writer, payload.clone())
        .await
        .expect(207)
        .json();
    assert_eq!(statuses(&denied), [403, 403, 403, 403]);
    assert_eq!(
        site.db()
            .query_row("SELECT count(*) FROM wp_posts", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let created = submit(&site, &admin, payload.clone())
        .await
        .expect(207)
        .json();
    assert_eq!(statuses(&created), [201, 201, 201, 201]);
    let receipt = |i: usize| created["responses"][i]["body"]["id"].as_i64().unwrap();
    let (block, nav, genre, book) = (receipt(0), receipt(1), receipt(2), receipt(3));
    let edit = json!({"validation":"require-all-validate","requests":[
        {"method":"PATCH","path":format!("/wp/v2/blocks/{block}"),"body":{"title":"Revised","version":1}},
        {"method":"PUT","path":format!("/wp/v2/navigation/{nav}"),"body":{"title":"Sections 2","version":1}},
        {"path":"/wp/v2/genre","body":{"name":"Hiking","parent":genre}},
        {"method":"POST","path":format!("/wp/v2/book/{book}"),"body":{"genre":[genre],"version":1}}
    ]});
    let updated = submit(&site, &admin, edit).await.expect(207).json();
    assert_eq!(statuses(&updated), [200, 200, 201, 200]);
    assert_eq!(updated["responses"][2]["body"]["parent"], genre);
    assert_eq!(updated["responses"][3]["body"]["genre"], json!([genre]));
    let rejected=submit(&site,&admin,json!({"validation":"require-all-validate","requests":[
        {"path":"/wp/v2/blocks","body":{"title":"Should not run"}},
        {"path":"/wp/v2/book","body":{"title":"Bad assignment","genre":"one"}},
        {"path":"/wp/v2/blocks","body":{"title":"No metadata","meta":{"wp_pattern_sync_status":"partial"}}},
        {"path":"/wp/v2/media","body":{"title":"Individual uploads only"}},
        {"method":"DELETE","path":format!("/wp/v2/genre/{genre}")}
    ]})).await.expect(207).json();
    assert_eq!(rejected["failed"], "validation");
    assert_eq!(statuses(&rejected), [0, 400, 400, 400, 400]);
    assert_eq!(
        site.db()
            .query_row(
                "SELECT COUNT(*) FROM wp_posts WHERE post_type='wp_block'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    site.api(
        &admin,
        "POST",
        "plugins/library",
        json!({"status":"inactive"}),
    )
    .await
    .expect(200);
    let stale = submit(&site, &admin, payload).await.expect(207).json();
    assert_eq!(stale["failed"], "validation");
    assert_eq!(statuses(&stale), [0, 0, 400, 400]);
}
