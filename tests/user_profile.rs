mod common;
use common::{Client, Site};
use serde_json::{Value, json};

async fn read(site: &Site, actor: &Client, route: &str) -> Value {
    site.api(actor, "GET", route, Value::Null)
        .await
        .expect(200)
        .json()
}

#[tokio::test]
async fn per_user_language_is_persistent_and_never_changes_site_or_another_admin_session() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let pass = wordpress_rust::auth::random();
    let created = site
        .api(
            &admin,
            "POST",
            "users",
            json!({
                "username":"artist","email":"artist@example.test","password":pass,"name":"Artist",
                "first_name":"花子","last_name":"山田","nickname":"はな","locale":"ja",
            }),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(created["nickname"], "はな");
    assert_eq!(created["locale"], "ja");
    let artist = site.login("artist", &pass).await;
    site.reset_server();
    let details = read(&site, &artist, "users/me?context=edit").await;
    for field in ["first_name", "last_name", "nickname", "locale", "name"] {
        assert_eq!(details[field], created[field]);
    }
    for (path, catalog, phrase) in [
        ("/wp-admin/", "dashboard", "最近公開した投稿"),
        ("/wp-admin/profile.php", "profile", "管理画面の言語"),
    ] {
        let html = site
            .request(&artist, "GET", path, &[], vec![])
            .await
            .expect(200)
            .text();
        assert!(html.contains(phrase) && html.contains(r#"<html lang="ja">"#));
        assert!(html.contains(&format!("data-{catalog}-catalog=")));
        assert!(!html.contains("data-settings-catalog="));
    }
    let base = site
        .request(&admin, "GET", "/wp-admin/", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(base.contains(r#"<html lang="en">"#));
    assert!(
        site.visit("/")
            .await
            .expect(200)
            .text()
            .contains(r#"<html lang="en">"#)
    );
    let change = site
        .api(
            &artist,
            "POST",
            "users/me",
            json!({"locale":"en_US","nickname":"New alias"}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(change["first_name"], "花子");
    assert_eq!(change["name"], "Artist");
    assert_eq!(change["wpr_locale_preference"], "en_US");
    site.api(&admin, "POST", "settings", json!({"language":"ja"}))
        .await
        .expect(200);
    let explicit = read(
        &site,
        &artist,
        "users/me?context=edit&_fields=locale,wpr_locale_preference",
    )
    .await;
    assert_eq!(
        explicit,
        json!({"locale":"en_US","wpr_locale_preference":"en_US"})
    );
    let inherited = site
        .api(&artist, "POST", "users/me", json!({"locale":""}))
        .await
        .expect(200)
        .json();
    assert_eq!(inherited["wpr_locale_preference"], "");
    assert_eq!(inherited["locale"], "ja");
    let inherited_html = site
        .request(&artist, "GET", "/wp-admin/", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(inherited_html.contains(r#"<html lang="ja">"#));
    let users = site
        .request(&admin, "GET", "/wp-admin/users.php", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(users.contains("権限グループ") && users.contains("data-users-catalog="));
}

#[tokio::test]
async fn private_fields_are_edit_only_and_validation_is_atomic() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let current = read(&site, &admin, "users/me?context=edit").await;
    assert_eq!(current["nickname"], current["username"]);
    let amended=site.api(&admin,"POST","users/me",json!({
        "first_name":"PrivateFirst","last_name":"PrivateLast","nickname":"PrivateNick","locale":"ja"
    })).await.expect(200).json();
    let post = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Summary","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let id = post["id"].as_i64().unwrap();
    let list = read(&site, &admin, "users?context=edit").await;
    assert_eq!(list[0]["first_name"], "PrivateFirst");
    let author =
        read(&site, &guest, &format!("posts/{id}?_embed=author")).await["_embedded"]["author"][0]
            .clone();
    for user in [
        read(&site, &guest, "users/1").await,
        read(&site, &admin, "users/me?context=view").await,
        read(&site, &guest, "users/1?context=embed").await,
        read(&site, &guest, "users").await[0].clone(),
        author,
    ] {
        assert_eq!(user["id"], 1);
        for field in [
            "first_name",
            "last_name",
            "nickname",
            "locale",
            "wpr_locale_preference",
            "email",
        ] {
            assert!(user.get(field).is_none(), "{field}");
        }
        assert!(!user.to_string().contains("Private"));
    }
    for invalid in [
        json!({"locale":"ja-JP","name":"Not saved"}),
        json!({"locale":null}),
        json!({"first_name":false}),
        json!({"last_name":"a".repeat(251)}),
        json!({"nickname":" "}),
        json!({"locale":"en_US","nickname":"<markup>"}),
        json!({"locale":"en_US","url":"not a URL"}),
    ] {
        site.api(&admin, "POST", "users/me", invalid)
            .await
            .expect(400);
        assert_eq!(read(&site, &admin, "users/me?context=edit").await, amended);
    }
}

#[tokio::test]
async fn direct_admin_routes_match_their_navigation_permissions_and_deleted_profiles_are_removed() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let pass = wordpress_rust::auth::random();
    let person = site
        .api(
            &admin,
            "POST",
            "users",
            json!({
                "username":"reader","email":"reader@example.test","password":pass,"locale":"ja"
            }),
        )
        .await
        .expect(201)
        .json();
    let id = person["id"].as_i64().unwrap();
    let reader = site.login("reader", &pass).await;
    for path in [
        "users.php",
        "themes.php",
        "options-general.php",
        "edit.php",
        "edit-tags.php",
        "edit-comments.php",
        "upload.php",
        "plugins.php",
        "site-editor.php",
        "post-new.php",
        "private-drafts.js",
    ] {
        site.request(&reader, "GET", &format!("/wp-admin/{path}"), &[], vec![])
            .await
            .expect(403);
    }
    site.api(&reader, "POST", "users/1", json!({"locale":"ja"}))
        .await
        .expect(403);
    site.api(
        &reader,
        "POST",
        "users/me",
        json!({"roles":["editor"],"locale":"en_US"}),
    )
    .await
    .expect(403);
    assert_eq!(
        read(&site, &reader, "users/me?context=edit").await["locale"],
        "ja"
    );
    let before = read(&site, &admin, "users/me?context=edit").await;
    assert_eq!(before["wpr_locale_preference"], "");
    let deleted = site
        .api(
            &admin,
            "DELETE",
            &format!("users/{id}?force=true&reassign=1"),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(deleted["previous"]["locale"], "ja");
    assert_eq!(
        wordpress_rust::db::opt(&site.db(), &format!("_wpr_profile_v1_{id}"), "removed").unwrap(),
        "removed"
    );
}
