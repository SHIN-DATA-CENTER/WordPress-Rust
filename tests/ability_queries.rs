//! Native read queries through the real authenticated router. Synthetic sites only.
mod common;
use common::{Client, Reply, Site};
use serde_json::{Value, json};
use wordpress_rust::auth;

const ROOT: &str = "/wp-json/wp-abilities/v1/abilities/core";
const POSTS: &str = "input[where][type]=post";
const PAGES: &str = "input[where][type]=page";

async fn member(s: &Site, a: &Client, login: &str, role: &str) -> (i64, Client) {
    let pass = auth::random();
    let user = s
        .api(
            a,
            "POST",
            "users",
            json!({"username":login,"password":pass,"roles":[role],
        "slug":format!("{login}-slug"),"name":format!("Writer {login}"),
        "first_name":"Private","email":format!("{login}@example.test")}),
        )
        .await
        .expect(201)
        .json();
    (user["id"].as_i64().unwrap(), s.login(login, &pass).await)
}
async fn create(s: &Site, a: &Client, kind: &str, data: Value) -> i64 {
    s.api(a, "POST", kind, data).await.expect(201).json()["id"]
        .as_i64()
        .unwrap()
}
async fn call(s: &Site, a: &Client, kind: &str, params: &str) -> Reply {
    s.request(
        a,
        "GET",
        &format!("{ROOT}/{kind}-query/run?{params}"),
        &[],
        vec![],
    )
    .await
}
async fn run(s: &Site, a: &Client, kind: &str, params: &str) -> Value {
    let reply = call(s, a, kind, params).await;
    assert!(!reply.headers.contains_key("x-wp-total"));
    reply.expect(200).json()
}
fn ids(data: &Value) -> Vec<i64> {
    data["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn content_defaults_include_dates_and_nested_fields_but_not_raw_or_private_bodies() {
    let s = Site::new(true);
    let a = s.admin().await;
    let (_, reader) = member(&s, &a, "reader", "subscriber").await;
    let (who, author) = member(&s, &a, "writer", "author").await;
    let visible=create(&s,&author,"posts",json!({"title":"First","content":"Hello from post","status":"publish","date":"2024-02-03T10:00:00"})).await;
    let hidden=create(&s,&author,"posts",json!({"title":"House","status":"draft","content":"Private working copy","date":"2024-02-03T11:00:00"})).await;
    let private = create(
        &s,
        &a,
        "posts",
        json!({"title":"Internal","status":"private","date":"2024-02-03T12:00:00"}),
    )
    .await;
    let protected=create(&s,&a,"posts",json!({"title":"Password","status":"publish","content":"Protected text","excerpt":"Closed excerpt",
        "password":"test-only-content-key","date":"2024-02-03T13:00:00"})).await;
    let public = run(&s, &reader, "content", POSTS).await;
    assert_eq!(ids(&public), [protected, visible]);
    assert_eq!(public["pagination"], json!({"total":2,"total_pages":1}));
    let first = &public["items"][1];
    assert_eq!(first.as_object().unwrap().len(), 6);
    assert_eq!(first["date"]["gmt"], "2024-02-03T10:00:00+00:00");
    assert_eq!(first["title"], json!({"rendered":"First"}));
    let filters = format!(
        "{POSTS}&input[where][ids][]={hidden}&input[where][ids][]={private}&input[where][ids][]={protected}&input[where][ids][]={visible}"
    );
    let fields = "input[fields][]=title&input[fields][]=excerpt&input[fields][]=content&input[fields][]=author&input[fields][]=parent";
    let query = format!("{filters}&{fields}");
    let read = run(&s, &reader, "content", &query).await;
    assert_eq!(ids(&read), [protected, visible]);
    assert_eq!(read["pagination"]["total"], 2);
    let guarded = &read["items"][0];
    for field in ["content", "excerpt"] {
        assert_eq!(guarded[field], json!({"rendered":"","protected":true}));
    }
    assert_eq!(guarded["author"]["id"], 1);
    assert!(guarded["author"]["slug"].is_null());
    assert!(guarded.get("parent").is_none());
    let p = &read["items"][1];
    assert_eq!(
        p["author"],
        json!({"id":who,"name":"Writer writer","slug":"writer-slug"})
    );
    assert!(
        p["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("Hello from post")
    );
    let serialized = read.to_string();
    for disallowed in [
        "Protected text",
        "Closed excerpt",
        "Private working copy",
        "raw",
        "test-only-content-key",
    ] {
        assert!(!serialized.contains(disallowed), "{disallowed}");
    }
    let authored = run(&s, &author, "content", &query).await;
    assert_eq!(ids(&authored), [protected, hidden, visible]);
    assert_eq!(
        authored["items"][1]["content"]["raw"],
        "Private working copy"
    );
    assert_eq!(authored["items"][0]["content"]["rendered"], "");
    let full = run(&s, &a, "content", &query).await;
    assert_eq!(ids(&full), [protected, private, hidden, visible]);
    assert_eq!(full["items"][0]["content"]["raw"], "Protected text");
    assert!(!full.to_string().contains("test-only-content-key"));
    for status in ["draft", "pending", "future"] {
        call(
            &s,
            &reader,
            "content",
            &format!("{POSTS}&input[where][status][]={status}"),
        )
        .await
        .expect(403);
    }
    let empty = run(
        &s,
        &reader,
        "content",
        &format!("{POSTS}&input[where][status][]=private"),
    )
    .await;
    assert_eq!(empty["pagination"]["total"], 0);
    let raw = run(
        &s,
        &reader,
        "content",
        &format!("{POSTS}&input[fields][]=title.raw&input[fields][]=content.raw"),
    )
    .await;
    assert_eq!(raw["items"], json!([{"id":protected},{"id":visible}]));
}

#[tokio::test]
async fn same_slug_pages_return_all_matches_and_filter_before_paging() {
    let s = Site::new(true);
    let a = s.admin().await;
    let admin = s
        .api(&a, "GET", "users/me", Value::Null)
        .await
        .expect(200)
        .json();
    let mut families = Vec::new();
    for (index, root) in ["One", "Two"].iter().enumerate() {
        let parent = create(&s, &a, "pages", json!({"title":root,"status":"publish"})).await;
        let child = create(
            &s,
            &a,
            "pages",
            json!({"title":"Hello world","parent":parent,"status":"publish",
            "slug":"hello-world","date":format!("2024-02-0{}T10:00:00",index+1)}),
        )
        .await;
        families.push((parent, child));
    }
    let ((north, first), (_, second)) = (families[0], families[1]);
    let q = format!(
        "{PAGES}&input[where][slugs][]=Hello-World&input[where][author][id]=1&input[where][author][slug]={}&input[fields][]=date.gmt&input[fields][]=parent&input[fields][]=author.id",
        admin["slug"].as_str().unwrap()
    );
    let both = run(&s, &a, "content", &q).await;
    assert_eq!(ids(&both), [second, first]);
    assert_eq!(
        both["items"][1],
        json!({"id":first,"author":{"id":1},"parent":north,"date":{"gmt":"2024-02-01T10:00:00+00:00"}})
    );
    let single = run(
        &s,
        &a,
        "content",
        &format!("{q}&input[where][parent]={north}"),
    )
    .await;
    assert_eq!(ids(&single), [first]);
    let step = format!("{q}&input[pagination][per_page]=1&input[pagination][page]=");
    let later = run(&s, &a, "content", &format!("{step}2")).await;
    assert_eq!(ids(&later), [first]);
    assert_eq!(later["pagination"], json!({"total":2,"total_pages":2}));
    assert_eq!(
        call(&s, &a, "content", &format!("{step}3"))
            .await
            .expect(404)
            .json()["code"],
        "content_invalid_page_number"
    );
    for mismatch in [
        q.replace("[id]=1", "[id]=999"),
        format!("{PAGES}&input[where][author][slug]=none"),
    ] {
        let none = run(
            &s,
            &a,
            "content",
            &format!("{mismatch}&input[pagination][page]=42"),
        )
        .await;
        assert_eq!(
            none,
            json!({"items":[],"pagination":{"total":0,"total_pages":0}})
        );
    }
    let top = run(
        &s,
        &a,
        "content",
        &format!("{PAGES}&input[where][parent]=0"),
    )
    .await;
    assert_eq!(top["pagination"]["total"], 2);
}

#[tokio::test]
async fn users_reuses_public_byline_rules_and_never_counts_hidden_accounts() {
    let s = Site::new(true);
    let a = s.admin().await;
    let (_, reader) = member(&s, &a, "reader", "subscriber").await;
    let (writer_id, writer) = member(&s, &a, "writer", "author").await;
    let (hidden_id, hidden) = member(&s, &a, "hidden", "author").await;
    create(
        &s,
        &writer,
        "posts",
        json!({"title":"Open","status":"publish"}),
    )
    .await;
    create(
        &s,
        &hidden,
        "posts",
        json!({"title":"Locked","status":"publish","password":"test-locked-body"}),
    )
    .await;
    let visible = run(&s, &reader, "users", "").await;
    assert_eq!(
        visible["items"],
        json!([{"id":writer_id,"name":"Writer writer","link":format!("{}/author/writer-slug/",common::BASE),"slug":"writer-slug","avatar_urls":{}}])
    );
    assert_eq!(visible["pagination"], json!({"total":1,"total_pages":1}));
    let q = format!(
        "input[where][ids][]={hidden_id}&input[where][ids][]={writer_id}&input[fields][]=email&input[fields][]=roles&input[fields][]=registered.gmt&input[fields][]=first_name"
    );
    assert_eq!(
        run(&s, &reader, "users", &q).await["items"],
        json!([{"id":writer_id}])
    );
    let own = run(&s, &writer, "users", &q).await;
    assert_eq!(ids(&own), [writer_id]);
    assert_eq!(own["items"][0]["email"], "writer@example.test");
    assert_eq!(own["items"][0]["roles"], json!(["author"]));
    assert!(
        own["items"][0]["registered"]["gmt"]
            .as_str()
            .unwrap()
            .ends_with("+00:00")
    );
    assert!(own["items"][0]["registered"].get("site").is_none());
    let admin = run(&s, &a, "users", &q).await;
    assert_eq!(ids(&admin), [hidden_id, writer_id]);
    assert_eq!(admin["items"][0]["email"], "hidden@example.test");
    for param in [
        "input[where][roles][]=author",
        "input[where][usernames][]=writer",
    ] {
        call(&s, &reader, "users", param).await.expect(403);
    }
    let exactly=run(&s,&a,"users","input[where][roles][]=author&input[where][usernames][]=writer&input[where][slugs][]=writer-slug").await;
    assert_eq!(ids(&exactly), [writer_id]);
    for param in [
        "input[where][has_published_posts]=true",
        "input[where][has_published_posts][]=post",
    ] {
        assert_eq!(ids(&run(&s, &a, "users", param).await), [writer_id]);
    }
    assert_eq!(
        call(&s, &reader, "users", "input[pagination][page]=2")
            .await
            .expect(404)
            .json()["code"],
        "users_invalid_page_number"
    );
}

#[tokio::test]
async fn checked_schema_limits_and_visibility_aware_validation() {
    let s = Site::new(true);
    let a = s.admin().await;
    for kind in ["users", "content"] {
        let path = format!("{ROOT}/{kind}-query");
        let data = s
            .request(&a, "GET", &path, &[], vec![])
            .await
            .expect(200)
            .json();
        assert_eq!(
            data["input_schema"]["properties"]["pagination"]["properties"]["per_page"]["maximum"],
            100
        );
        assert_eq!(
            data["output_schema"]["properties"]["items"]["items"]["required"],
            json!(["id"])
        );
        assert!(
            data["input_schema"]["properties"]["fields"]["items"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("id"))
        );
        call(&s, &Client::default(), kind, POSTS).await.expect(401);
        let source = std::fs::read_to_string(format!(
            "wp-includes/abilities/class-wp-abilities-{kind}.php"
        ))
        .unwrap();
        assert!(source.contains(&format!("'core/{kind}-query'")));
        for key in [
            "'ids'",
            "'slugs'",
            "'pagination'",
            "'total_pages'",
            "'fields'",
        ] {
            assert!(source.contains(key));
        }
        let prefix = if kind == "content" {
            format!("{POSTS}&")
        } else {
            String::new()
        };
        for suffix in [
            "input[where][ids][]=0",
            "input[where][ids][]=01&input[where][ids][]=1",
            "input[where][ids]=1",
            "input[where][slugs][]=",
            "input[pagination][per_page]=101",
            "input[pagination][page]=0",
            "input[fields][]=id&input[fields][]=id",
            "input[fields][]=meta",
            "input[where][search]=text",
            "input[where][order]=desc",
        ] {
            call(&s, &a, kind, &format!("{prefix}{suffix}"))
                .await
                .expect(400);
        }
    }
    for q in [
        "",
        "input[where][type]=attachment",
        "input[where][type][]=post",
        "input[where][type]=post&input[where][parent]=0",
        "input[where][type]=post&input[where][status][]=trash",
        "input[where][type]=page&input[where][author][slug]=",
        "input[where][type]=page&input[where][parent]=-1",
        "input[where][type]=post&input[fields][]=title.html",
    ] {
        call(&s, &a, "content", q).await.expect(400);
    }
    for q in [
        "input[where][roles][]=owner",
        "input[where][has_published_posts]=false",
        "input[where][has_published_posts][]=private",
        "input[where][usernames][]=",
        "input[fields][]=password",
        "input[fields][]=capabilities",
    ] {
        call(&s, &a, "users", q).await.expect(400);
    }
}
