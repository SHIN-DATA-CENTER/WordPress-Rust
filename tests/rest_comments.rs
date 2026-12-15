mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};

async fn row(site: &Site, a: &Client, path: &str, body: Value) -> Value {
    site.api(a, "POST", path, body).await.expect(201).json()
}
async fn data() -> (Site, Client) {
    let s = Site::new(true);
    let a = s.admin().await;
    row(
        &s,
        &a,
        "posts",
        json!({"title":"Atlas","status":"publish","comment_status":"open","content":"Story"}),
    )
    .await;
    row(
        &s,
        &a,
        "pages",
        json!({"title":"Table of contents","status":"publish","comment_status":"open"}),
    )
    .await;
    for (parent, post, status, body, day) in [
        (0, 1, "approved", "First", 1),
        (1, 1, "approved", "Second", 2),
        (0, 2, "approved", "Other article", 3),
        (0, 1, "hold", "Waiting", 4),
        (1, 1, "spam", "Junk", 5),
        (0, 1, "approved", "Third", 6),
    ] {
        row(&s,&a,"comments",json!({"post":post,"parent":parent,"date_gmt":format!("2025-05-{day:02}T11:00:00"),"status":status,"content":body})).await;
    }
    (s, a)
}
fn ids(rows: Value) -> Vec<i64> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn options_and_indexes_describe_distinct_routes_but_never_grant_private_access() {
    let (s, a) = data().await;
    let guest = Client::default();
    let index = s.visit("/wp-json/").await.expect(200).json();
    let help = s
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    let coll = &index["routes"]["/wp/v2/comments"];
    assert_eq!(coll["methods"], json!(["GET", "POST"]));
    assert!(coll.get("schema").is_none());
    let opts = s.api(&guest, "OPTIONS", "comments", Value::Null).await;
    assert_eq!(opts.headers["allow"], "GET");
    assert_eq!(opts.expect(200).json(), help["routes"]["/wp/v2/comments"]);
    let args = &opts.json()["endpoints"][0]["args"];
    assert_eq!(args["orderby"]["default"], "date_gmt");
    assert_eq!(args["parent_exclude"]["items"]["minimum"], 0);
    assert_eq!(args["status"]["default"], json!(["approve"]));
    let item = s.api(&a, "OPTIONS", "comments/1", Value::Null).await;
    assert_eq!(item.headers["allow"], "GET, POST, PUT, PATCH, DELETE");
    let schema = item.expect(200).json();
    assert_eq!(schema, help["routes"][r"/wp/v2/comments/(?P<id>[\d]+)"]);
    assert_eq!(
        schema["schema"]["properties"]["author_email"]["context"],
        json!(["edit"])
    );
    assert_eq!(
        schema["schema"]["properties"]["content"]["properties"]["raw"]["context"],
        json!(["edit"])
    );
    assert_eq!(schema["endpoints"][2]["args"]["force"]["default"], false);
    for target in [
        "comments/4",
        "comments/5",
        "comments/999",
        "comments/1?context=edit",
        "comments?author_email=address%40example.test",
    ] {
        let opts = s.api(&guest, "OPTIONS", target, Value::Null).await;
        assert!(opts.expect(200).headers.get("allow").is_none(), "{target}");
    }
    let invalid = s
        .api(&guest, "OPTIONS", "comments/1/extra", Value::Null)
        .await;
    assert_eq!(invalid.expect(200).json(), json!([]));
    s.api(&guest, "GET", "comments/4", Value::Null)
        .await
        .expect(404);
    let read = s.api(&guest, "GET", "comments/1", Value::Null).await;
    assert_eq!(read.headers["allow"], "GET");
    let admin = s.api(&a, "GET", "comments", Value::Null).await;
    assert_eq!(admin.headers["allow"], "GET, POST");
    for method in ["PUT", "PATCH", "DELETE"] {
        s.api(
            &a,
            method,
            "comments",
            json!({"post":1,"content":"Never created"}),
        )
        .await
        .expect(404);
    }
    assert_eq!(
        s.visit("/wp-json/wp/v2/comments").await.headers["x-wp-total"],
        "4"
    );
}

