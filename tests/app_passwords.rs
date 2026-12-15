mod common;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::auth;

const APPLICATION_PASSWORDS: &str = "users/me/application-passwords";

struct AppKey {
    id: String,
    secret: String,
}

impl AppKey {
    async fn issue(site: &Site, actor: &Client, name: &str) -> Self {
        let reply = site
            .api(actor, "POST", APPLICATION_PASSWORDS, json!({"name":name}))
            .await;
        let issued = reply.expect(201).json();
        assert_eq!(issued["name"], name);
        let key = Self {
            id: issued["uuid"].as_str().unwrap().into(),
            secret: issued["password"].as_str().unwrap().into(),
        };
        assert!(key.secret.len() == 64 && key.secret.bytes().all(|c| c.is_ascii_hexdigit()));
        key
    }

    fn path(&self) -> String {
        format!("{APPLICATION_PASSWORDS}/{}", self.id)
    }

    fn client(&self, login: &str) -> Client {
        basic(login, &self.secret)
    }
}

fn basic(login: &str, pass: &str) -> Client {
    Client {
        basic: format!("Basic {}", STANDARD.encode(format!("{login}:{pass}"))),
        ..Default::default()
    }
}

async fn author(site: &Site, admin: &Client) -> (i64, Client) {
    let pw = auth::random();
    let person = site
        .api(
            admin,
            "POST",
            "users",
            json!({
                "username":"writer","email":"writer@example.test","password":pw,"roles":["author"]
            }),
        )
        .await
        .expect(201)
        .json();
    (
        person["id"].as_i64().unwrap(),
        site.login("writer", &pw).await,
    )
}

