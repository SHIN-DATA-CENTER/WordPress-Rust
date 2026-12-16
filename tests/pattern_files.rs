mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::{fs, process::Command};

const ISSUE: &str = "blocks/wpr-pattern-import";
const BLOCK: &str = "<!-- wp:group --><div class=\"wp-block-group\"><!-- wp:heading --><h2>春 🌸</h2><!-- /wp:heading --></div><!-- /wp:group -->";
fn sample() -> Value {
    json!({"__file":"wp_block","title":"季節の便り","content":BLOCK,"syncStatus":"unsynced"})
}

fn command(s: &Site, args: &[&str], success: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_ORIGIN", BASE)
        .env("WP_DATA_DIR", s.temp.path())
        .env_remove("WP_SITE")
        .current_dir(s.temp.path())
        .arg("pattern")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        result.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    if !success {
        return Value::Null;
    }
    serde_json::from_slice(&result.stdout).unwrap()
}
fn patterns(s: &Site) -> i64 {
    s.db()
        .query_row(
            "SELECT COUNT(*) FROM wp_posts WHERE post_type='wp_block'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}
#[tokio::test]
async fn cli_file_to_review_only_draft_then_web_roundtrip() {
    let s = Site::new(true);
    let owner = s.admin().await;
    let input = s.temp.path().join("incoming.json");
    fs::write(&input, sample().to_string()).unwrap();
    let plan = command(
        &s,
        &["import", "incoming.json", "--author", "1", "--dry-run"],
        true,
    );
    assert_eq!(plan["blocks"], 2);
    assert_eq!(plan["dry_run"], true);
    assert_eq!(patterns(&s), 0);
    let args = [
        "import",
        "incoming.json",
        "--author",
        "1",
        "--apply",
        plan["plan_sha256"].as_str().unwrap(),
    ];
    fs::write(&input, format!("{}\n", sample())).unwrap();
    command(&s, &args, false);
    assert_eq!(patterns(&s), 0);
    fs::write(&input, sample().to_string()).unwrap();
    let applied = command(&s, &args, true);
    let id = applied["id"].as_i64().unwrap();
    assert_eq!(applied["existing"], false);
    let repeat = command(&s, &args, true);
    assert_eq!(repeat["existing"], true);
    assert_eq!(repeat["id"], id);
    let uri = format!("blocks/{id}");
    let post = s
        .api(&owner, "GET", &format!("{uri}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(post["status"], "draft");
    assert_eq!(post["wp_pattern_sync_status"], "unsynced");
    assert_eq!(post["content"]["raw"], BLOCK);
    assert_eq!(post["author"], 1);
    let args = ["export", &id.to_string(), "copy.json"];
    command(&s, &args, true);
    let out = s.temp.path().join("copy.json");
    let result = fs::read(&out).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&result).unwrap(), sample());
    command(&s, &args, false);
    assert_eq!(fs::read(&out).unwrap(), result);
    let api = format!("{uri}/wpr-pattern-export?version={}", post["version"]);
    assert_eq!(
        s.api(&owner, "GET", &api, Value::Null)
            .await
            .expect(200)
            .json(),
        sample()
    );
    s.api(&owner, "POST", &uri, json!({"title":"Local changes"}))
        .await
        .expect(200);
    s.api(&owner, "GET", &api, Value::Null).await.expect(409);
    let earlier = s
        .api(
            &owner,
            "POST",
            ISSUE,
            json!({"json":String::from_utf8(result).unwrap()}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(earlier["existing"], true);
    assert_eq!(earlier["id"], id);
    assert_eq!(patterns(&s), 1);
    s.api(&owner, "DELETE", &uri, Value::Null).await.expect(200);
    s.api(&owner, "POST", ISSUE, json!({"json":sample().to_string()}))
        .await
        .expect(409);
    assert_eq!(patterns(&s), 1);
}

#[tokio::test]
async fn review_and_apply_require_matching_file_and_editor_session() {
    let s = Site::new(true);
    let owner = s.admin().await;
    let mut file = sample();
    file["syncStatus"] = json!("partial");
    let json = file.to_string();
    let request = json!({"json":json});
    s.api(&Client::default(), "POST", ISSUE, request.clone())
        .await
        .expect(401);
    let session = Client {
        cookie: owner.cookie.clone(),
        ..Default::default()
    };
    s.api(&session, "POST", ISSUE, request.clone())
        .await
        .expect(403);
    let password = wordpress_rust::auth::random();
    for role in ["editor", "author"] {
        s.api(&owner,"POST","users",json!({"username":role,"password":password,"email":format!("{role}@example.test"),"roles":[role]})).await.expect(201);
    }
    let author = s.login("author", &password).await;
    s.api(&author, "POST", ISSUE, request.clone())
        .await
        .expect(403);
    let editor = s.login("editor", &password).await;
    let options = s
        .api(&editor, "OPTIONS", ISSUE, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(options["methods"], json!(["POST"]));
    let plan = s
        .api(&editor, "POST", ISSUE, request.clone())
        .await
        .expect(200)
        .json();
    assert_eq!(plan["syncStatus"], "partial");
    assert!(plan.get("content").is_none());
    let apply = json!({"json":json,"apply":plan["plan_sha256"]});
    s.api(&owner, "POST", ISSUE, apply.clone())
        .await
        .expect(409);
    s.api(
        &editor,
        "POST",
        ISSUE,
        json!({"json":sample().to_string(),"apply":plan["plan_sha256"]}),
    )
    .await
    .expect(409);
    assert_eq!(patterns(&s), 0);
    let saved = s
        .api(&editor, "POST", ISSUE, apply.clone())
        .await
        .expect(201)
        .json();
    let id = saved["id"].as_i64().unwrap();
    let retry = s
        .api(&editor, "POST", ISSUE, apply)
        .await
        .expect(200)
        .json();
    assert_eq!(retry["existing"], true);
    let view = s
        .api(
            &editor,
            "GET",
            &format!("blocks/{id}?context=edit"),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(view["wp_pattern_sync_status"], "partial");
    assert_eq!(view["status"], "draft");
    let route = format!("blocks/{id}/wpr-pattern-export?version={}", view["version"]);
    s.api(&author, "GET", &route, Value::Null).await.expect(403);
    assert_eq!(
        s.api(&editor, "GET", &route, Value::Null)
            .await
            .expect(200)
            .json(),
        file
    );
    file.as_object_mut().unwrap().remove("syncStatus");
    let legacy = s
        .api(&editor, "POST", ISSUE, json!({"json":file.to_string()}))
        .await
        .expect(200)
        .json();
    assert_eq!(legacy["syncStatus"], "");
    assert_eq!(patterns(&s), 1);
}

#[tokio::test]
async fn foreign_references_unsupported_files_and_unknown_fields_never_create_posts() {
    let s = Site::new(true);
    let owner = s.admin().await;
    for contents in [
        "",
        "plain text",
        "<!-- wp:paragraph -->",
        r#"<!-- wp:image {"id":3} /-->"#,
        r#"<!-- wp:block {"ref":2} /-->"#,
        r#"<!-- wp:pattern {"slug":"external/slug"} /-->"#,
        r#"<!-- wp:group --><!-- wp:navigation {"ref":4} /--><!-- /wp:group -->"#,
    ] {
        let mut file = sample();
        file["content"] = json!(contents);
        s.api(&owner, "POST", ISSUE, json!({"json":file.to_string()}))
            .await
            .expect(400);
    }
    for (name, val) in [
        ("__file", json!("wp_template")),
        ("title", json!("  ")),
        ("syncStatus", json!("unknown")),
        ("author", json!(1)),
        ("status", json!("publish")),
    ] {
        let mut file = sample();
        file[name] = val;
        s.api(&owner, "POST", ISSUE, json!({"json":file.to_string()}))
            .await
            .expect(400);
    }
    s.api(
        &owner,
        "POST",
        ISSUE,
        json!({"json":sample().to_string(),"status":"publish"}),
    )
    .await
    .expect(400);
    let local = s.temp.path().join("large.json");
    fs::write(&local, vec![b' '; 1024 * 1024 + 1]).unwrap();
    command(&s, &["import", "large.json", "--author", "1"], false);
    command(&s, &["import", "../large.json", "--author", "1"], false);
    assert_eq!(patterns(&s), 0);
}