#[tokio::test]
async fn filters_sorting_and_moderation_are_role_scoped_and_stable_across_pages() {
    let (s, a) = data().await;
    for (query, want) in [
        ("parent[]=0&parent[]=1&parent_exclude=0", vec![2]),
        (
            "parent=0,1&parent_exclude=1&orderby=id&order=asc",
            vec![1, 3, 6],
        ),
        ("include=2,6,1,4&orderby=include", vec![2, 6, 1]),
        ("orderby=parent&order=desc", vec![2, 6, 3, 1]),
        ("orderby=post&order=asc", vec![1, 2, 6, 3]),
        ("orderby=type&order=asc&post=1", vec![1, 2, 6]),
        ("orderby=date_gmt&per_page=2&page=2", vec![2, 1]),
        (
            "status=approved&exclude=1&after=2025-05-02T15:00:00Z",
            vec![6, 3],
        ),
    ] {
        let result = s
            .visit(&format!("/wp-json/wp/v2/comments?{query}&_fields=id"))
            .await
            .expect(200)
            .json();
        assert_eq!(ids(result), want, "{query}");
    }
    for query in [
        "parent=-1",
        "parent_exclude=q",
        "orderby=include",
        "orderby=unknown",
        "status=all,hold",
        "status=invalid",
    ] {
        s.visit(&format!("/wp-json/wp/v2/comments?{query}"))
            .await
            .expect(400);
    }
    for query in [
        "author=1",
        "author_exclude=1",
        "status=hold",
        "author_email=admin%40example.test",
        "type=trackback",
    ] {
        s.visit(&format!("/wp-json/wp/v2/comments?{query}"))
            .await
            .expect(401);
    }
    let private = s
        .api(
            &a,
            "GET",
            "comments?context=edit&status[]=unapproved&status[]=spam&author=1",
            Value::Null,
        )
        .await;
    assert_eq!(ids(private.expect(200).json()), vec![5, 4]);
    let page = s
        .api(
            &a,
            "GET",
            "comments?status=all&author_email=ADMIN%40EXAMPLE.TEST&per_page=1",
            Value::Null,
        )
        .await;
    assert_eq!(page.expect(200).headers["x-wp-total"], "6");
    assert!(page.headers.get("link").is_none());
    assert!(!page.text().contains("admin@example.test"));
    let password = wordpress_rust::auth::random();
    row(&s,&a,"users",json!({"username":"writer","password":password,"email":"writer@example.test","roles":["contributor"]})).await;
    let writer = s.login("writer", &password).await;
    let own = s
        .api(
            &writer,
            "GET",
            "comments?author=1&author_exclude=2",
            Value::Null,
        )
        .await;
    assert_eq!(ids(own.expect(200).json()), vec![6, 3, 2, 1]);
    for query in [
        "author_email=admin%40example.test",
        "status=all",
        "context=edit",
    ] {
        s.api(&writer, "GET", &format!("comments?{query}"), Value::Null)
            .await
            .expect(403);
    }
}

#[tokio::test]
async fn canonical_anchors_and_one_level_relations_preserve_public_context() {
    let (s, a) = data().await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"page_comments":true,"comments_per_page":1,"comment_page_mode":"rows","default_comments_page":"oldest"}),
    )
    .await
    .expect(200);
    let item = s
        .visit("/wp-json/wp/v2/comments/2?_embed")
        .await
        .expect(200)
        .json();
    assert_eq!(item["link"], format!("{BASE}/atlas/?cpage=2#comment-2"));
    assert_eq!(item["_links"]["up"][0]["post_type"], "post");
    assert_eq!(
        item["_links"]["collection"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/comments")
    );
    assert_eq!(
        item["_links"]["in-reply-to"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/comments/1")
    );
    assert_eq!(item["_embedded"]["up"][0]["id"], 1);
    assert_eq!(item["_embedded"]["author"][0]["id"], 1);
    assert_eq!(item["_embedded"]["in-reply-to"][0]["id"], 1);
    for key in [
        "author_email",
        "admin@example.test",
        "\"raw\"",
        "\"roles\"",
        "\"username\"",
    ] {
        assert!(!item.to_string().contains(key), "{key}");
    }
    let root = s
        .visit("/wp-json/wp/v2/comments/1?_embed=up")
        .await
        .expect(200)
        .json();
    assert_eq!(
        root["_links"]["children"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/comments?parent=1")
    );
    assert_eq!(root["_embedded"].as_object().unwrap().len(), 1);
    assert_eq!(root["_embedded"]["up"][0]["id"], 1);
    let page = s
        .visit("/wp-json/wp/v2/comments/3?_fields=id,_links.up&_embed")
        .await
        .expect(200)
        .json();
    assert_eq!(
        page["_links"]["up"][0]["href"],
        format!("{BASE}/wp-json/wp/v2/pages/2")
    );
    assert!(page.get("_embedded").is_none());
    let anchor = s.visit("/atlas/?cpage=2").await.expect(200).text();
    assert!(anchor.contains("id=\"comment-2\""));
    let block = s
        .api(
            &a,
            "POST",
            "block-renderer/core/latest-comments",
            json!({"attributes":{"commentsToShow":4}}),
        )
        .await
        .expect(200)
        .json();
    assert!(
        block["rendered"]
            .as_str()
            .unwrap()
            .contains("/atlas/?cpage=2#comment-2")
    );
    s.api(&a, "POST", "comments/1", json!({"status":"hold"}))
        .await
        .expect(200);
    let detached = s
        .visit("/wp-json/wp/v2/comments/2?_embed")
        .await
        .expect(200)
        .json();
    assert_eq!(detached["parent"], 0);
    for object in ["_links", "_embedded"] {
        assert!(detached[object].get("in-reply-to").is_none());
    }
    assert_eq!(detached["link"], format!("{BASE}/atlas/#comment-2"));
    s.api(
        &a,
        "POST",
        "posts/1",
        json!({"password":"temporary-fixture-key"}),
    )
    .await
    .expect(200);
    let guest = Client::default();
    s.api(&guest, "GET", "comments/2", Value::Null)
        .await
        .expect(404);
    let hidden = s.api(&guest, "OPTIONS", "comments/2", Value::Null).await;
    assert!(hidden.expect(200).headers.get("allow").is_none());
}