#[tokio::test]
async fn independent_named_secrets_are_revealed_once_and_revoke_individually() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let exporter = AppKey::issue(&site, &admin, "nightly export").await;
    let feed = AppKey::issue(&site, &admin, "feed builder").await;
    assert!(exporter.secret != feed.secret);
    assert!(exporter.id != feed.id);
    let db = site.db();
    let stored = db
        .query_row(
            "SELECT token_hash FROM app_passwords WHERE uuid=?",
            [&exporter.id],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    assert!(stored == auth::digest(&exporter.secret) && stored != exporter.secret);
    site.api(
        &admin,
        "POST",
        APPLICATION_PASSWORDS,
        json!({"name":"nightly export"}),
    )
    .await
    .expect(409);
    let listing = site
        .api(&admin, "GET", APPLICATION_PASSWORDS, Value::Null)
        .await;
    let detail = site.api(&admin, "GET", &exporter.path(), Value::Null).await;
    for reply in [&listing, &detail] {
        let body = reply.expect(200).text();
        assert!(
            !body.contains(&exporter.secret)
                && !body.contains(&feed.secret)
                && !body.contains(&stored)
        );
    }
    assert_eq!(listing.json().as_array().unwrap().len(), 2);
    let metadata = detail.json();
    assert_eq!(metadata["uuid"], exporter.id);
    assert_eq!(metadata["name"], "nightly export");
    assert!(metadata["created"].as_str().unwrap().contains('T'));
    assert!(metadata["last_used"].is_null() && metadata.get("password").is_none());
    let old = exporter.client("admin");
    let keep = feed.client("admin");
    for client in [&old, &keep] {
        site.api(client, "GET", "users/me", Value::Null)
            .await
            .expect(200);
    }
    let deleted = site
        .api(&admin, "DELETE", &exporter.path(), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(deleted, json!({"deleted":true}));
    site.api(&old, "GET", "users/me", Value::Null)
        .await
        .expect(401);
    site.api(&keep, "GET", "users/me", Value::Null)
        .await
        .expect(200);
    site.api(&admin, "GET", &exporter.path(), Value::Null)
        .await
        .expect(404);
    site.api(&admin, "GET", &feed.path(), Value::Null)
        .await
        .expect(200);
}

#[tokio::test]
async fn basic_is_rest_only_and_cannot_manage_application_credentials() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let (user_id, writer) = author(&site, &admin).await;
    let own = AppKey::issue(&site, &writer, "writer client").await;
    let api = own.client("writer");
    let external = format!("users/{user_id}/application-passwords");
    let private_path = format!("{external}/{}", own.id);
    for (method, path, body) in [
        ("GET", external.as_str(), Value::Null),
        ("POST", external.as_str(), json!({"name":"new client"})),
        ("GET", private_path.as_str(), Value::Null),
        ("DELETE", private_path.as_str(), Value::Null),
    ] {
        // These endpoints require the owner's interactive session, even for administrators.
        for client in [&admin, &api] {
            site.api(client, method, path, body.clone())
                .await
                .expect(403);
        }
    }
    let identity = site
        .api(&api, "GET", "users/me?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(identity["id"], user_id);
    assert_eq!(identity["roles"], json!(["author"]));
    site.api(&api, "POST", "posts", json!({"title":"Owned draft"}))
        .await
        .expect(201);
    site.api(&api, "GET", "settings", Value::Null)
        .await
        .expect(403);
    let dashboard = site.request(&api, "GET", "/wp-admin/", &[], vec![]).await;
    assert_eq!(dashboard.expect(303).headers["location"], "/wp-login.php");
    // A valid account password is not an application password, nor should a
    // basic-auth rejection silently fall back to an interactive cookie.
    let mut interactive = admin.clone();
    interactive.basic = basic("admin", &site.password).basic;
    site.api(&interactive, "GET", "users/me", Value::Null)
        .await
        .expect(401);
    site.api(&writer, "GET", &private_path, Value::Null)
        .await
        .expect(200);
    site.api(
        &admin,
        "POST",
        &format!("users/{user_id}"),
        json!({"roles":["subscriber"]}),
    )
    .await
    .expect(200);
    site.api(&api, "GET", "users/me", Value::Null)
        .await
        .expect(401);
}

#[tokio::test]
async fn last_used_is_coarse_per_key_and_only_valid_credentials_update_it() {
    let site = Site::new(true);
    let owner = site.admin().await;
    let key = AppKey::issue(&site, &owner, "batch client").await;
    let unrelated = AppKey::issue(&site, &owner, "unrelated client").await;
    let when_used = |key: &AppKey| {
        site.db()
            .query_row(
                "SELECT last_used FROM app_passwords WHERE uuid=?",
                [&key.id],
                |row| row.get::<_, Option<String>>(0),
            )
            .unwrap()
    };
    let wrong_owner = key.client("not-the-owner");
    site.api(&wrong_owner, "GET", "users/me", Value::Null)
        .await
        .expect(401);
    assert!(when_used(&key).is_none());
    let valid = key.client("admin");
    site.api(&valid, "GET", "users/me", Value::Null)
        .await
        .expect(200);
    let day = when_used(&key).unwrap();
    assert!(when_used(&unrelated).is_none());
    let db = site.db();
    // Relative fixture timestamps avoid sleeps and wall-clock races.
    let stamp = |relative: &str| {
        db.execute(
            "UPDATE app_passwords SET last_used=datetime('now',?) WHERE uuid=?",
            [relative, &key.id],
        )
        .unwrap();
        when_used(&key).unwrap()
    };
    let recent = stamp("-1 hour");
    site.api(&valid, "GET", "users/me", Value::Null)
        .await
        .expect(200);
    assert_eq!(when_used(&key).as_deref(), Some(recent.as_str()));
    let expired = stamp("-2 days");
    site.api(&valid, "GET", "users/me", Value::Null)
        .await
        .expect(200);
    let refreshed = when_used(&key).unwrap();
    assert!(refreshed > expired && refreshed >= day);
    assert!(when_used(&unrelated).is_none());
    let metadata = site
        .api(&owner, "GET", &key.path(), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(metadata["last_used"], refreshed);
    assert!(metadata.get("last_ip").is_none());
}
