mod common;
use common::{BASE, Client, Reply, Site};
use serde_json::{Value, json};
use std::{
    path::Path,
    process::{Command, Output},
};
use wordpress_rust::{accounts, auth, data::Data, db, web::App};

fn invoke(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .args(args)
        .env("WP_DATA_DIR", root)
        .env("WP_ORIGIN", BASE)
        .env("WP_LISTEN", "127.0.0.1:8787")
        .env_remove("WP_SETUP_KEY")
        .env_remove("WP_SITE")
        .env_remove("WP_ADMIN_PASSWORD")
        .env_remove("WP_USER_PASSWORD")
        .output()
        .unwrap()
}
fn cli(root: &Path, args: &[&str]) -> Value {
    let r = invoke(root, args);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    serde_json::from_slice(&r.stdout).unwrap()
}
fn member(s: &Site, args: &[&str]) -> Value {
    cli(s.temp.path(), &[&["network", "member"][..], args].concat())
}
fn grant(s: &Site, role: &str) -> Value {
    member(s, &["grant", "journal", "admin", role])
}
fn install(s: &Site, key: &str, login: &str) -> String {
    let mut settings = Data::default();
    settings.set("empty", true);
    settings.set("title", format!("Club & {key}"));
    settings.set("user", login);
    settings.set("email", "custodian@example.test");
    let pw = auth::random();
    db::install(
        &db::site_path(s.temp.path(), key).unwrap(),
        &format!("{BASE}/sites/{key}"),
        &settings,
        &pw,
    )
    .unwrap();
    pw
}
fn child(s: &Site) -> rusqlite::Connection {
    db::open(&db::site_path(s.temp.path(), "journal").unwrap(), false).unwrap()
}
async fn get(s: &Site, client: &Client, path: &str) -> Reply {
    s.request(client, "GET", path, &[], vec![]).await
}
async fn post(s: &Site, client: &Client, path: &str, data: Value) -> Reply {
    s.request(
        client,
        "POST",
        path,
        &[("content-type", "application/json")],
        serde_json::to_vec(&data).unwrap(),
    )
    .await
}
const PAGE: &str = "/wp-admin/my-sites.php";
const ME: &str = "/sites/journal/wp-json/wp/v2/users/me?context=edit";
const DASH: &str = "/sites/journal/wp-admin/";
const NONCE: &str = "/sites/journal/wp-admin/admin-ajax.php?action=rest-nonce";

async fn switch(s: &Site, root: &Client, key: &str, nonce: &str) -> Reply {
    let body = format!("site={key}&_wpnonce={nonce}");
    let browser = Client {
        cookie: root.cookie.clone(),
        ..Default::default()
    };
    s.request(
        &browser,
        "POST",
        PAGE,
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", BASE),
        ],
        body.into_bytes(),
    )
    .await
}
async fn opened(s: &Site, root: &Client) -> Client {
    let response = switch(s, root, "journal", &root.nonce).await;
    response.expect(303);
    assert_eq!(response.headers["location"], DASH);
    let cookie = response.headers["set-cookie"].to_str().unwrap();
    assert!(cookie.starts_with("wpr_session_journal=member-v1."));
    assert!(cookie.contains("Path=/sites/journal/;") && cookie.contains("HttpOnly; SameSite=Lax"));
    assert!(!cookie.contains("Domain="));
    let cookie = format!("{}; {}", root.cookie, cookie.split(';').next().unwrap());
    let mut actor = Client {
        cookie,
        ..Default::default()
    };
    actor.nonce = get(s, &actor, NONCE).await.expect(200).text();
    assert_eq!(actor.nonce.len(), 64);
    assert_ne!(actor.nonce, root.nonce);
    actor
}
async fn denied(s: &Site, client: &Client) {
    get(s, client, ME).await.expect(401);
    assert_eq!(
        get(s, client, DASH).await.expect(303).headers["location"],
        "/sites/journal/wp-login.php"
    );
}

