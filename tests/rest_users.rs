mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::auth;

async fn create(s: &Site, a: &Client, name: &str, role: &str) -> (i64, String) {
    let pass = auth::random();
    let row = s
        .api(
            a,
            "POST",
            "users",
            json!({
                "username":format!("account-{name}"),"name":format!("Editor {name}"),"slug":name,
                "email":format!("desk-{name}@example.test"),"password":pass,
                "url":format!("https://example.test/{name}/"),"roles":[role]
            }),
        )
        .await
        .expect(201)
        .json();
    (row["id"].as_i64().unwrap(), pass)
}
async fn ids(s: &Site, a: &Client, q: &str) -> Vec<i64> {
    s.api(a, "GET", &format!("users?{q}"), Value::Null)
        .await
        .expect(200)
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect()
}
#[tokio::test]
async fn collection_filters_order_and_pagination_are_composable() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let (b, _) = create(&s, &admin, "basil", "author").await;
    let (c, _) = create(&s, &admin, "charlie", "editor").await;
    let (a, _) = create(&s, &admin, "amy", "subscriber").await;
    let (d, _) = create(&s, &admin, "dani", "contributor").await;
    assert_eq!(
        ids(
            &s,
            &admin,
            &format!("orderby=include&include={c},{d},{a},{b}&exclude={a}&order=desc")
        )
        .await,
        [c, d, b]
    );
    assert_eq!(
        ids(&s, &admin, "orderby=include_slugs&slug=charlie,amy,basil").await,
        [c, a, b]
    );
    assert_eq!(
        ids(&s, &admin, "roles=author,editor&orderby=url&order=desc").await,
        [c, b]
    );
    assert_eq!(
        ids(&s, &admin, "who=authors&orderby=id").await,
        [1, b, c, d]
    );
    assert_eq!(
        ids(
            &s,
            &admin,
            "capabilities=publish_posts,list_users&orderby=id"
        )
        .await,
        [1, b, c]
    );
    assert_eq!(ids(&s, &admin, "capabilities=manage_options").await, [1]);
    assert_eq!(
        ids(&s, &admin, "capabilities=edit_posts&roles=subscriber").await,
        Vec::<i64>::new()
    );
    assert!(ids(&s, &admin, "has_published_posts=true").await.is_empty());
    assert_eq!(
        ids(&s, &admin, "has_published_posts=false&roles=subscriber").await,
        [a]
    );
    assert_eq!(
        ids(&s, &admin, "search_columns=email&search=desk-charlie").await,
        [c]
    );
    assert!(
        ids(&s, &admin, "search_columns=slug&search=desk-charlie")
            .await
            .is_empty()
    );
    assert_eq!(
        ids(
            &s,
            &admin,
            "search_columns=username,name&search=account-dani"
        )
        .await,
        [d]
    );
    let filtered = s
        .api(
            &admin,
            "GET",
            "users?capabilities=edit_posts&has_published_posts=false&per_page=1",
            Value::Null,
        )
        .await;
    let link = filtered.headers["link"].to_str().unwrap();
    assert!(link.contains("capabilities=edit_posts") && link.contains("has_published_posts=false"));
    let private = s
        .api(
            &admin,
            "GET",
            "users?search=desk&search_columns=email&per_page=1",
            Value::Null,
        )
        .await;
    assert_eq!(private.headers["x-wp-total"], "4");
    assert!(private.headers.get("link").is_none());
    let response=s.api(&admin,"GET","users?orderby=email&search=Editor&context=edit&per_page=2&page=2&_fields=id,capabilities.edit_pages,extra_capabilities",Value::Null).await;
    assert_eq!(response.headers["x-wp-total"], "4");
    assert_eq!(response.headers["x-wp-totalpages"], "2");
    let data = response.expect(200).json();
    assert_eq!(
        data[0],
        json!({"id":c,"capabilities":{"edit_pages":true},"extra_capabilities":{"editor":true}})
    );
    assert_eq!(data[1]["id"], d);
    for q in [
        "orderby=include",
        "orderby=include_slugs",
        "who=staff",
        "search_columns=unknown",
        "roles=missing",
        "capabilities=missing",
        "has_published_posts=wp_navigation",
        "has_published_posts=post,unknown",
    ] {
        s.api(&admin, "GET", &format!("users?{q}"), Value::Null)
            .await
            .expect(400);
    }
}

