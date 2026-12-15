mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::db;

const ROUTE: &str = "comments/moderate";
const PAGE: &str = "/wp-admin/edit-comments.php";

async fn setup() -> (Site, Client, Value, Value) {
    let s = Site::new(false);
    let a = s.admin().await;
    let first = s
        .api(
            &a,
            "POST",
            "comments",
            json!({"post":1,"content":"First","status":"approved"}),
        )
        .await
        .expect(201)
        .json();
    let second = s
        .api(
            &a,
            "POST",
            "comments",
            json!({"post":1,"content":"Second","status":"hold"}),
        )
        .await
        .expect(201)
        .json();
    (s, a, first, second)
}
fn select(row: &Value) -> Value {
    json!({"id":row["id"],"version":row["version"]})
}
async fn current(s: &Site, a: &Client, row: &Value) -> Value {
    s.api(
        a,
        "GET",
        &format!("comments/{}?context=edit", row["id"]),
        Value::Null,
    )
    .await
    .expect(200)
    .json()
}

#[tokio::test]
async fn approved_reply_and_quick_edit_use_the_state_the_moderator_actually_reviewed() {
    let (s, a, first, second) = setup().await;
    assert_eq!(first["can_reply"], true);
    assert_eq!(second["can_reply"], false);
    assert_eq!(first["version"].as_str().unwrap().len(), 64);
    for route in [
        "comments/1",
        "comments/1?context=embed",
        "comments/1?_fields=id,version,can_reply,content",
    ] {
        let public = s
            .api(&Client::default(), "GET", route, Value::Null)
            .await
            .expect(200)
            .json();
        assert!(
            public.get("version").is_none()
                && public.get("can_reply").is_none()
                && public["content"].get("raw").is_none()
        );
    }
    let q = "comments?context=edit&status=all&post=1&search=First&_fields=id,post,parent,author_name,type,date,status,content.raw,version,can_reply";
    let rows = s.api(&a, "GET", q, Value::Null).await.expect(200).json();
    assert_eq!(rows[0]["version"], first["version"]);
    assert_eq!(rows[0]["content"], json!({"raw":"First"}));
    assert!(rows[0].get("author_email").is_none());
    let edited = s
        .api(
            &a,
            "PATCH",
            "comments/1",
            json!({"version":first["version"],"content":"Revised"}),
        )
        .await
        .expect(200)
        .json();
    assert_ne!(first["version"], edited["version"]);
    let stale = json!({"version":first["version"],"status":"spam"});
    s.api(&a, "POST", "comments/1", stale).await.expect(409);
    s.api(
        &a,
        "DELETE",
        &format!(
            "comments/1?force=true&version={}",
            first["version"].as_str().unwrap()
        ),
        Value::Null,
    )
    .await
    .expect(409);
    for version in [json!(null), json!(0), json!("")] {
        s.api(
            &a,
            "POST",
            "comments/1",
            json!({"version":version,"status":"spam"}),
        )
        .await
        .expect(400);
    }
    assert_eq!(current(&s, &a, &first).await, edited);
    let reply = |row: &Value| json!({"post":1,"parent":row["id"],"parent_version":row["version"],"content":"Reply"});
    s.api(&a, "POST", "comments", reply(&first))
        .await
        .expect(409);
    s.api(&a, "POST", "comments", reply(&second))
        .await
        .expect(400);
    let child = s
        .api(&a, "POST", "comments", reply(&edited))
        .await
        .expect(201)
        .json();
    assert_eq!(child["parent"], first["id"]);
    assert_eq!(child["status"], "approved");
    db::set(&s.db(), "thread_comments", "0").unwrap();
    assert_eq!(current(&s, &a, &first).await["can_reply"], false);
    s.api(&a, "POST", "comments", reply(&edited))
        .await
        .expect(400);
    // Clients without the opt-in extension retain the standard WP update.
    s.api(&a, "POST", "comments/1", json!({"status":"hold"}))
        .await
        .expect(200);
}

