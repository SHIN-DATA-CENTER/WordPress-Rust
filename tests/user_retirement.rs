//! Synthetic local accounts only; no external database or account.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, db};

async fn setup(site: &Site, operator: &Client, name: &str, role: &str) -> (i64, Client) {
    let secret = auth::random();
    let row=site.api(operator,"POST","users",json!({"username":name,"email":format!("{name}@example.test"),"password":secret,"roles":[role]})).await.expect(201).json();
    (row["id"].as_i64().unwrap(), site.login(name, &secret).await)
}
fn review_path(id: i64, to: i64) -> String {
    format!("users/{id}?context=edit&wpr_reassign={to}&_fields=wpr_reassignment")
}
async fn plan(site: &Site, a: &Client, id: i64, to: i64) -> Value {
    let item = site
        .api(a, "GET", &review_path(id, to), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(item.as_object().unwrap().len(), 1);
    item["wpr_reassignment"].clone()
}
fn approve(item: &Value, discard: bool) -> String {
    format!(
        "users/{}?force=true&reassign={}&wpr_review={}&wpr_discard_private={discard}",
        item["from"],
        item["to"],
        item["plan_sha256"].as_str().unwrap()
    )
}
fn count(site: &Site, sql: &str, id: i64) -> i64 {
    site.db().query_row(sql, [id], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn reviewed_retirement_never_transfers_private_work_or_overwrites_an_owners_autosave() {
    let mut s = Site::new(true);
    let admin = s.admin().await;
    let (id, u) = setup(&s, &admin, "retiring", "administrator").await;
    db::set(&s.db(), "permalink_structure", "/%author%/%postname%/").unwrap();
    let first = s
        .api(
            &u,
            "POST",
            "posts",
            json!({"title":"Entry","slug":"entry","status":"publish","content":"Old version"}),
        )
        .await
        .expect(201)
        .json();
    let post = first["id"].as_i64().unwrap();
    let uri = format!("posts/{post}");
    let current = s
        .api(&u, "POST", &uri, json!({"content":"Current edition"}))
        .await
        .expect(200)
        .json();
    let old = url::Url::parse(first["link"].as_str().unwrap()).unwrap();
    assert!(old.path().contains("/retiring/"));
    let autosaves = format!("{uri}/autosaves");
    for (actor, text) in [(&admin, "Destination autosave"), (&u, "Personal scratch")] {
        s.api(
            actor,
            "POST",
            &autosaves,
            json!({"title":"A","content":text,"version":current["version"]}),
        )
        .await
        .expect(201);
    }
    s.api(
        &u,
        "POST",
        "templates/paper//front-page/autosaves",
        json!({"version":0,"autosave_id":0,"content":"<main>Private design {{content}}</main>"}),
    )
    .await
    .expect(201);
    s.db().execute("INSERT INTO wp_comments(comment_post_ID,comment_author,comment_author_email,comment_content,comment_approved,user_id) VALUES (?1,'Original commenter','saved@example.test','Retained','approved',?2)",rusqlite::params![post,id]).unwrap();
    let reviewed = plan(&s, &admin, id, 1).await;
    assert_eq!(reviewed["content"], 1);
    assert_eq!(reviewed["former_paths"], 1);
    assert_eq!(reviewed["private_autosaves"], 1);
    assert_eq!(reviewed["private_templates"], 1);
    assert_eq!(reviewed["retained_comments"], 1);
    assert_eq!(reviewed["revisions"], 1);
    for value in [
        "Personal scratch",
        "Destination autosave",
        "Private design",
        "Retained",
        "saved@example.test",
    ] {
        assert!(!reviewed.to_string().contains(value));
    }
    for path in [
        format!("users/{id}?force=true&reassign=1"),
        approve(&reviewed, false),
    ] {
        s.api(&admin, "DELETE", &path, Value::Null)
            .await
            .expect(409);
    }
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM revisions WHERE post_id=? AND autosave=1",
            post
        ),
        2
    );
    s.api(&u,"POST",&autosaves,json!({"title":"New","content":"Updated private working copy","version":current["version"]})).await.expect(201);
    s.api(&admin, "DELETE", &approve(&reviewed, true), Value::Null)
        .await
        .expect(409);
    let fresh = plan(&s, &admin, id, 1).await;
    assert_ne!(reviewed["plan_sha256"], fresh["plan_sha256"]);
    let done = s
        .api(&admin, "DELETE", &approve(&fresh, true), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(done["deleted"], true);
    assert!(!done.to_string().contains("Updated private working copy"));
    s.reset_server();
    s.api(&u, "GET", "users/me?context=edit", Value::Null)
        .await
        .expect(401);
    assert_eq!(
        count(&s, "SELECT count(*) FROM wp_usermeta WHERE user_id=?", id),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM wp_comments WHERE comment_post_ID=? AND user_id IS NULL AND comment_author_email='saved@example.test'",
            post
        ),
        1
    );
    let draft = s
        .api(&admin, "GET", &autosaves, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(draft.as_array().unwrap().len(), 1);
    assert_eq!(draft[0]["content"]["raw"], "Destination autosave");
    let now = s
        .api(&admin, "GET", &format!("{uri}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(now["author"], 1);
    assert_eq!(now["version"], current["version"].as_i64().unwrap() + 1);
    s.api(
        &admin,
        "POST",
        &uri,
        json!({"title":"Stale","version":current["version"]}),
    )
    .await
    .expect(409);
    let moved = s.visit(old.path()).await;
    assert_eq!(
        moved.expect(301).headers["location"].to_str().unwrap(),
        now["link"].as_str().unwrap()
    );
    let new_url = url::Url::parse(now["link"].as_str().unwrap()).unwrap();
    assert!(
        s.visit(new_url.path())
            .await
            .expect(200)
            .text()
            .contains("Current edition")
    );
}

#[tokio::test]
async fn non_admin_self_ineligible_recipient_and_changed_content_are_guarded() {
    let s = Site::new(true);
    let a = s.admin().await;
    let (id, u) = setup(&s, &a, "handover", "editor").await;
    let (author, _) = setup(&s, &a, "writer", "author").await;
    let item = s
        .api(
            &u,
            "POST",
            "pages",
            json!({"title":"Keep me","status":"private"}),
        )
        .await
        .expect(201)
        .json();
    s.api(&u, "GET", &review_path(id, 1), Value::Null)
        .await
        .expect(403);
    s.api(&a, "GET", &review_path(1, id), Value::Null)
        .await
        .expect(403);
    s.api(&a, "GET", &review_path(id, author), Value::Null)
        .await
        .expect(400);
    s.api(
        &a,
        "GET",
        &format!("users/{id}?wpr_reassign=1"),
        Value::Null,
    )
    .await
    .expect(400);
    let before = plan(&s, &a, id, 1).await;
    assert_eq!(before["nonpublic_or_protected"], 1);
    let uri = format!("pages/{}", item["id"]);
    s.api(&u, "POST", &uri, json!({"title":"Changed"}))
        .await
        .expect(200);
    s.api(&a, "DELETE", &approve(&before, false), Value::Null)
        .await
        .expect(409);
    let fresh = plan(&s, &a, id, 1).await;
    s.api(&a, "DELETE", &approve(&fresh, true), Value::Null)
        .await
        .expect(409);
    s.api(&a, "DELETE", &approve(&fresh, false), Value::Null)
        .await
        .expect(200);
    let page = s
        .api(&a, "GET", &format!("{uri}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(page["status"], "private");
    assert_eq!(page["author"], 1);
    assert_eq!(page["title"]["raw"], "Changed");
}
