mod common;
use common::Site;
use serde_json::{Value, json};

#[tokio::test]
async fn stale_trash_is_rejected_and_status_roundtrip_keeps_working_copy() {
    let site = Site::new(true);
    let admin = site.admin().await;
    for collection in ["posts", "pages"] {
        let created = site
            .api(
                &admin,
                "POST",
                collection,
                json!({"title":"Saved","content":"First","status":"draft"}),
            )
            .await
            .expect(201)
            .json();
        let item = format!("{collection}/{}", created["id"]);
        let description = site
            .api(&admin, "OPTIONS", &item, Value::Null)
            .await
            .expect(200)
            .json();
        let delete = description["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|route| route["methods"] == json!(["DELETE"]))
            .unwrap();
        assert_eq!(
            delete["args"]["version"],
            json!({"type":"integer","required":false})
        );
        let rows=site.api(&admin,"GET",&format!("{collection}?context=edit&status=any&per_page=20&page=1&_fields=id,title,status,modified,link,version,parent"),Value::Null).await.expect(200).json();
        assert_eq!(rows[0]["version"], 1);
        let autosaves = format!("{item}/autosaves");
        site.api(
            &admin,
            "POST",
            &autosaves,
            json!({"content":"Working draft","version":1,"autosave_id":0}),
        )
        .await
        .expect(201);
        site.api(
            &admin,
            "POST",
            &item,
            json!({"version":1,"status":"pending"}),
        )
        .await
        .expect(200);
        let stale = site
            .api(&admin, "DELETE", &format!("{item}?version=1"), Value::Null)
            .await
            .expect(409)
            .json();
        assert_eq!(stale["code"], "rest_conflict");
        site.api(
            &admin,
            "DELETE",
            &format!("{item}?version=broken"),
            Value::Null,
        )
        .await
        .expect(400);
        let current = site
            .api(&admin, "GET", &format!("{item}?context=edit"), Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(current["version"], 2);
        assert_eq!(current["status"], "pending");
        let trashed = site
            .api(&admin, "DELETE", &format!("{item}?version=2"), Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(trashed["version"], 3);
        assert_eq!(trashed["status"], "trash");
        site.api(&admin, "POST", &item, json!({"status":"draft","version":2}))
            .await
            .expect(409);
        let restored = site
            .api(&admin, "POST", &item, json!({"status":"draft","version":3}))
            .await
            .expect(200)
            .json();
        assert_eq!(restored["version"], 4);
        assert_eq!(restored["status"], "draft");
        assert_eq!(restored["content"]["raw"], "First");
        assert_eq!(restored["date"], created["date"]);
        let copies = site
            .api(&admin, "GET", &autosaves, Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(copies[0]["content"]["raw"], "Working draft");
    }
}

#[tokio::test]
async fn nonce_and_edit_permission_are_checked_before_the_delete_precondition() {
    let site = Site::new(true);
    let admin = site.admin().await;
    site.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Only an editor may change this","status":"publish"}),
    )
    .await
    .expect(201);
    let password = wordpress_rust::auth::random();
    site.api(&admin,"POST","users",json!({"username":"helper","email":"helper@example.test","password":password,"roles":["contributor"]})).await.expect(201);
    let contributor = site.login("helper", &password).await;
    let mut no_nonce = admin.clone();
    no_nonce.nonce.clear();
    for actor in [&contributor, &no_nonce] {
        for guard in ["version=1", "version=2"] {
            site.api(actor, "DELETE", &format!("posts/1?{guard}"), Value::Null)
                .await
                .expect(403);
        }
    }
    let original = site
        .api(&admin, "GET", "posts/1?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(original["status"], "publish");
    assert_eq!(original["version"], 1);
    // A contributor can submit their own post, but not publish it.
    let draft = site
        .api(
            &contributor,
            "POST",
            "posts",
            json!({"title":"My own draft"}),
        )
        .await
        .expect(201)
        .json();
    let own = format!("posts/{}", draft["id"]);
    site.api(
        &contributor,
        "POST",
        &own,
        json!({"version":1,"status":"publish"}),
    )
    .await
    .expect(403);
    site.api(
        &contributor,
        "POST",
        &own,
        json!({"version":1,"status":"pending"}),
    )
    .await
    .expect(200);
    site.api(
        &contributor,
        "DELETE",
        &format!("{own}?version=2"),
        Value::Null,
    )
    .await
    .expect(200);
}
