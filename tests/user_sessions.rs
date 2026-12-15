mod common;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, network};

const ACTION: &str = "/wp-admin/admin-ajax.php";
async fn actor(s: &Site, login: &str, role: &str) -> (i64, Client, Client) {
    let admin = s.admin().await;
    let pw = auth::random();
    let result=s.api(&admin,"POST","users",json!({
        "username":login,"password":pw,"roles":[role],"email":format!("{login}@example.test"),"locale":"ja"
    })).await.expect(201).json();
    (
        result["id"].as_i64().unwrap(),
        s.login(login, &pw).await,
        s.login(login, &pw).await,
    )
}
async fn logout(s: &Site, client: &Client, target: i64, expected: u16) -> Value {
    let response = s
        .request(
            client,
            "POST",
            ACTION,
            &[("content-type", "application/json")],
            json!({"action":"destroy-sessions","user_id":target})
                .to_string()
                .into_bytes(),
        )
        .await;
    response.expect(expected);
    assert_eq!(response.headers["cache-control"], "private, no-store");
    assert!(!response.headers.contains_key("set-cookie"));
    response.json()
}
async fn valid(s: &Site, client: &Client, yes: bool) {
    s.api(client, "GET", "users/me?context=edit", Value::Null)
        .await
        .expect(if yes { 200 } else { 401 });
}

#[tokio::test]
async fn other_sessions_are_ended_without_resetting_profile_or_api_credentials() {
    let mut s = Site::new(true);
    let (id, here, there) = actor(&s, "writer", "subscriber").await;
    let profile = s
        .request(&here, "GET", "/wp-admin/profile.php", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(profile.contains("他のすべての端末からログアウト"));
    assert!(profile.contains(&format!("data-current-user=\"{id}\"")));
    let key = s
        .api(
            &here,
            "POST",
            "users/me/application-passwords",
            json!({"name":"Editor client"}),
        )
        .await
        .expect(201)
        .json();
    let app = Client {
        basic: format!(
            "Basic {}",
            STANDARD.encode(format!("writer:{}", key["password"].as_str().unwrap()))
        ),
        ..Client::default()
    };
    valid(&s, &app, true).await;
    logout(&s, &app, id, 401).await;
    valid(&s, &there, true).await;
    let reply = logout(&s, &here, id, 200).await;
    assert_eq!(reply["success"], true);
    assert_eq!(reply["data"]["removed"], 1);
    assert_eq!(reply["data"]["kept_current"], true);
    assert!(!reply.to_string().contains(&there.nonce) && !reply.to_string().contains(&here.nonce));
    s.reset_server();
    valid(&s, &here, true).await;
    valid(&s, &there, false).await;
    valid(&s, &app, true).await;
    assert_eq!(logout(&s, &here, id, 200).await["data"]["removed"], 0);
    let new = s.admin().await;
    valid(&s, &new, true).await;
}

#[tokio::test]
async fn admin_can_end_another_users_interactive_sessions_but_not_an_operator() {
    let s = Site::new(true);
    let mut admin = s.admin().await;
    let (id, one, two) = actor(&s, "editor", "editor").await;
    logout(&s, &one, 1, 403).await;
    valid(&s, &admin, true).await;
    let form = format!("action=destroy-sessions&user_id={id}&nonce={}", admin.nonce);
    let nonce = std::mem::take(&mut admin.nonce);
    let reply = s
        .request(
            &admin,
            "POST",
            ACTION,
            &[("content-type", "application/x-www-form-urlencoded")],
            form.into_bytes(),
        )
        .await
        .expect(200)
        .json();
    admin.nonce = nonce;
    assert_eq!(reply["data"]["kept_current"], false);
    assert_eq!(reply["data"]["removed"], 2);
    valid(&s, &one, false).await;
    valid(&s, &two, false).await;
    valid(&s, &admin, true).await;
    let (owner, operator, other) = actor(&s, "operator", "administrator").await;
    s.db().execute("INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(?,'_wpr_network_operator','1')",[owner]).unwrap();
    assert!(network::operator(&s.db(), owner).unwrap());
    logout(&s, &admin, owner, 403).await;
    valid(&s, &operator, true).await;
    valid(&s, &other, true).await;
    assert_eq!(
        logout(&s, &operator, owner, 200).await["data"]["removed"],
        1
    );
    valid(&s, &other, false).await;
    valid(&s, &operator, true).await;
    assert!(network::operator(&s.db(), owner).unwrap());
    let users = s
        .request(&operator, "GET", "/wp-admin/users.php", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(users.contains("ユーザーをログアウト"));
}

#[tokio::test]
async fn browser_action_requires_post_explicit_target_and_current_session_nonce() {
    let s = Site::new(true);
    let current = s.admin().await;
    let other = s.admin().await;
    let cookie = Client {
        cookie: current.cookie.clone(),
        ..Client::default()
    };
    logout(&s, &Client::default(), 1, 401).await;
    logout(&s, &cookie, 1, 403).await;
    logout(&s, &current, 0, 400).await;
    logout(&s, &current, 99, 404).await;
    let post = b"action=destroy-sessions&user_id=1".to_vec();
    let headers = [("content-type", "application/x-www-form-urlencoded")];
    s.request(
        &cookie,
        "POST",
        &format!("{ACTION}?_wpnonce={}", current.nonce),
        &headers,
        post.clone(),
    )
    .await
    .expect(403);
    s.request(
        &current,
        "POST",
        ACTION,
        &headers,
        b"action=destroy-sessions&nonce=unrelated&user_id=1".to_vec(),
    )
    .await
    .expect(403);
    let _ = s
        .request(
            &current,
            "GET",
            &format!("{ACTION}?action=destroy-sessions&user_id=1"),
            &[],
            vec![],
        )
        .await;
    valid(&s, &other, true).await;
    let json = logout(&s, &current, 1, 200).await;
    assert_eq!(json["data"]["removed"], 1);
    logout(&s, &other, 1, 401).await;
    valid(&s, &current, true).await;
}