#[tokio::test]
async fn my_sites_shows_only_explicit_links_and_keeps_primary_and_child_powers_distinct() {
    let s = Site::new(true);
    install(&s, "journal", "custodian");
    install(&s, "unlisted", "custodian");
    db::set(&s.db(), "WPLANG", "ja").unwrap();
    let root = s.admin().await;
    s.visit(PAGE).await.expect(303);
    assert!(
        !get(&s, &root, PAGE)
            .await
            .expect(200)
            .text()
            .contains("journal")
    );
    switch(&s, &root, "journal", &root.nonce).await.expect(403);
    let record = grant(&s, "editor");
    assert_eq!(record["active"], true);
    assert_eq!(record["changed"], true);
    assert_ne!(record["local_user"], 1);
    let id = record["local_user"].as_i64().unwrap();
    let list = member(&s, &["list", "journal"]);
    assert_eq!(list["members"][0]["local_user"], id);
    assert!(!list.to_string().contains('@'));
    assert!(
        get(&s, &root, "/wp-admin/")
            .await
            .expect(200)
            .text()
            .contains("参加サイト")
    );
    let sites = get(&s, &root, PAGE).await.expect(200).text();
    assert!(sites.contains("Club &amp; journal") && sites.contains("編集者"));
    assert!(!sites.contains("unlisted") && !sites.contains("admin@example.test"));
    switch(&s, &root, "unlisted", &root.nonce).await.expect(403);
    switch(&s, &root, "not-found", &root.nonce)
        .await
        .expect(403);
    switch(&s, &root, "journal", "wrong").await.expect(403);
    let other_nonce = json!({"site":"journal","_wpnonce":"wrong"});
    post(&s, &root, PAGE, other_nonce).await.expect(403);
    let actor = opened(&s, &root).await;
    let editor = get(&s, &actor, ME).await.expect(200).json();
    assert_eq!(editor["roles"], json!(["editor"]));
    assert_eq!(editor["id"], id);
    assert_eq!(editor["wpr_account_kind"], "network_member");
    assert!(
        editor["email"]
            .as_str()
            .unwrap()
            .ends_with("@example.invalid")
    );
    assert!(
        get(&s, &actor, DASH)
            .await
            .expect(200)
            .text()
            .contains(PAGE)
    );
    get(&s, &actor, "/sites/journal/wp-admin/my-sites.php")
        .await
        .expect(404);
    get(&s, &actor, "/sites/journal/wp-json/wp/v2/settings")
        .await
        .expect(403);
    let made = post(
        &s,
        &actor,
        "/sites/journal/wp-json/wp/v2/posts",
        json!({"title":"A local byline","status":"publish"}),
    )
    .await;
    assert_eq!(made.expect(201).json()["author"], id);
    assert_eq!(
        s.api(&root, "GET", "posts", Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    assert_eq!(
        s.api(&root, "GET", "users/me?context=edit", Value::Null)
            .await
            .expect(200)
            .json()["roles"],
        json!(["administrator"])
    );
    let me = post(
        &s,
        &actor,
        ME,
        json!({"nickname":"Private desk","locale":"ja"}),
    )
    .await;
    assert_eq!(me.expect(200).json()["nickname"], "Private desk");
    assert_eq!(grant(&s, "editor")["changed"], false);
    get(&s, &actor, ME).await.expect(200);
}

#[tokio::test]
async fn paired_sessions_require_both_cookies_and_a_live_primary_session() {
    let mut s = Site::new(true);
    install(&s, "journal", "custodian");
    grant(&s, "author");
    let root = s.admin().await;
    let a = opened(&s, &root).await;
    let (_, secondary) = a.cookie.split_once("; ").unwrap();
    s.reset_server();
    get(&s, &a, ME).await.expect(200);
    denied(&s, &root).await;
    denied(
        &s,
        &Client {
            cookie: secondary.into(),
            ..a.clone()
        },
    )
    .await;
    denied(
        &s,
        &Client {
            cookie: format!("{}; {}", a.cookie, root.cookie),
            ..a.clone()
        },
    )
    .await;
    let wrong = Client {
        nonce: root.nonce.clone(),
        ..a.clone()
    };
    get(&s, &wrong, ME).await.expect(403);
    let fresh = s.admin().await;
    denied(
        &s,
        &Client {
            cookie: format!("{}; {secondary}", fresh.cookie),
            ..a.clone()
        },
    )
    .await;
    let b = opened(&s, &fresh).await;
    post(&s, &root, "/wp-login.php?action=logout", json!({}))
        .await
        .expect(303);
    denied(&s, &a).await;
    get(&s, &b, ME).await.expect(200);
    post(
        &s,
        &b,
        "/sites/journal/wp-login.php?action=logout",
        json!({}),
    )
    .await
    .expect(303);
    denied(&s, &b).await;
    get(&s, &fresh, "/wp-admin/").await.expect(200);
    let c = opened(&s, &fresh).await;
    s.db()
        .execute("UPDATE sessions SET expires=unixepoch()-1", [])
        .unwrap();
    denied(&s, &c).await;
}

#[tokio::test]
async fn role_change_archive_and_revocation_require_fresh_child_authority() {
    let s = Site::new(true);
    install(&s, "journal", "custodian");
    let link = grant(&s, "author");
    let root = s.admin().await;
    let author = opened(&s, &root).await;
    let next = grant(&s, "subscriber");
    assert_eq!(next["changed"], true);
    assert_eq!(next["local_user"], link["local_user"]);
    denied(&s, &author).await;
    let sub = opened(&s, &root).await;
    post(
        &s,
        &sub,
        "/sites/journal/wp-json/wp/v2/posts",
        json!({"title":"Not allowed"}),
    )
    .await
    .expect(403);
    let path = s.temp.path();
    cli(path, &["network", "archive", "journal"]);
    get(&s, &sub, DASH).await.expect(410);
    assert!(
        !get(&s, &root, PAGE)
            .await
            .expect(200)
            .text()
            .contains("journal")
    );
    switch(&s, &root, "journal", &root.nonce).await.expect(403);
    assert!(
        !invoke(
            path,
            &["network", "member", "grant", "journal", "admin", "author"]
        )
        .status
        .success()
    );
    cli(path, &["network", "unarchive", "journal"]);
    denied(&s, &sub).await;
    let again = opened(&s, &root).await;
    assert_eq!(member(&s, &["revoke", "journal", "admin"])["changed"], true);
    assert_eq!(
        member(&s, &["revoke", "journal", "admin"])["changed"],
        false
    );
    denied(&s, &again).await;
    switch(&s, &root, "journal", &root.nonce).await.expect(403);
    let byline = grant(&s, "contributor");
    assert_eq!(byline["local_user"], link["local_user"]);
    denied(&s, &again).await;
    get(&s, &opened(&s, &root).await, ME).await.expect(200);
}

#[tokio::test]
async fn no_auto_link_no_local_credentials_and_no_reuse_of_recycled_identity() {
    let s = Site::new(true);
    let pw = install(&s, "journal", "custodian");
    install(&s, "occupied", "admin");
    let path = s.temp.path();
    for args in [
        ["grant", "occupied", "admin", "editor"],
        ["grant", "journal", "admin", "administrator"],
        ["grant", "journal", "ghost", "editor"],
        ["grant", "journal", "admin", "super_admin"],
    ] {
        assert!(
            !invoke(path, &[&["network", "member"][..], &args].concat())
                .status
                .success()
        );
    }
    assert_eq!(member(&s, &["list", "occupied"])["members"], json!([]));
    assert!(
        !invoke(
            path,
            &["network", "member", "revoke", "journal", "custodian"]
        )
        .status
        .success()
    );
    let id = grant(&s, "author")["local_user"].as_i64().unwrap();
    let root = s.admin().await;
    let linked = opened(&s, &root).await;
    let route = "/sites/journal/wp-json/wp/v2/users/me/application-passwords";
    get(&s, &linked, route).await.expect(403);
    post(&s, &linked, route, json!({"name":"No bypass"}))
        .await
        .expect(403);
    let site = child(&s);
    assert!(accounts::issue_reset(&site, "admin").is_err());
    post(
        &s,
        &Client::default(),
        "/sites/journal/wp-login.php",
        json!({"log":"admin","pwd":s.password}),
    )
    .await
    .expect(401);
    let signin = post(
        &s,
        &Client::default(),
        "/sites/journal/wp-login.php",
        json!({"log":"custodian","pwd":pw}),
    )
    .await;
    let cookie = signin.expect(303).headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .into();
    let mut admin = Client {
        cookie,
        ..Default::default()
    };
    admin.nonce = get(&s, &admin, NONCE).await.expect(200).text();
    for change in [
        json!({"email":"replace@example.test"}),
        json!({"role":"administrator"}),
        json!({"password":auth::random()}),
    ] {
        post(
            &s,
            &admin,
            &format!("/sites/journal/wp-json/wp/v2/users/{id}"),
            change,
        )
        .await
        .expect(403);
    }
    // Simulate a different identity reusing both the original ID and name.
    // Without the original subject there is no automatic claim on a byline.
    s.db()
        .execute(
            "DELETE FROM wp_usermeta WHERE meta_key='_wpr_network_subject_v1'",
            [],
        )
        .unwrap();
    denied(&s, &linked).await;
    assert!(
        !invoke(
            path,
            &["network", "member", "grant", "journal", "admin", "editor"]
        )
        .status
        .success()
    );
    switch(&s, &root, "journal", &root.nonce).await.expect(403);
    let old = member(&s, &["revoke", "journal", "admin"]);
    assert_eq!(old["local_user"], id);
    assert!(accounts::issue_reset(&site, "admin").is_err());
}

#[tokio::test]
async fn restored_members_need_a_new_grant_without_replacing_the_byline() {
    let mut s = Site::new(true);
    install(&s, "journal", "custodian");
    let first = grant(&s, "author");
    let root = s.admin().await;
    let active = opened(&s, &root).await;
    let out = tempfile::tempdir().unwrap();
    let source = out.path().join("save");
    let target = out.path().join("rehearsal");
    let saved = source.to_str().unwrap();
    let dest = target.to_str().unwrap();
    let old = s.temp.path();
    assert!(invoke(old, &["network", "backup", saved]).status.success());
    let preview = cli(old, &["network", "restore", saved, dest, "--dry-run"]);
    assert_eq!(
        preview["sites"][1]["expire_on_restore"]["network_memberships"],
        1
    );
    let approval = preview["plan_sha256"].as_str().unwrap();
    let done = cli(
        old,
        &["network", "restore", saved, dest, "--apply", approval],
    );
    assert_eq!(
        done["restored"][1]["expire_on_restore"]["network_memberships"],
        0
    );
    let data = target.join("data");
    assert_eq!(
        cli(old, &["network", "member", "list", "journal"])["members"][0]["active"],
        true
    );
    let restored = cli(&data, &["network", "member", "list", "journal"]);
    assert_eq!(restored["members"][0]["active"], false);
    s.router = App::new(data.clone(), BASE, None).unwrap().router();
    denied(&s, &active).await;
    let current = s.admin().await;
    switch(&s, &current, "journal", &current.nonce)
        .await
        .expect(403);
    let approved = cli(
        &data,
        &["network", "member", "grant", "journal", "admin", "editor"],
    );
    assert_eq!(approved["local_user"], first["local_user"]);
    assert_eq!(
        get(&s, &opened(&s, &current).await, ME)
            .await
            .expect(200)
            .json()["roles"],
        json!(["editor"])
    );
    denied(&s, &active).await;
}

#[tokio::test]
async fn one_primary_sign_in_has_different_roles_and_independent_lifecycles_on_two_sites() {
    let s = Site::new(true);
    install(&s, "journal", "custodian");
    install(&s, "reserve", "custodian");
    let password = auth::random();
    let first = s.admin().await;
    s.api(
        &first,
        "POST",
        "users",
        json!({
            "username":"mei","email":"mei@example.test","password":password,"roles":["subscriber"]
        }),
    )
    .await
    .expect(201);
    member(&s, &["grant", "journal", "mei", "author"]);
    member(&s, &["grant", "reserve", "mei", "subscriber"]);
    let owner = s.login("mei", &password).await;
    let sites = get(&s, &owner, PAGE).await.expect(200).text();
    assert!(sites.contains("Club &amp; journal") && sites.contains("Club &amp; reserve"));
    let a = opened(&s, &owner).await;
    let response = switch(&s, &owner, "reserve", &owner.nonce).await;
    let raw = response.expect(303).headers["set-cookie"].to_str().unwrap();
    let cookie = format!("{}; {}", owner.cookie, raw.split(';').next().unwrap());
    let mut b = Client {
        cookie,
        ..Default::default()
    };
    b.nonce = get(
        &s,
        &b,
        "/sites/reserve/wp-admin/admin-ajax.php?action=rest-nonce",
    )
    .await
    .expect(200)
    .text();
    let other = "/sites/reserve/wp-json/wp/v2/users/me?context=edit";
    let a_profile = get(&s, &a, ME).await.expect(200).json();
    let b_profile = get(&s, &b, other).await.expect(200).json();
    assert_eq!(a_profile["id"], b_profile["id"]);
    assert_ne!(a_profile["email"], b_profile["email"]);
    assert_eq!(a_profile["roles"], json!(["author"]));
    assert_eq!(b_profile["roles"], json!(["subscriber"]));
    post(
        &s,
        &a,
        "/sites/journal/wp-json/wp/v2/posts",
        json!({"title":"On journal","status":"publish"}),
    )
    .await
    .expect(201);
    post(
        &s,
        &b,
        "/sites/reserve/wp-json/wp/v2/posts",
        json!({"title":"On reserve","status":"publish"}),
    )
    .await
    .expect(403);
    s.api(
        &owner,
        "POST",
        "posts",
        json!({"title":"Primary","status":"publish"}),
    )
    .await
    .expect(403);
    s.api(&owner, "GET", "network/sites", Value::Null)
        .await
        .expect(403);
    member(&s, &["revoke", "journal", "mei"]);
    denied(&s, &a).await;
    get(&s, &b, other).await.expect(200);
    let available = get(&s, &owner, PAGE).await.expect(200).text();
    assert!(available.contains("reserve") && !available.contains("journal"));
    assert!(
        invoke(s.temp.path(), &["user", "revoke", "mei"])
            .status
            .success()
    );
    get(&s, &b, other).await.expect(401);
    get(&s, &owner, PAGE).await.expect(303);
}

#[tokio::test]
async fn switching_caps_browser_sessions_and_never_extends_primary_expiration() {
    let s = Site::new(true);
    install(&s, "journal", "custodian");
    let local = grant(&s, "subscriber")["local_user"].as_i64().unwrap();
    let root = s.admin().await;
    let initial = opened(&s, &root).await;
    for _ in 0..16 {
        switch(&s, &root, "journal", &root.nonce).await.expect(303);
    }
    let db = child(&s);
    let (rows, longest): (i64, i64) = db
        .query_row(
            "SELECT count(*),max(expires-unixepoch()) FROM sessions WHERE user_id=?",
            [local],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(rows, 16);
    assert!((1..=86400).contains(&longest));
    denied(&s, &initial).await;
    s.db()
        .execute("UPDATE sessions SET expires=unixepoch()+90", [])
        .unwrap();
    let now = switch(&s, &root, "journal", &root.nonce).await;
    let cookie = now.expect(303).headers["set-cookie"].to_str().unwrap();
    let age: i64 = cookie
        .split("Max-Age=")
        .nth(1)
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=90).contains(&age));
}