#[tokio::test]
async fn atomic_moderation_rechecks_all_rows_and_preserves_non_discussion_data() {
    let (mut s, a, first, second) = setup().await;
    let db = s.db();
    db.execute_batch("INSERT INTO wp_comments (comment_ID,comment_post_ID,comment_author,comment_content,comment_approved,comment_type)
        VALUES (900,1,'plugin','not part of discussions','hold','order_note');").unwrap();
    let approve = |items: Value| json!({"status":"approved","items":items});
    let both = json!([select(&first), select(&second)]);
    for input in [
        approve(json!([])),
        approve(json!([select(&first), select(&first)])),
        approve(json!([{"id":1}])),
        approve(json!([{"id":2,"version":second["version"],"content":"ignored"}])),
        json!({"status":"delete","items":both}),
        json!({"items":both,"status":"trash","force":true}),
        approve(json!(vec![select(&first); 21])),
    ] {
        s.api(&a, "POST", ROUTE, input).await.expect(400);
    }
    let hidden = json!([select(&second),{"id":900,"version":first["version"]}]);
    s.api(&a, "POST", ROUTE, approve(hidden)).await.expect(404);
    let modified = s
        .api(&a, "POST", "comments/1", json!({"content":"New text"}))
        .await
        .expect(200)
        .json();
    s.api(
        &a,
        "POST",
        ROUTE,
        approve(json!([select(&second), select(&first)])),
    )
    .await
    .expect(409);
    assert_eq!(current(&s, &a, &second).await, second);
    let selected = json!([select(&modified), select(&second)]);
    db.execute_batch("CREATE TRIGGER simulate_write_error BEFORE UPDATE ON wp_comments WHEN OLD.comment_ID=2 BEGIN SELECT RAISE(ABORT,'quota'); END;").unwrap();
    let input = json!({"status":"trash","items":selected});
    assert!(!matches!(
        s.api(&a, "POST", ROUTE, input).await.status,
        200..=299
    ));
    assert_eq!(current(&s, &a, &modified).await, modified);
    db.execute_batch("DROP TRIGGER simulate_write_error")
        .unwrap();
    let done = s
        .api(&a, "POST", ROUTE, approve(selected.clone()))
        .await
        .expect(200)
        .json();
    assert_eq!(
        done,
        json!({"status":"approved","updated":[2],"unchanged":1})
    );
    s.api(&a, "POST", ROUTE, approve(selected))
        .await
        .expect(409);
    s.reset_server();
    let now = current(&s, &a, &second).await;
    assert_eq!(now["status"], "approved");
    assert_eq!(now["content"], second["content"]);
    assert_ne!(now["version"], second["version"]);
    assert_eq!(
        db.query_row(
            "SELECT comment_approved FROM wp_comments WHERE comment_ID=900",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "hold"
    );
}

#[tokio::test]
async fn discovery_and_moderation_require_a_current_editor_session() {
    let (s, a, first, _) = setup().await;
    let g = Client::default();
    let data = json!({"status":"hold","items":[select(&first)]});
    s.api(&g, "POST", ROUTE, data.clone()).await.expect(401);
    let missing = Client {
        cookie: a.cookie.clone(),
        ..Client::default()
    };
    assert!(matches!(
        s.api(&missing, "POST", ROUTE, data.clone()).await.status,
        401 | 403
    ));
    let guest = s
        .api(&g, "OPTIONS", ROUTE, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(guest, json!([]));
    let db = s.db();
    db.execute("UPDATE wp_users SET role='editor' WHERE ID=1", [])
        .unwrap();
    db::set(&db, "WPLANG", "ja").unwrap();
    let panel = s
        .request(&a, "GET", PAGE, &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(panel.contains("data-comments-catalog=") && panel.contains("クイック編集"));
    let index = s
        .request(&a, "GET", "/wp-json/wp/v2?context=help", &[], vec![])
        .await
        .expect(200)
        .json();
    let options = s.api(&a, "OPTIONS", ROUTE, Value::Null).await;
    assert_eq!(options.headers["allow"], "POST");
    assert_eq!(options.json(), index["routes"]["/wp/v2/comments/moderate"]);
    assert_eq!(
        options.json()["endpoints"][0]["args"]["items"]["maxItems"],
        20
    );
    s.api(&a, "POST", ROUTE, data).await.expect(200);
    let latest = current(&s, &a, &first).await;
    db.execute("UPDATE wp_users SET role='author' WHERE ID=1", [])
        .unwrap();
    s.request(&a, "GET", PAGE, &[], vec![]).await.expect(403);
    s.api(
        &a,
        "POST",
        ROUTE,
        json!({"status":"approved","items":[select(&latest)]}),
    )
    .await
    .expect(403);
    s.api(
        &a,
        "POST",
        "comments/1",
        json!({"version":latest["version"],"content":"Denied"}),
    )
    .await
    .expect(403);
    assert_eq!(
        s.api(&a, "OPTIONS", ROUTE, Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
}
