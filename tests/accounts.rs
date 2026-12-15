mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{accounts, auth};
const JSON: &[(&str, &str)] = &[("content-type", "application/json")];
#[tokio::test]
async fn reset_is_local_one_time_short_lived_and_revokes_sessions() {
    let site = Site::new(true);
    let admin = site.admin().await;
    site.visit("/wp-login.php?action=lostpassword")
        .await
        .expect(200);
    site.api(
        &admin,
        "POST",
        "users/me/application-passwords",
        json!({"name":"Client"}),
    )
    .await
    .expect(201);
    let db = site.db();
    let expired = accounts::issue_reset(&db, "admin").unwrap();
    db.execute(
        "UPDATE wp_usermeta SET meta_value='0' WHERE meta_key='_wpr_reset_until'",
        [],
    )
    .unwrap();
    site.visit(&format!(
        "/wp-login.php?action=rp&login=admin&key={expired}"
    ))
    .await
    .expect(403);
    let key = accounts::issue_reset(&db, "admin").unwrap();
    let form = site
        .visit(&format!("/wp-login.php?action=rp&login=admin&key={key}"))
        .await;
    assert_eq!(form.expect(200).headers["referrer-policy"], "no-referrer");
    let password = auth::random();
    let change = json!({"login":"admin","key":key,"pass1":password,"pass2":password})
        .to_string()
        .into_bytes();
    let guest = Client::default();
    site.request(
        &guest,
        "POST",
        "/wp-login.php?action=resetpass",
        JSON,
        change.clone(),
    )
    .await
    .expect(303);
    site.request(
        &guest,
        "POST",
        "/wp-login.php?action=resetpass",
        JSON,
        change,
    )
    .await
    .expect(403);
    site.api(&admin, "GET", "settings", Value::Null)
        .await
        .expect(401);
    assert_eq!(
        db.query_row("SELECT count(*) FROM app_passwords", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    let next = site.login("admin", &password).await;
    site.api(
        &next,
        "POST",
        "users/me",
        json!({"email":"new@example.test"}),
    )
    .await
    .expect(400);
    site.api(
        &next,
        "POST",
        "users/me",
        json!({"email":"new@example.test","current_password":password}),
    )
    .await
    .expect(200);
}
#[tokio::test]
async fn closed_by_default_registration_only_creates_subscribers() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let url = "/wp-login.php?action=register";
    site.visit(url).await.expect(403);
    site.api(
        &admin,
        "POST",
        "settings",
        json!({"users_can_register":true}),
    )
    .await
    .expect(200);
    site.visit(url).await.expect(200);
    let password = auth::random();
    let body = json!({"user_login":"visitor","user_email":"visitor@example.test","password":password,"role":"editor"});
    site.request(
        &Client::default(),
        "POST",
        url,
        JSON,
        body.to_string().into_bytes(),
    )
    .await
    .expect(303);
    let session = site.login("visitor", &password).await;
    let view = site
        .api(&session, "GET", "users/me?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(view["roles"], json!(["subscriber"]));
    site.api(&session, "POST", "posts", json!({"title":"Restricted"}))
        .await
        .expect(403);
}
