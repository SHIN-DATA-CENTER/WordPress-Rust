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
    let help = s
        .request(&admin, "GET", "/wp-json/wp/v2?context=help", &[], vec![])
        .await
        .expect(200)
        .json();
    for (path, key) in [
        ("network/sites", "/wp/v2/network/sites"),
        (
            "network/sites/journal",
            "/wp/v2/network/sites/(?P<slug>[a-z0-9-]+)",
        ),
    ] {
        let r = s.api(&admin, "OPTIONS", path, Value::Null).await;
        let options = r.expect(200).json();
        assert_eq!(options, help["routes"][key]);
        assert_eq!(r.headers["allow"], "GET, POST");
        assert_eq!(
            options["endpoints"][1]["args"]["current_password"]["writeOnly"],
            true
        );
        assert!(options["schema"]["properties"]["current_password"].is_null());
        assert!(!r.text().contains(&s.password));
    }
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

const LIBRARY: &[u8] = include_bytes!("../docs/examples/library.json");

fn review_plugins(s: &Site, op: &str, options: &[&str], ok: bool) -> Value {
    let args = [
        &["network", "plugin", op, "library", "--operator", "1"][..],
        options,
    ]
    .concat();
    let r = cmd(s.temp.path(), &args);
    assert_eq!(
        r.status.success(),
        ok,
        "{}",
        String::from_utf8_lossy(&r.stderr)
    );
    let stdout = String::from_utf8(r.stdout).unwrap();
    for marker in [
        "librarian@example.test",
        "Science & tools",
        "ISBN",
        "{{meta:",
        "secret-note",
    ] {
        assert!(!stdout.contains(marker));
    }
    if ok {
        serde_json::from_str(&stdout).unwrap()
    } else {
        assert!(stdout.is_empty());
        Value::Null
    }
}
fn fleet_apply(plan: &Value) -> [&str; 3] {
    [
        "--apply",
        plan["plan_sha256"].as_str().unwrap(),
        "--accept-visibility-change",
    ]
}
fn active(s: &Site, key: &str) -> bool {
    wordpress_rust::extensions::Registry::load(&jobs_db(s, key))
        .unwrap()
        .public("book")
}