#[tokio::test]
async fn byline_visibility_applies_on_lists_items_and_discovery() {
    let s = Site::new(true);
    let guest = Client::default();
    let admin = s.admin().await;
    let (id, key) = create(&s, &admin, "jules", "author").await;
    let author = s.login("account-jules", &key).await;
    let path = format!("users/{id}");
    let post=s.api(&admin,"POST","posts",json!({"title":"Reviewed notes","author":id,"status":"publish","password":"draft readers only"})).await.expect(201).json();
    s.api(
        &admin,
        "POST",
        "pages",
        json!({"title":"About this publication","status":"publish"}),
    )
    .await
    .expect(201);
    assert_eq!(ids(&s, &guest, "has_published_posts=false").await, [1]);
    assert!(ids(&s, &guest, "has_published_posts=post").await.is_empty());
    assert_eq!(ids(&s, &guest, "has_published_posts=page").await, [1]);
    s.api(&guest, "GET", &path, Value::Null).await.expect(404);
    s.api(&author, "GET", "users/me?context=edit", Value::Null)
        .await
        .expect(200);
    assert!(
        s.api(&guest, "OPTIONS", &path, Value::Null)
            .await
            .expect(200)
            .headers
            .get("allow")
            .is_none()
    );
    for q in [
        "context=edit",
        "roles=author",
        "capabilities=publish_posts",
        "orderby=email",
        "orderby=registered_date",
        "who=authors",
        "search_columns=email",
        "search_columns=slug,username",
    ] {
        let route = format!("users?{q}");
        s.api(&guest, "GET", &route, Value::Null).await.expect(403);
        assert!(
            s.api(&guest, "OPTIONS", &route, Value::Null)
                .await
                .expect(200)
                .headers
                .get("allow")
                .is_none()
        );
    }
    assert_eq!(ids(&s, &author, "who=authors").await, [1]);
    s.api(
        &admin,
        "POST",
        &format!("posts/{}", post["id"]),
        json!({"password":""}),
    )
    .await
    .expect(200);
    assert_eq!(
        ids(
            &s,
            &guest,
            "has_published_posts=post&search=jules&search_columns=slug"
        )
        .await,
        [id]
    );
    assert_eq!(
        ids(&s, &guest, "has_published_posts=page,post&orderby=id").await,
        [1, id]
    );
    let row = s
        .api(&guest, "GET", &format!("{path}?context=embed"), Value::Null)
        .await;
    assert_eq!(row.headers["allow"], "GET");
    assert_eq!(row.json()["name"], "Editor jules");
    for key in [
        "username",
        "email",
        "roles",
        "meta",
        "capabilities",
        "extra_capabilities",
        "locale",
    ] {
        assert!(row.json().get(key).is_none());
    }
    assert_eq!(
        s.api(&author, "OPTIONS", &path, Value::Null).await.headers["allow"],
        "GET, POST, PUT, PATCH"
    );
    assert_eq!(
        s.api(&admin, "OPTIONS", &path, Value::Null).await.headers["allow"],
        "GET, POST, PUT, PATCH, DELETE"
    );
}

#[tokio::test]
async fn schemas_describe_actual_user_and_owner_only_management_methods() {
    let s = Site::new(true);
    let guest = Client::default();
    let admin = s.admin().await;
    let root = s.visit("/wp-json/").await.expect(200).json();
    let desc = s
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    assert!(root["routes"]["/wp/v2/users"].get("schema").is_none());
    let collection = s.api(&guest, "OPTIONS", "users", Value::Null).await;
    assert_eq!(collection.headers["allow"], "GET");
    assert_eq!(collection.json(), desc["routes"]["/wp/v2/users"]);
    let args = &collection.json()["endpoints"][0]["args"];
    assert_eq!(
        args["has_published_posts"]["items"]["enum"],
        json!(["post", "page"])
    );
    assert_eq!(args["orderby"]["default"], "name");
    assert_eq!(
        collection.json()["schema"]["properties"]["username"]["context"],
        json!(["edit"])
    );
    assert_eq!(
        collection.json()["schema"]["properties"]["password"]["context"],
        json!([])
    );
    assert_eq!(
        s.api(&admin, "OPTIONS", "users", Value::Null).await.headers["allow"],
        "GET, POST"
    );
    assert_eq!(
        s.api(&admin, "OPTIONS", "users/me", Value::Null)
            .await
            .json()["methods"],
        json!(["GET", "POST", "PUT", "PATCH"])
    );
    let keys = "users/me/application-passwords";
    let management = s.api(&admin, "OPTIONS", keys, Value::Null).await;
    assert_eq!(management.headers["allow"], "GET, POST, DELETE");
    assert_eq!(management.json()["schema"]["title"], "application-password");
    assert!(
        s.api(&guest, "OPTIONS", keys, Value::Null)
            .await
            .headers
            .get("allow")
            .is_none()
    );
    assert!(
        s.api(&guest, "OPTIONS", "users/me", Value::Null)
            .await
            .headers
            .get("allow")
            .is_none()
    );
    assert_eq!(
        s.api(&guest, "OPTIONS", "users/me/unknown", Value::Null)
            .await
            .json(),
        json!([])
    );
    // Collection writes are POST only, and disclosure must never mutate data.
    s.api(&admin, "PATCH", "users", json!({})).await.expect(404);
    assert_eq!(ids(&s, &admin, "orderby=id").await, [1]);
}

#[tokio::test]
async fn account_class_is_admin_only_and_conditional_role_edits_do_not_overwrite_a_newer_choice() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let (id, key) = create(&s, &admin, "river", "author").await;
    let author = s.login("account-river", &key).await;
    let path = format!("users/{id}");
    let me = s
        .api(&author, "GET", "users/me?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert!(me.get("wpr_account_kind").is_none());
    let results=s.api(&admin,"GET","users?context=edit&roles=author&search=account-river&search_columns=id,username,name,slug&orderby=registered_date&order=desc",Value::Null).await.expect(200).json();
    assert_eq!(results[0]["wpr_account_kind"], "local");
    assert_eq!(results[0]["id"], id);
    s.api(
        &admin,
        "POST",
        &path,
        json!({"roles":["editor"],"wpr_expected_role":"author"}),
    )
    .await
    .expect(200);
    s.api(
        &admin,
        "POST",
        &path,
        json!({"roles":["subscriber"],"wpr_expected_role":"author"}),
    )
    .await
    .expect(409);
    let current = s
        .api(&admin, "GET", &format!("{path}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(current["roles"], json!(["editor"]));
    assert_eq!(
        s.db()
            .query_row("SELECT COUNT(*) FROM sessions WHERE user_id=?", [id], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
