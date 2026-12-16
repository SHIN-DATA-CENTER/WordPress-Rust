mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

const URL: &str = "/wp-admin/privacy-requests.php";

async fn setup() -> (Site, Client, Client) {
    let s = Site::new(true);
    let admin = s.admin().await;
    let password = wordpress_rust::auth::random();
    let user=s.api(&admin,"POST","users",json!({"username":"sample","email":"member@example.test","roles":["subscriber"],"password":password})).await.expect(201).json();
    assert_eq!(user["id"], 2);
    let actor = s.login("sample", &password).await;
    s.db().execute_batch("
        INSERT INTO wp_posts(ID,post_author,post_type,post_name,post_title,post_content,post_status)
           VALUES(20,1,'post','example','Public sample','','publish');
        INSERT INTO wp_comments(comment_post_ID,user_id,comment_author,comment_author_email,comment_content,comment_approved) VALUES
           (20,2,'Sample','member@example.test','Keep this note','approved'),
           (20,2,'Ambiguous','other@example.test','Separate claim','hold'),
           (20,NULL,'Guest','member@example.test','Outside account','approved');").unwrap();
    (s, admin, actor)
}
async fn post(s: &Site, a: &Client, data: Value, status: u16) -> Value {
    let response = s
        .request(
            a,
            "POST",
            URL,
            &[("content-type", "application/json")],
            serde_json::to_vec(&data).unwrap(),
        )
        .await;
    assert_eq!(response.status, status, "{}", response.text());
    assert!(
        response.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    response.json()
}
async fn history(s: &Site, a: &Client) -> Value {
    let result = s.request(a, "GET", URL, &[], vec![]).await;
    let text = result.expect(200).text();
    for key in [
        "member@example.test",
        "operator_id",
        "plan_sha256",
        "binding",
        "account_id",
        "Keep this note",
        a.nonce.as_str(),
    ] {
        assert!(!text.contains(key));
    }
    result.json()["requests"].clone()
}
async fn open(s: &Site, a: &Client, action: &str) -> String {
    let first = post(s, a, json!({"operation":"request","action":action}), 201).await;
    assert_eq!(first["state"], "pending");
    assert_eq!(
        first["expires_at"].as_i64().unwrap() - first["created_at"].as_i64().unwrap(),
        86400
    );
    let id = first["request_id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 64);
    id
}
async fn confirm(s: &Site, a: &Client, id: &str, action: &str) -> Value {
    let mut payload = json!({"operation":"confirm","request_id":id,"action":action});
    if action == "anonymize-comments" {
        payload["retain_comment_text"] = json!(true)
    }
    let response = post(s, a, payload, 200).await;
    assert_eq!(response["state"], "confirmed");
    response
}
fn cli(s: &Site, path: &Path, args: &[&str], ok: bool) -> Value {
    let data = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", s.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .current_dir(path)
        .arg("privacy")
        .args(args)
        .output()
        .unwrap();
    let out = String::from_utf8(data.stdout).unwrap();
    let err = String::from_utf8(data.stderr).unwrap();
    assert_eq!(data.status.success(), ok, "{err} {out}");
    for needle in [
        "@example.test",
        "Keep this note",
        "report.json",
        "Outside account",
        "Sample",
    ] {
        assert!(!out.contains(needle) && !err.contains(needle))
    }
    if ok {
        serde_json::from_str(&out).unwrap()
    } else {
        assert!(out.is_empty());
        Value::Null
    }
}
fn queue(s: &Site) -> Value {
    cli(s, s.temp.path(), &["requests", "--operator", "1"], true)["requests"].clone()
}
fn digest(plan: &Value) -> &str {
    plan["plan_sha256"].as_str().unwrap()
}

#[tokio::test]
async fn only_interactive_owners_confirm_and_an_operator_must_review_their_own_plan() {
    let (s, admin, actor) = setup().await;
    let tmp = tempfile::tempdir().unwrap();
    let run = |args: &[&str], ok| cli(&s, tmp.path(), args, ok);
    let guest = Client::default();
    s.request(&guest, "GET", URL, &[], vec![]).await.expect(401);
    let mut missing = actor.clone();
    missing.nonce.clear();
    s.request(&missing, "GET", URL, &[], vec![])
        .await
        .expect(403);
    post(
        &s,
        &missing,
        json!({"operation":"request","action":"export"}),
        403,
    )
    .await;
    assert_eq!(history(&s, &actor).await, json!([]));
    assert_eq!(queue(&s), json!([]));
    run(&["requests", "--operator", "2"], false);
    post(
        &s,
        &actor,
        json!({"operation":"request","action":"export","owner":1}),
        400,
    )
    .await;
    post(
        &s,
        &actor,
        json!({"operation":"request","action":"erase-all"}),
        400,
    )
    .await;
    let id = open(&s, &actor, "export").await;
    post(
        &s,
        &actor,
        json!({"operation":"request","action":"export"}),
        409,
    )
    .await;
    assert_eq!(history(&s, &admin).await, json!([]));
    post(
        &s,
        &admin,
        json!({"operation":"confirm","action":"export","request_id":id}),
        404,
    )
    .await;
    assert_eq!(queue(&s), json!([]));
    let args = [
        "export",
        "2",
        "--operator",
        "1",
        "private",
        "--zip",
        "--request",
        &id,
    ];
    run(&args, false);
    let first = confirm(&s, &actor, &id, "export").await;
    assert_eq!(first, confirm(&s, &actor, &id, "export").await);
    let q = queue(&s);
    assert_eq!(q[0]["request_id"], id);
    assert_eq!(q[0]["account_id"], 2);
    run(
        &[
            "export",
            "1",
            "--operator",
            "1",
            "private",
            "--request",
            &id,
        ],
        false,
    );
    run(
        &[
            "anonymize-comments",
            "2",
            "--operator",
            "1",
            "--request",
            &id,
        ],
        false,
    );
    let a = run(&args, true);
    assert_eq!(a["comments"], 1);
    assert_eq!(a["withheld_comments"], 1);
    assert!(a["dry_run"].as_bool().unwrap());
    let manual = run(&args[..6], true);
    assert_ne!(digest(&manual), digest(&a));
    let apply = |plan: &Value, ok| run(&[args.as_slice(), &["--apply", digest(plan)]].concat(), ok);
    apply(&manual, false);
    assert!(!tmp.path().join("private").exists());
    s.db()
        .execute("UPDATE wp_users SET display_name='Revised' WHERE ID=2", [])
        .unwrap();
    apply(&a, false);
    let b = run(&args, true);
    assert_ne!(digest(&a), digest(&b));
    assert_eq!(apply(&b, true)["files_written"], 2);
    let zip = tmp.path().join("private/export.zip");
    let bytes = std::fs::read(&zip).unwrap();
    assert!(bytes.starts_with(b"PK"));
    assert!(!String::from_utf8_lossy(&bytes).contains(&id));
    assert_eq!(history(&s, &actor).await[0]["state"], "completed");
    assert_eq!(queue(&s), json!([]));
    let retry = apply(&b, true);
    assert_eq!(retry["already_applied"], true);
    assert_eq!(retry["files_written"], 0);
    assert_eq!(std::fs::read(&zip).unwrap(), bytes);
    post(
        &s,
        &actor,
        json!({"operation":"withdraw","action":"export","request_id":id}),
        409,
    )
    .await;
}

#[tokio::test]
async fn confirmed_comment_identity_removal_is_withdrawable_atomic_and_idempotent() {
    let (s, _, owner) = setup().await;
    let action = "anonymize-comments";
    let first = open(&s, &owner, action).await;
    post(
        &s,
        &owner,
        json!({"operation":"confirm","request_id":first,"action":action}),
        400,
    )
    .await;
    confirm(&s, &owner, &first, action).await;
    let review = |id: &str| {
        cli(
            &s,
            s.temp.path(),
            &[action, "2", "--operator", "1", "--request", id],
            true,
        )
    };
    let apply = |id: &str, plan: &Value, ok| {
        cli(
            &s,
            s.temp.path(),
            &[
                action,
                "2",
                "--operator",
                "1",
                "--request",
                id,
                "--apply",
                digest(plan),
            ],
            ok,
        )
    };
    let a = review(&first);
    for _ in 0..2 {
        let cancel = post(
            &s,
            &owner,
            json!({"operation":"withdraw","request_id":first,"action":action}),
            200,
        )
        .await;
        assert_eq!(cancel["state"], "withdrawn");
    }
    apply(&first, &a, false);
    let second = open(&s, &owner, action).await;
    confirm(&s, &owner, &second, action).await;
    let b = review(&second);
    assert_ne!(digest(&a), digest(&b));
    assert_eq!(b["eligible"], 1);
    apply(&second, &a, false);
    let db = s.db();
    // Force a local write failure after the comment update. The receipt
    // and the entire identity change must roll back with request state.
    db.execute_batch("CREATE TRIGGER block_completion BEFORE UPDATE OF state ON wpr_privacy_requests WHEN NEW.state='completed' BEGIN SELECT RAISE(ABORT,'test rollback'); END;").unwrap();
    apply(&second, &b, false);
    assert_eq!(queue(&s)[0]["state"], "confirmed");
    let bound = || {
        db.query_row(
            "SELECT count(*) FROM wp_comments WHERE user_id=2",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!(bound(), 2);
    db.execute_batch("DROP TRIGGER block_completion").unwrap();
    assert_eq!(apply(&second, &b, true)["changed"], 1);
    assert_eq!(bound(), 1);
    assert_eq!(db.query_row("SELECT count(*) FROM wp_comments WHERE user_id IS NULL AND comment_author_email='' AND comment_content='Keep this note'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(history(&s, &owner).await[0]["state"], "completed");
    db.execute_batch("INSERT INTO wp_comments(comment_post_ID,user_id,comment_author,comment_author_email,comment_content,comment_approved) VALUES(20,2,'Sample','member@example.test','Later','approved');").unwrap();
    assert_eq!(apply(&second, &b, true)["already_applied"], true);
    assert_eq!(bound(), 2);
    let receipts:i64=db.query_row("SELECT count(*) FROM wpr_privacy_requests WHERE state='completed' AND result_count=1 AND operator_id=1 AND confirmed_at<=closed_at AND plan_sha256=?",[digest(&b)],|r|r.get(0)).unwrap();
    assert_eq!(receipts, 1);
}

#[tokio::test]
async fn session_expiration_role_and_identity_are_rechecked_on_each_approval() {
    let (s, _, a) = setup().await;
    let tmp = tempfile::tempdir().unwrap();
    let start = |id: &str| {
        cli(
            &s,
            tmp.path(),
            &["export", "2", "--operator", "1", "private", "--request", id],
            true,
        )
    };
    let blocked = |id: &str, plan: &Value| {
        cli(
            &s,
            tmp.path(),
            &[
                "export",
                "2",
                "--operator",
                "1",
                "private",
                "--request",
                id,
                "--apply",
                digest(plan),
            ],
            false,
        );
        assert!(!tmp.path().join("private").exists());
    };
    let db = s.db();
    let id = open(&s, &a, "export").await;
    db.execute(
        "UPDATE wpr_privacy_requests SET expires_at=unixepoch()-1 WHERE request_id=?",
        [&id],
    )
    .unwrap();
    post(
        &s,
        &a,
        json!({"operation":"confirm","action":"export","request_id":id}),
        409,
    )
    .await;
    assert_eq!(history(&s, &a).await[0]["state"], "expired");
    let id = open(&s, &a, "export").await;
    confirm(&s, &a, &id, "export").await;
    let plan = start(&id);
    db.execute_batch("UPDATE wp_users SET role='editor' WHERE ID=1")
        .unwrap();
    blocked(&id, &plan);
    db.execute_batch("UPDATE wp_users SET role='administrator' WHERE ID=1; UPDATE wp_users SET user_email='replacement@example.test' WHERE ID=2").unwrap();
    blocked(&id, &plan);
    assert_eq!(queue(&s), json!([]));
    let next = open(&s, &a, "export").await;
    confirm(&s, &a, &next, "export").await;
    let after = start(&next);
    db.execute_batch("UPDATE sessions SET expires=unixepoch()-1 WHERE user_id=2")
        .unwrap();
    blocked(&next, &after);
    assert_eq!(queue(&s), json!([]));
    s.request(&a, "GET", URL, &[], vec![]).await.expect(401);
}

#[tokio::test]
async fn a_second_login_can_withdraw_but_not_confirm_another_session() {
    let s = Site::new(true);
    let primary = s.admin().await;
    let second = s.admin().await;
    let id = open(&s, &primary, "export").await;
    post(
        &s,
        &second,
        json!({"operation":"confirm","request_id":id,"action":"export"}),
        403,
    )
    .await;
    confirm(&s, &primary, &id, "export").await;
    assert_eq!(queue(&s)[0]["request_id"], id);
    post(
        &s,
        &second,
        json!({"operation":"withdraw","request_id":id,"action":"export"}),
        200,
    )
    .await;
    assert_eq!(queue(&s), json!([]));
    let id = open(&s, &primary, "export").await;
    confirm(&s, &primary, &id, "export").await;
    s.db()
        .execute("DELETE FROM sessions WHERE nonce=?", [&primary.nonce])
        .unwrap();
    assert_eq!(queue(&s), json!([]));
    assert_eq!(history(&s, &second).await[0]["state"], "expired");
}