#[tokio::test]
async fn network_plugins_roll_out_only_exact_installed_manifests_and_preserve_local_control() {
    let mut s = Site::new(true);
    review_plugins(&s, "activate", &[], false);
    enable(&s);
    let a = s.admin().await;
    for key in ["held", "librarysite"] {
        s.api(
            &a,
            "POST",
            "network/sites",
            create(&s, key, &auth::random()),
        )
        .await
        .expect(201);
    }
    run(&s, &["network", "archive", "held"]);
    wordpress_rust::extensions::install(&s.db(), LIBRARY).unwrap();
    let missing = review_plugins(&s, "activate", &[], true);
    assert_eq!(missing["ready"], false);
    assert_eq!(missing["sites"][2]["state"], "missing");
    assert!(missing["plan_sha256"].is_null());
    let child = jobs_db(&s, "librarysite");
    wordpress_rust::extensions::install(&child, LIBRARY).unwrap();
    child.execute("INSERT INTO wp_posts(ID,post_type,post_author,post_title,post_name,post_status) VALUES(101,'book',1,'Public book','cover','publish'),(102,'book',1,'secret-note','private','private')",[]).unwrap();
    let url = "/sites/librarysite/wp-json/wp/v2/book";
    s.visit(url).await.expect(404);
    let preview = review_plugins(&s, "activate", &["--dry-run"], true);
    assert_eq!(preview["ready"], true);
    assert_eq!(preview["planned"], 2);
    assert_eq!(preview["sites"][1]["state"], "archived");
    let accept = fleet_apply(&preview);
    review_plugins(&s, "activate", &accept[..2], false);
    review_plugins(&s, "deactivate", &accept, false);
    assert!(!active(&s, "") && !active(&s, "librarysite"));

    // Archive and reopen return the same apparent membership but invalidate
    // the previously reviewed network version.
    run(&s, &["network", "unarchive", "held"]);
    run(&s, &["network", "archive", "held"]);
    review_plugins(&s, "activate", &accept, false);
    let current = review_plugins(&s, "activate", &[], true);
    let apply = fleet_apply(&current);
    run(&s, &["network", "revoke", "admin"]);
    review_plugins(&s, "activate", &apply, false);
    enable(&s);
    let latest = review_plugins(&s, "activate", &[], true);
    assert_eq!(
        review_plugins(&s, "activate", &fleet_apply(&latest), true)["applied"],
        2
    );
    review_plugins(&s, "activate", &fleet_apply(&latest), false);
    assert!(active(&s, "") && active(&s, "librarysite"));
    s.reset_server();
    s.visit("/wp-json/wp/v2/book").await.expect(200);
    s.visit("/sites/held/wp-json/wp/v2/book").await.expect(410);
    let visible = s.visit(url).await.expect(200).json();
    assert_eq!(visible.as_array().unwrap().len(), 1);
    assert_eq!(visible[0]["id"], 101);
    assert_eq!(review_plugins(&s, "activate", &[], true)["planned"], 0);
    let off = review_plugins(&s, "deactivate", &[], true);
    assert_eq!(
        review_plugins(&s, "deactivate", &fleet_apply(&off), true)["applied"],
        2
    );
    s.visit(url).await.expect(404);
    assert_eq!(
        child
            .query_row(
                "SELECT count(*) FROM wp_posts WHERE post_type='book'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );
    run(&s, &["network", "unarchive", "held"]);
    assert!(!active(&s, "held"));
}

#[tokio::test]
async fn network_plugins_refuse_same_version_definition_drift_and_abort_before_committing() {
    let s = Site::new(true);
    enable(&s);
    let a = s.admin().await;
    s.api(
        &a,
        "POST",
        "network/sites",
        create(&s, "branch", &auth::random()),
    )
    .await
    .expect(201);
    wordpress_rust::extensions::install(&s.db(), LIBRARY).unwrap();
    let child = jobs_db(&s, "branch");
    let other = String::from_utf8(LIBRARY.to_vec())
        .unwrap()
        .replace("Books", "Different label");
    wordpress_rust::extensions::install(&child, other.as_bytes()).unwrap();
    let mismatch = review_plugins(&s, "activate", &[], true);
    assert_eq!(mismatch["ready"], false);
    assert_eq!(mismatch["sites"][1]["state"], "different");
    assert!(mismatch["plan_sha256"].is_null());
    // Same synthetic registry as the primary. Simulate one failed update
    // after the primary was staged but before any site could commit.
    let registry = db::opt(&s.db(), "_wpr_plugins_v1", "").unwrap();
    db::set(&child, "_wpr_plugins_v1", &registry).unwrap();
    let review = review_plugins(&s, "activate", &[], true);
    child.execute_batch("CREATE TRIGGER cancel_batch BEFORE UPDATE ON wp_options WHEN NEW.option_name='_wpr_plugins_v1' BEGIN SELECT RAISE(ABORT,'Synthetic interruption'); END;").unwrap();
    review_plugins(&s, "activate", &fleet_apply(&review), false);
    assert!(!active(&s, "") && !active(&s, "branch"));
    child.execute_batch("DROP TRIGGER cancel_batch;").unwrap();
    assert_eq!(
        review_plugins(&s, "activate", &fleet_apply(&review), true)["applied"],
        2
    );
    assert!(active(&s, "") && active(&s, "branch"));
}

fn jobs_db(s: &Site, key: &str) -> rusqlite::Connection {
    db::open(&db::site_path(s.temp.path(), key).unwrap(), false).unwrap()
}
fn jobs_fixture(s: &Site, key: &str) {
    jobs_db(s,key).execute_batch(r#"
      INSERT INTO wp_posts(ID,post_author,post_type,post_title,post_name,post_status,post_date) VALUES
        (501,1,'post','Restricted-memo','now-due','future','2001-01-01 01:00:00'),
        (502,1,'page','Not due','wait','future','2199-01-01 01:00:00'),
        (503,1,'post','Not public','draft-untouched','draft','2001-01-01 01:00:00');
      INSERT INTO sessions(token_hash,user_id,nonce,expires) VALUES
        ('old-session',1,'never-print',10),('live-session',1,'never-print',7258118400);
      INSERT INTO post_passwords(post_id,password_hash) VALUES (502,'not-a-real-hash');
      INSERT INTO post_grants(token_hash,post_id,expires) VALUES
        ('old-grant',502,10),('live-grant',502,7258118400);
      INSERT INTO failed_logins(account,attempts,until) VALUES
        ('expired-block',1,10),('keep-block',1,7258118400);
    "#).unwrap();
}
fn check_jobs(s: &Site, key: &str, done: bool) {
    let db = jobs_db(s, key);
    let (state, version): (String, i64) = db
        .query_row(
            "SELECT post_status,version FROM wp_posts WHERE ID=501",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, if done { "publish" } else { "future" });
    assert_eq!(version, if done { 2 } else { 1 });
    let unchanged:i64=db.query_row("SELECT count(*) FROM wp_posts WHERE version=1 AND ((ID=502 AND post_status='future') OR (ID=503 AND post_status='draft'))",[],|r|r.get(0)).unwrap();
    assert_eq!(unchanged, 2);
    for (table, col, old, live) in [
        ("sessions", "token_hash", "old-session", "live-session"),
        ("post_grants", "token_hash", "old-grant", "live-grant"),
        ("failed_logins", "account", "expired-block", "keep-block"),
    ] {
        // Unarchive, unlike a scheduler tick, also revokes live grants.
        let revoked = done && key == "archive" && table != "failed_logins";
        for (name, expected) in [(old, !done), (live, !revoked)] {
            let present: bool = db
                .query_row(
                    &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {col}=?)"),
                    [name],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(present, expected, "{key}/{table}/{name}");
        }
    }
}
fn jobs_report(out: Output, ok: bool) -> Value {
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.success(), ok, "{stderr}");
    for marker in [
        "Restricted-memo",
        "never-print",
        "expired-block",
        "old-grant",
        "old-session",
        "unexpected.invalid",
        "librarian",
        "Science & tools",
    ] {
        assert!(!stdout.contains(marker) && !stderr.contains(marker));
    }
    serde_json::from_str(&stdout).unwrap()
}
#[tokio::test]
async fn network_jobs_two_concurrent_cli_workers_publish_and_expire_once_then_restart() {
    let s = Site::new(true);
    enable(&s);
    let a = s.admin().await;
    for key in ["archive", "later"] {
        s.api(
            &a,
            "POST",
            "network/sites",
            create(&s, key, &auth::random()),
        )
        .await
        .expect(201);
    }
    run(&s, &["network", "archive", "archive"]);
    for key in ["", "archive", "later"] {
        jobs_fixture(&s, key);
    }
    let preview = jobs_report(cmd(s.temp.path(), &["network", "cron"]), true);
    assert_eq!(
        preview,
        jobs_report(cmd(s.temp.path(), &["network", "cron", "--dry-run"]), true)
    );
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["failures"], 0);
    assert_eq!(
        preview["sites"][1],
        json!({"slug":"archive","state":"archived"})
    );
    let one =
        json!({"due_posts":1,"expired_sessions":1,"expired_grants":1,"expired_login_limits":1});
    let zero =
        json!({"due_posts":0,"expired_sessions":0,"expired_grants":0,"expired_login_limits":0});
    for pos in [0, 2] {
        assert_eq!(preview["sites"][pos]["counts"], one);
    }
    for bad in [
        vec!["--apply"],
        vec!["--run", "--dry-run"],
        vec!["--run", "--run"],
    ] {
        assert!(
            !cmd(s.temp.path(), &[&["network", "cron"][..], &bad].concat())
                .status
                .success()
        );
    }
    for key in ["", "archive", "later"] {
        check_jobs(&s, key, false);
    }
    let root = s.temp.path();
    let gate = std::sync::Barrier::new(2);
    let worker = || {
        gate.wait();
        jobs_report(cmd(root, &["network", "cron", "--run"]), true)
    };
    let (pass1, pass2) = std::thread::scope(|scope| {
        let running = scope.spawn(worker);
        let other = worker();
        (running.join().unwrap(), other)
    });
    for pos in [0, 2] {
        let x = &pass1["sites"][pos]["counts"];
        let y = &pass2["sites"][pos]["counts"];
        assert!((x == &one && y == &zero) || (x == &zero && y == &one));
    }
    for pass in [&pass1, &pass2] {
        assert_eq!(pass["dry_run"], false);
        assert_eq!(pass["failures"], 0);
        assert_eq!(pass["sites"][1], preview["sites"][1]);
    }
    for key in ["", "later"] {
        check_jobs(&s, key, true);
    }
    check_jobs(&s, "archive", false);
    wordpress_rust::network::scheduled(root, BASE).unwrap();
    for key in ["", "later"] {
        check_jobs(&s, key, true);
    }
    check_jobs(&s, "archive", false);
    run(&s, &["network", "unarchive", "archive"]);
    let retry = jobs_report(cmd(root, &["network", "cron", "--run"]), true);
    assert_eq!(retry["sites"][1]["counts"]["due_posts"], 1);
    check_jobs(&s, "archive", true);
}

#[tokio::test]
async fn network_jobs_skip_unknown_origin_and_recover_after_one_site_rollback() {
    let s = Site::new(true);
    enable(&s);
    let a = s.admin().await;
    for key in ["first", "middle", "third"] {
        s.api(
            &a,
            "POST",
            "network/sites",
            create(&s, key, &auth::random()),
        )
        .await
        .expect(201);
        jobs_fixture(&s, key);
    }
    let root = s.temp.path();
    db::set(&jobs_db(&s, "first"), "home", "https://unexpected.invalid").unwrap();
    // Synthetic interruption: failed publication must roll back earlier
    // expiration updates on the same site, without blocking the next one.
    jobs_db(&s,"middle").execute_batch("CREATE TRIGGER interrupted BEFORE UPDATE OF post_status ON wp_posts BEGIN SELECT RAISE(ABORT,'Synthetic interruption'); END;").unwrap();
    let failed = jobs_report(cmd(root, &["network", "cron", "--run"]), false);
    assert_eq!(failed["failures"], 2);
    for pos in [1, 2] {
        assert_eq!(failed["sites"][pos]["state"], "unavailable");
    }
    check_jobs(&s, "first", false);
    check_jobs(&s, "middle", false);
    check_jobs(&s, "third", true);
    db::set(
        &jobs_db(&s, "first"),
        "home",
        &format!("{BASE}/sites/first"),
    )
    .unwrap();
    jobs_db(&s, "middle")
        .execute_batch("DROP TRIGGER interrupted;")
        .unwrap();
    let pass = jobs_report(cmd(root, &["network", "cron", "--run"]), true);
    assert_eq!(pass["failures"], 0);
    assert_eq!(pass["sites"][3]["counts"]["due_posts"], 0);
    for key in ["first", "middle", "third"] {
        check_jobs(&s, key, true);
    }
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
    let local = s
        .visit("/sites/journal/wp-json/wp/v2/?_fields=namespace,_links.up,routes./wp/v2")
        .await
        .expect(200)
        .json();
    assert_eq!(
        local["_links"]["up"][0]["href"],
        format!("{BASE}/sites/journal/wp-json/")
    );
    assert_eq!(
        local["routes"]["/wp/v2"]["_links"]["self"][0]["href"],
        format!("{BASE}/sites/journal/wp-json/wp/v2")
    );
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

fn recovery(s: &Site, source: &Path, target: &Path, options: &[&str], ok: bool) -> Value {
    let mut args = vec![
        "network",
        "restore",
        source.to_str().unwrap(),
        target.to_str().unwrap(),
    ];
    args.extend(options);
    let output = cmd(s.temp.path(), &args);
    assert_eq!(
        output.status.success(),
        ok,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if !ok {
        assert!(output.stdout.is_empty());
        return Value::Null;
    }
    let result = String::from_utf8(output.stdout).unwrap();
    for private in [
        "Science",
        "reserve",
        "journal",
        "admin@example.test",
        "librarian",
        BASE,
        &s.password,
    ] {
        assert!(!result.contains(private));
    }
    serde_json::from_str(&result).unwrap()
}

#[tokio::test]
async fn network_drill_preserves_distinct_sites_and_archive_state_but_never_restores_grants() {
    let mut s = Site::new(true);
    enable(&s);
    let old = s.admin().await;
    for name in ["journal", "reserve"] {
        s.api(
            &old,
            "POST",
            "network/sites",
            create(&s, name, &auth::random()),
        )
        .await
        .expect(201);
        let path = db::site_path(s.temp.path(), name).unwrap();
        let db = db::open(&path, false).unwrap();
        db.execute("INSERT INTO wp_posts(ID,post_type,post_author,post_name,post_title,post_status,post_content)
            VALUES (4,'page',1,'index-card',?1,'publish',?1)",[format!("Section {name}")]).unwrap();
        db.execute_batch("INSERT INTO sessions(token_hash,user_id,nonce,expires) VALUES('old session',1,'retired',9999999999);
            INSERT INTO app_passwords(uuid,user_id,name,token_hash) VALUES('old app',1,'client','old hash');
            INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(1,'_wpr_reset_hash','old reset');").unwrap();
    }
    run(&s, &["network", "archive", "reserve"]);
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let source = root.join("保存先 #1");
    let target = root.join("rehearsal");
    run(&s, &["network", "backup", source.to_str().unwrap()]);
    let preview = recovery(&s, &source, &target, &[], true);
    assert_eq!(
        preview,
        recovery(&s, &source, &target, &["--dry-run"], true)
    );
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["archived"], 1);
    assert_eq!(preview["site_count"], 3);
    assert_eq!(preview["sites"][0]["expire_on_restore"]["network_roles"], 1);
    assert_eq!(
        preview["sites"][1]["expire_on_restore"]["application_passwords"],
        1
    );
    let plan = preview["plan_sha256"].as_str().unwrap();
    let approval = ["--apply", plan];
    recovery(&s, &source, &source.join("nested"), &approval, false);
    recovery(&s, &source, &root.join("other"), &approval, false);
    recovery(&s, &source, &target, &["--apply", "wrong"], false);
    assert!(!source.join("nested").exists() && !target.exists() && !root.join("other").exists());
    run(&s, &["network", "unarchive", "reserve"]);
    assert!(
        s.visit("/sites/reserve/index-card/")
            .await
            .expect(200)
            .text()
            .contains("Section reserve")
    );
    let done = recovery(&s, &source, &target, &approval, true);
    assert_eq!(done["dry_run"], false);
    assert_eq!(done["plan_sha256"], plan);
    assert_eq!(done["sites"], preview["sites"]);
    for (i, state) in done["restored"].as_array().unwrap().iter().enumerate() {
        assert_eq!(state["archived"], preview["sites"][i]["archived"]);
        assert_eq!(state["catalog"], preview["sites"][i]["catalog"]);
        assert!(
            state["expire_on_restore"]
                .as_object()
                .unwrap()
                .values()
                .all(|v| v == 0)
        );
    }
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    let data = target.join("data");
    assert_eq!(fs::read_dir(&data).unwrap().count(), 3);
    recovery(&s, &source, &target, &approval, false);
    run(&s, &["network", "verify", source.to_str().unwrap()]);
    assert_eq!(
        serde_json::from_str::<Value>(&run(&s, &["network", "operators"])).unwrap(),
        json!(["admin"])
    );
    assert!(cmd(&data, &["network", "check"]).status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&cmd(&data, &["network", "operators"]).stdout).unwrap(),
        json!([])
    );
    s.router = wordpress_rust::web::App::new(data.clone(), BASE, None)
        .unwrap()
        .router();
    assert!(
        s.visit("/sites/journal/index-card/")
            .await
            .expect(200)
            .text()
            .contains("Section journal")
    );
    s.visit("/sites/reserve/index-card/").await.expect(410);
    s.visit("/index-card/").await.expect(404);
    let old_result = s.api(&old, "GET", "network/sites", Value::Null).await;
    assert!(matches!(old_result.status, 401 | 403));
    let fresh = s.admin().await;
    s.api(&fresh, "GET", "network/sites", Value::Null)
        .await
        .expect(403);
    assert!(
        cmd(&data, &["network", "unarchive", "reserve"])
            .status
            .success()
    );
    let page = s
        .visit("/sites/reserve/index-card/")
        .await
        .expect(200)
        .text();
    assert!(page.contains("Section reserve") && !page.contains("Section journal"));
    run(&s, &["network", "verify", source.to_str().unwrap()]);
}

#[test]
fn network_drill_refuses_wrong_origin_changed_manifest_sidecars_and_missing_or_archived_root() {
    let s = Site::new(true);
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let target = root.join("drill");
    let backup = |name: &str| {
        let dir = root.join(name);
        run(&s, &["network", "backup", dir.to_str().unwrap()]);
        dir
    };
    let source = backup("primary");
    let plan = recovery(&s, &source, &target, &[], true);
    let approved = ["--apply", plan["plan_sha256"].as_str().unwrap()];
    let manifest = source.join("network-backup.json");
    let raw = fs::read_to_string(&manifest).unwrap();
    let orphan = root.join("only-subsite");
    fs::create_dir(&orphan).unwrap();
    fs::copy(source.join("main.sqlite"), orphan.join("site-lone.sqlite")).unwrap();
    let mut record: Value = serde_json::from_str(&raw).unwrap();
    record["sites"][0]["slug"] = json!("lone");
    fs::write(
        orphan.join("network-backup.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    recovery(&s, &orphan, &target, &[], false);
    fs::write(&manifest, format!("{raw}\n")).unwrap();
    recovery(&s, &source, &target, &approved, false);
    let revised = recovery(&s, &source, &target, &[], true);
    assert_ne!(plan["plan_sha256"], revised["plan_sha256"]);
    fs::write(&manifest, raw).unwrap();
    fs::write(source.join("main.sqlite-wal"), b"open").unwrap();
    recovery(&s, &source, &target, &approved, false);
    db::set(&s.db(), "home", "https://other.example.test").unwrap();
    let different = backup("mismatch");
    recovery(&s, &different, &target, &[], false);
    db::set(&s.db(), "home", BASE).unwrap();
    db::set(&s.db(), "_wpr_network_archived", "1").unwrap();
    let offline = backup("invalid-root");
    recovery(&s, &offline, &target, &[], false);
    let incomplete = backup("incomplete");
    fs::write(incomplete.join("main.sqlite"), b"interrupted").unwrap();
    recovery(&s, &incomplete, &target, &[], false);
    assert!(!target.exists());
}
