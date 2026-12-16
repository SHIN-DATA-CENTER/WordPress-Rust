mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::auth;
const PATH: &str = "/wp-json/wp-block-editor/v1/navigation-fallback";

async fn menu(s: &Site, a: &Client, title: &str, status: &str, date: &str) -> i64 {
    s.api(
        a,
        "POST",
        "navigation",
        json!({"status":status,"date":date,"title":title,
        "content":"<!-- wp:navigation-link {\"label\":\"Home\",\"url\":\"/\"} /-->"}),
    )
    .await
    .expect(201)
    .json()["id"]
        .as_i64()
        .unwrap()
}
fn count(s: &Site) -> i64 {
    s.db()
        .query_row(
            "SELECT count(*) FROM wp_posts WHERE post_type='wp_navigation'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn empty_fallback_is_read_only_and_public_discovery_is_not_permission() {
    let s = Site::new(true);
    let a = s.admin().await;
    let path = "/wp-block-editor/v1/navigation-fallback";
    let guest = Client::default();
    let options = s.request(&guest, "OPTIONS", PATH, &[], vec![]).await;
    assert!(!options.headers.contains_key("allow"));
    let schema = options.expect(200).json();
    assert_eq!(schema["methods"], json!(["GET"]));
    assert_eq!(schema["schema"]["title"], "navigation-fallback");
    let help = s
        .visit("/wp-json/wp-block-editor/v1?context=help")
        .await
        .expect(200)
        .json();
    assert_eq!(help["routes"][path], schema);
    let root = s.visit("/wp-json/?context=help").await.expect(200).json();
    assert_eq!(root["routes"][path], schema);
    assert!(root["routes"].get("/wp/v2/navigation-fallback").is_none());
    let response = s.visit(PATH).await;
    assert_eq!(response.expect(401).json()["code"], "rest_cannot_create");
    let password = auth::random();
    s.api(&a,"POST","users",json!({"username":"writer","email":"writer@example.test","roles":["author"],"password":password})).await.expect(201);
    let writer = s.login("writer", &password).await;
    s.request(&writer, "GET", PATH, &[], vec![])
        .await
        .expect(403);
    let response = s.request(&a, "GET", PATH, &[], vec![]).await;
    assert_eq!(response.expect(404).json()["code"], "no_fallback_menu");
    assert!(
        s.request(&a, "HEAD", PATH, &[], vec![])
            .await
            .expect(404)
            .bytes
            .is_empty()
    );
    s.request(&a, "POST", PATH, &[], vec![]).await.expect(404);
    assert_eq!(count(&s), 0);
    let classic = s
        .api(
            &a,
            "POST",
            "menus",
            json!({"name":"Classic header","locations":["primary"]}),
        )
        .await
        .expect(201)
        .json();
    assert!(classic["id"].as_i64().is_some());
    s.request(&a, "GET", PATH, &[], vec![]).await.expect(404);
    assert_eq!(count(&s), 0);
}

#[tokio::test]
async fn fallback_uses_publication_date_not_edit_time_or_header_assignment_and_excludes_protected_menus()
 {
    let s = Site::new(true);
    let a = s.admin().await;
    let pin = include_str!("../wp-includes/class-wp-navigation-fallback.php");
    assert!(
        pin.contains("'orderby'                => 'date'")
            && pin.contains("'post_status'            => 'publish'")
    );
    let recent = menu(&s, &a, "Recent", "publish", "2020-03-01T00:00:00").await;
    let older = menu(&s, &a, "Older", "publish", "2019-02-01T00:00:00").await;
    let tie = menu(&s, &a, "Tie", "publish", "2020-03-01T00:00:00").await;
    // The native API rejects even empty passwords for new navigation
    // posts. Simulate a protected legacy row without changing that policy.
    let protected = menu(&s, &a, "Password menu", "publish", "2020-03-02T00:00:00").await;
    s.db()
        .execute(
            "INSERT INTO post_passwords(post_id,password_hash) VALUES(?,?)",
            rusqlite::params![protected, auth::hash_password(&auth::random()).unwrap()],
        )
        .unwrap();
    menu(&s, &a, "Draft", "draft", "2020-06-01T00:00:00").await;
    menu(&s, &a, "Private", "private", "2020-08-01T00:00:00").await;
    let size = count(&s);
    s.api(&a, "POST", "settings", json!({"primary_navigation":older}))
        .await
        .expect(200);
    let res = s.request(&a, "GET", PATH, &[], vec![]).await;
    let data = res.expect(200).json();
    assert_eq!(
        data,
        json!({"id":tie,"_links":{"self":[{"href":format!("{BASE}/wp-json/wp/v2/navigation/{tie}"),"embeddable":true}]}})
    );
    assert_eq!(res.headers["allow"], "GET");
    s.request(&a, "GET", &format!("{PATH}?context=unknown"), &[], vec![])
        .await
        .expect(400);
    let alias = "/?rest_route=/wp-block-editor/v1/navigation-fallback&context=edit&_fields=id";
    assert_eq!(
        s.request(&a, "GET", alias, &[], vec![])
            .await
            .expect(200)
            .json(),
        json!({"id":tie})
    );
    let password = auth::random();
    s.api(&a,"POST","users",json!({"username":"desk","email":"desk@example.test","roles":["editor"],"password":password})).await.expect(201);
    let editor = s.login("desk", &password).await;
    let embedded = s
        .request(&editor, "GET", &format!("{PATH}?_embed=self"), &[], vec![])
        .await
        .expect(200)
        .json();
    let brief = &embedded["_embedded"]["self"][0];
    assert_eq!(brief["id"], tie);
    assert_eq!(brief["title"]["rendered"], "Tie");
    assert!(brief.get("content").is_none() && brief["title"].get("raw").is_none());
    let unrelated = s
        .request(
            &editor,
            "GET",
            &format!("{PATH}?_embed=author"),
            &[],
            vec![],
        )
        .await
        .expect(200)
        .json();
    assert!(unrelated.get("_embedded").is_none());
    assert_eq!(
        s.api(&a, "GET", "settings", Value::Null)
            .await
            .expect(200)
            .json()["primary_navigation"],
        older
    );
    assert_eq!(count(&s), size);
    s.api(&a, "DELETE", &format!("navigation/{tie}"), Value::Null)
        .await
        .expect(200);
    assert_eq!(
        s.request(&a, "GET", PATH, &[], vec![])
            .await
            .expect(200)
            .json()["id"],
        recent
    );
    s.api(&a, "DELETE", &format!("navigation/{recent}"), Value::Null)
        .await
        .expect(200);
    assert_eq!(
        s.request(&a, "GET", PATH, &[], vec![])
            .await
            .expect(200)
            .json()["id"],
        older
    );
    s.api(&a, "DELETE", &format!("navigation/{older}"), Value::Null)
        .await
        .expect(200);
    s.request(&a, "GET", PATH, &[], vec![]).await.expect(404);
}
