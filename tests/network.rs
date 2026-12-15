mod common;

use base64::{Engine, engine::general_purpose::STANDARD};
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use wordpress_rust::{auth, db};

fn cmd(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .args(args)
        .env("WP_DATA_DIR", root)
        .env("WP_ORIGIN", BASE)
        .env("WP_LISTEN", "127.0.0.1:8787")
        .env_remove("WP_SETUP_KEY")
        .env_remove("WP_SITE")
        .env_remove("WP_ADMIN_PASSWORD")
        .output()
        .unwrap()
}
fn run(s: &Site, args: &[&str]) -> String {
    let out = cmd(s.temp.path(), args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
fn enable(s: &Site) {
    run(s, &["network", "grant", "admin"]);
    assert_eq!(
        serde_json::from_str::<Value>(&run(s, &["network", "operators"])).unwrap(),
        json!(["admin"])
    );
}
fn create(s: &Site, key: &str, pw: &str) -> Value {
    json!({"slug":key,"title":"Science & tools","user":"librarian","password":pw,
           "email":"librarian@example.test","empty":true,"current_password":s.password})
}

#[tokio::test]
async fn network_requires_explicit_operator_and_an_interactive_session() {
    let s = Site::new(true);
    let old = s.admin().await;
    s.api(&old, "GET", "network/sites", Value::Null)
        .await
        .expect(403);
    s.api(&Client::default(), "GET", "network/sites", Value::Null)
        .await
        .expect(401);
    s.request(&old, "GET", "/wp-admin/network/sites.php", &[], vec![])
        .await
        .expect(403);
    assert!(
        !s.request(&old, "GET", "/wp-admin/", &[], vec![])
            .await
            .text()
            .contains("Network sites")
    );
    enable(&s);
    s.api(&old, "GET", "network/sites", Value::Null)
        .await
        .expect(401);
    let admin = s.admin().await;
    let page = s
        .request(&admin, "GET", "/wp-admin/network/", &[], vec![])
        .await;
    assert!(page.expect(200).text().contains("Network sites"));
    let root = s.request(&admin, "GET", "/wp-json/", &[], vec![]).await;
    assert!(root.expect(200).json()["routes"]["/wp/v2/network/sites"].is_object());
    assert!(s.visit("/wp-json/").await.json()["routes"]["/wp/v2/network/sites"].is_null());
    let key = s
        .api(
            &admin,
            "POST",
            "users/me/application-passwords",
            json!({"name":"tests"}),
        )
        .await
        .expect(201)
        .json();
    let basic = Client {
        basic: format!(
            "Basic {}",
            STANDARD.encode(format!("admin:{}", key["password"].as_str().unwrap()))
        ),
        ..Default::default()
    };
    s.api(&basic, "GET", "network/sites", Value::Null)
        .await
        .expect(403);
    let pw = auth::random();
    let admin2=s.api(&admin,"POST","users",json!({"username":"second","email":"second@example.test","password":pw,"roles":["administrator"]})).await.expect(201).json();
    let other = s.login("second", &pw).await;
    s.api(&other, "POST", "users/1", json!({"name":"Changed"}))
        .await
        .expect(403);
    s.api(
        &other,
        "DELETE",
        &format!("users/1?force=true&reassign={}", admin2["id"]),
        Value::Null,
    )
    .await
    .expect(403);
    let mut wrong = create(&s, "journal", &auth::random());
    wrong["current_password"] = json!("not confirmed");
    s.api(&admin, "POST", "network/sites", wrong)
        .await
        .expect(403);
    s.api(
        &admin,
        "POST",
        "network/sites",
        create(&s, "journal", &s.password),
    )
    .await
    .expect(400);
    s.api(
        &admin,
        "POST",
        "network/sites",
        create(&s, "journal", "short"),
    )
    .await
    .expect(400);
    assert_eq!(db::all_sites(s.temp.path()).unwrap().len(), 1);
    run(&s, &["network", "revoke", "admin"]);
    s.api(&admin, "GET", "network/sites", Value::Null)
        .await
        .expect(401);
    s.api(&s.admin().await, "GET", "network/sites", Value::Null)
        .await
        .expect(403);
}

#[tokio::test]
async fn provisioning_archive_restart_and_cron_keep_content_isolated() {
    let mut s = Site::new(true);
    enable(&s);
    let actor = s.admin().await;
    let pw = auth::random();
    let payload = create(&s, "journal", &pw);
    let created = s
        .api(&actor, "POST", "network/sites", payload.clone())
        .await;
    let entry = created.expect(201).json();
    assert_eq!(entry["url"], format!("{BASE}/sites/journal/"));
    assert_eq!(entry["version"], 1);
    assert_eq!(entry["users"], 1);
    assert_eq!(entry["published_posts"], 0);
    assert!(!created.text().contains(&pw));
    s.api(&actor, "POST", "network/sites", payload)
        .await
        .expect(409);
    let filtered = s
        .api(
            &actor,
            "GET",
            "network/sites?archived=false&search=science",
            Value::Null,
        )
        .await;
    assert_eq!(filtered.expect(200).json(), json!([entry]));
    let count = s
        .api(&actor, "GET", "network/sites?per_page=1", Value::Null)
        .await;
    assert_eq!(count.headers["x-wp-total"], "2");
    assert_eq!(count.json()[0]["primary"], true);
    assert!(
        s.visit("/sites/journal/")
            .await
            .expect(200)
            .text()
            .contains("Science &amp; tools")
    );
    s.request(
        &actor,
        "GET",
        "/sites/journal/wp-json/wp/v2/settings",
        &[],
        vec![],
    )
    .await
    .expect(401);
    let login = s
        .request(
            &Client::default(),
            "POST",
            "/sites/journal/wp-login.php",
            &[("content-type", "application/json")],
            json!({"log":"librarian","pwd":pw}).to_string().into_bytes(),
        )
        .await;
    let mut member = Client {
        cookie: login.expect(303).headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .into(),
        ..Default::default()
    };
    member.nonce = s
        .request(
            &member,
            "GET",
            "/sites/journal/wp-admin/admin-ajax.php?action=rest-nonce",
            &[],
            vec![],
        )
        .await
        .expect(200)
        .text();
    s.request(
        &member,
        "GET",
        "/sites/journal/wp-json/wp/v2/network/sites",
        &[],
        vec![],
    )
    .await
    .expect(403);
    s.request(
        &member,
        "GET",
        "/sites/journal/wp-json/wp/v2/settings",
        &[],
        vec![],
    )
    .await
    .expect(200);
    s.api(&member, "GET", "network/sites", Value::Null)
        .await
        .expect(401);
    let path = db::site_path(s.temp.path(), "journal").unwrap();
    let sub = db::open(&path, false).unwrap();
    sub.execute("INSERT INTO wp_posts(post_type,post_author,post_title,post_name,post_status,post_date) VALUES('post',1,'Morning edition','morning','future','2001-01-01 01:00:00')",[]).unwrap();
    let action = |archived: bool, version: i64| json!({"archived":archived,"version":version,"current_password":s.password.clone()});
    let archive = action(true, 1);
    let stale = action(false, 1);
    let restore = action(false, 2);
    let entry = s
        .api(&actor, "POST", "network/sites/journal", archive)
        .await;
    assert_eq!(entry.expect(200).json()["archived"], true);
    s.reset_server();
    for path in [
        "/sites/journal/",
        "/sites/journal/wp-admin/",
        "/sites/journal/wp-json/wp/v2/posts",
        "/sites/journal/wp-login.php",
        "/sites/journal/feed/",
    ] {
        s.visit(path).await.expect(410);
    }
    s.visit("/").await.expect(200);
    assert_eq!(db::cron(&sub).unwrap(), 0);
    s.api(&actor, "POST", "network/sites/journal", stale)
        .await
        .expect(409);
    s.api(&actor, "POST", "network/sites/journal", restore)
        .await
        .expect(200);
    s.request(
        &member,
        "GET",
        "/sites/journal/wp-json/wp/v2/settings",
        &[],
        vec![],
    )
    .await
    .expect(401);
    assert_eq!(db::cron(&sub).unwrap(), 1);
    assert!(
        s.visit("/sites/journal/")
            .await
            .expect(200)
            .text()
            .contains("Morning edition")
    );
    assert!(!s.visit("/").await.text().contains("Morning edition"));
}

#[tokio::test]
async fn snapshots_verify_exact_site_set_and_never_overwrite() {
    let s = Site::new(false);
    enable(&s);
    let actor = s.admin().await;
    s.api(
        &actor,
        "POST",
        "network/sites",
        create(&s, "second", &auth::random()),
    )
    .await
    .expect(201);
    run(&s, &["network", "archive", "second"]);
    s.visit("/sites/second/").await.expect(410);
    let listing = serde_json::from_str::<Value>(&run(&s, &["network", "list"])).unwrap();
    assert_eq!(listing[1]["archived"], true);
    assert_eq!(listing[0]["published_posts"], 1);
    assert!(run(&s, &["network", "check"]).contains("second: OK"));
    let backup = s.temp.path().join("snapshot");
    let out = backup.to_str().unwrap();
    assert!(run(&s, &["network", "backup", out]).contains("Verified 2"));
    assert!(
        !cmd(s.temp.path(), &["network", "backup", out])
            .status
            .success()
    );
    let source = backup.join("network-backup.json");
    let manifest = fs::read_to_string(&source).unwrap();
    assert!(!manifest.contains(&s.password));
    run(&s, &["network", "unarchive", "second"]);
    s.visit("/sites/second/").await.expect(200);
    run(&s, &["network", "verify", out]);
    fs::write(&source, manifest.replace("second", "different")).unwrap();
    assert!(
        !cmd(s.temp.path(), &["network", "verify", out])
            .status
            .success()
    );
    fs::write(&source, manifest).unwrap();
    run(&s, &["network", "verify", out]);
    let restored = wordpress_rust::web::App::new(backup.clone(), BASE, None)
        .unwrap()
        .router();
    let mut copy = Site::new(true);
    copy.router = restored;
    copy.visit("/sites/second/").await.expect(410);
    assert!(
        copy.visit("/")
            .await
            .expect(200)
            .text()
            .contains("Hello world!")
    );
    fs::write(backup.join("site-second.sqlite"), b"synthetic corruption").unwrap();
    assert!(
        !cmd(s.temp.path(), &["network", "verify", out])
            .status
            .success()
    );
}
