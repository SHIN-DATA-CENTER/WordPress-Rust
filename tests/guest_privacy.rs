//! Trusted local-only privacy operations; no external users or mailbox.
mod common;
#[path = "common/private_archive.rs"]
mod private_archive;
use common::{BASE, Site};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use wordpress_rust::db;

fn site() -> Site {
    let s = Site::new(true);
    s.db().execute_batch("
        INSERT INTO wp_users(ID,user_login,user_pass,user_nicename,user_email,display_name,role)
        VALUES (2,'member','disabled','member','member@example.test','Member','subscriber');
        INSERT INTO wp_posts(ID,post_type,post_author,post_name,post_title,post_content,post_status)
        VALUES (20,'post',1,'journal','Unrelated title','Unrelated body','publish');
        INSERT INTO wp_comments(comment_ID,user_id,comment_post_ID,comment_parent,comment_author,
            comment_author_email,comment_author_url,comment_content,comment_approved,comment_type) VALUES
        (10,NULL,20,0,'Visitor A','VIsitor@example.test','https://writer.example.test','Reviewed <i>entry</i>','approved','comment'),
        (11,NULL,20,10,'Visitor B','visitor@example.test','','Held question','hold',''),
        (12,NULL,20,10,'Another visitor','visitor@example.test','','Same address other writer','approved','comment'),
        (13,2,20,0,'Member','visitor@example.test','','Linked record','approved','comment'),
        (14,NULL,20,0,'Other','member@example.test','','Matching local account','approved','comment'),
        (15,NULL,20,0,'Other','another@example.test','','Different guest','approved','comment'),
        (16,NULL,20,0,'Visitor','visitor@example.test','','Moderated spam','spam','comment'),
        (17,NULL,20,0,'Visitor','visitor@example.test','','Removed trash','trash','comment'),
        (18,NULL,20,0,'Visitor','visitor@example.test','','Trackback text','approved','trackback'),
        (19,NULL,20,0,'No mail','','','No association','approved','comment');
        INSERT INTO wp_commentmeta(comment_id,meta_key,meta_value) VALUES(11,'private','Moderation marker');").unwrap();
    s
}

const PERSON: &str = r#"{"email":"visitor@example.test","comment_ids":[10,11]}"#;
const SAME: &str = r#"{"comment_ids":[11,10],"email":"VISITOR@example.test"}"#;
const REMOVE: &[&str] = &["anonymize-guest", "--operator", "1"];
const EXPORT: &[&str] = &["export-guest", "--operator", "1", "review"];

fn cli(s: &Site, cwd: &Path, args: &[&str], input: &str, ok: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .current_dir(cwd)
        .env("WP_DATA_DIR", s.temp.path())
        .env("WP_ORIGIN", BASE)
        .env("WP_LISTEN", "127.0.0.1:8787")
        .env_remove("WP_SITE")
        .env_remove("WP_SETUP_KEY")
        .arg("privacy")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert_eq!(result.status.success(), ok, "{stderr}");
    for private in [
        "@example.test",
        "Visitor A",
        "Reviewed",
        "Moderation marker",
        "Held question",
        "writer.example.test",
        "member@example",
        "Another visitor",
    ] {
        assert!(!stdout.contains(private) && !stderr.contains(private));
    }
    if !ok {
        assert!(stdout.is_empty());
        return Value::Null;
    }
    serde_json::from_str(&stdout).unwrap()
}

fn affected(s: &Site) -> i64 {
    s.db().query_row("SELECT count(*) FROM wp_comments WHERE comment_author_email='' AND comment_ID IN(10,11,12,13)",[],|r|r.get(0)).unwrap()
}

#[test]
fn guest_zip_requires_separate_approval_and_retains_the_scoped_report() {
    let s = site();
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path();
    let zip = &[EXPORT, &["--zip"]].concat();
    let plan = cli(&s, cwd, zip, PERSON, true);
    let other = cli(&s, cwd, EXPORT, PERSON, true);
    assert_ne!(plan["plan_sha256"], other["plan_sha256"]);
    assert_eq!(plan["files_written"], 0);
    let digest = plan["plan_sha256"].as_str().unwrap();
    let confirmation = &["--verified", "--apply", digest];
    cli(
        &s,
        cwd,
        &[zip.as_slice(), &["--apply", digest]].concat(),
        PERSON,
        false,
    );
    cli(&s, cwd, &[EXPORT, confirmation].concat(), PERSON, false);
    cli(&s, cwd, &[REMOVE, &["--zip"]].concat(), "", false);
    assert!(!cwd.join("review").exists());
    let loose: &[&str] = &["export-guest", "--operator", "1", "plain"];
    let regular = cli(&s, cwd, loose, PERSON, true);
    cli(
        &s,
        cwd,
        &[
            loose,
            &[
                "--verified",
                "--apply",
                regular["plan_sha256"].as_str().unwrap(),
            ],
        ]
        .concat(),
        PERSON,
        true,
    );
    let apply = [zip.as_slice(), confirmation].concat();
    let done = cli(&s, cwd, &apply, SAME, true);
    assert_eq!(done["files_written"], 2);
    assert_eq!(done["changed"], 0);
    let archive = private_archive::verify(&cwd.join("review"), &cwd.join("plain"));
    let present = |needle: &str| {
        archive
            .windows(needle.len())
            .any(|chunk| chunk == needle.as_bytes())
    };
    assert!(present("Held question"));
    assert!(!present("Same address") && !present("Moderation marker"));
    assert_eq!(affected(&s), 0);
    cli(&s, cwd, &apply, PERSON, false);
}

#[test]
fn report_is_scoped_to_explicitly_verified_ids_and_reviewed_target() {
    let s = site();
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path();
    let plan = cli(&s, cwd, EXPORT, PERSON, true);
    assert_eq!(
        plan,
        cli(&s, cwd, &[EXPORT, &["--dry-run"]].concat(), SAME, true)
    );
    assert_eq!(plan["eligible"], 2);
    assert_eq!(plan["files_written"], 0);
    assert_eq!(plan["retained_commentmeta"], 1);
    let hash = plan["plan_sha256"].as_str().unwrap();
    let confirm = ["--verified", "--apply", hash];
    let output = cwd.join("review");
    cli(
        &s,
        cwd,
        &[EXPORT, &["--apply", hash]].concat(),
        PERSON,
        false,
    );
    cli(&s, cwd, &[REMOVE, &confirm].concat(), PERSON, false);
    cli(
        &s,
        cwd,
        &[&EXPORT[..3], &["elsewhere"], &confirm].concat(),
        PERSON,
        false,
    );
    cli(&s, s.temp.path(), EXPORT, PERSON, false);
    assert!(!output.exists() && !cwd.join("elsewhere").exists());
    let args = [EXPORT, &confirm].concat();
    let saved = cli(&s, cwd, &args, SAME, true);
    assert_eq!(saved["files_written"], 3);
    assert_eq!(saved["changed"], 0);
    assert_eq!(affected(&s), 0);
    let json = fs::read_to_string(output.join("report.json")).unwrap();
    let html = fs::read_to_string(output.join("report.html")).unwrap();
    let doc: Value = serde_json::from_str(&json).unwrap();
    assert!(doc.get("user").is_none() && doc.get("media").is_none());
    assert_eq!(doc["comments"]["items"].as_object().unwrap().len(), 2);
    assert!(html.contains("Reviewed &lt;i&gt;entry&lt;/i&gt;"));
    assert!(html.contains("Held question"));
    assert!(html.contains("default-src 'none'"));
    for value in [
        "Another visitor",
        "Same address",
        "Other",
        "Unrelated title",
        "Linked record",
        "Moderation marker",
        "comment-12",
        "Trackback",
        "user_pass",
        "<script",
        "<a href=",
    ] {
        assert!(!json.contains(value) && !html.contains(value), "{value}");
    }
    cli(&s, cwd, &args, PERSON, false);
    assert_eq!(
        fs::read_to_string(output.join("report.json")).unwrap(),
        json
    );
}

#[test]
fn identity_change_pins_comment_and_annotation_state_and_retries_cannot_expand_scope() {
    let s = site();
    let cwd = s.temp.path();
    let run = |input: &str, approval: Option<&str>, ok: bool| {
        let mut args = REMOVE.to_vec();
        if let Some(proof) = approval {
            args.extend(["--verified", "--apply", proof])
        }
        cli(&s, cwd, &args, input, ok)
    };
    let digest = || {
        run(PERSON, None, true)["plan_sha256"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let db = s.db();
    let first = digest();
    db.execute_batch(
        "UPDATE wp_comments SET comment_content='Corrected question' WHERE comment_ID=11;",
    )
    .unwrap();
    run(PERSON, Some(&first), false);
    let next = digest();
    db.execute_batch("UPDATE wp_commentmeta SET meta_value='Updated note' WHERE comment_id=11;")
        .unwrap();
    run(PERSON, Some(&next), false);
    let fresh = digest();
    db::set(&db, "WPLANG", "ja").unwrap();
    run(PERSON, Some(&fresh), false);
    let proof = digest();
    run(
        r#"{"comment_ids":[10,12],"email":"visitor@example.test"}"#,
        Some(&proof),
        false,
    );
    db.execute_batch(
        "CREATE TRIGGER test_only_rollback BEFORE UPDATE ON wp_comments
        WHEN OLD.comment_ID=11 BEGIN SELECT RAISE(ABORT,'fixture interruption'); END;",
    )
    .unwrap();
    run(PERSON, Some(&proof), false);
    assert_eq!(affected(&s), 0);
    db.execute_batch("DROP TRIGGER test_only_rollback").unwrap();
    let approved = run(SAME, Some(&proof), true);
    assert_eq!(approved["changed"], 2);
    assert_eq!(affected(&s), 2);
    let check = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(
        check(
            "SELECT count(*) FROM wp_comments WHERE comment_ID IN (10,11) AND comment_author='匿名' AND comment_author_url='' AND user_id IS NULL"
        ),
        2
    );
    assert_eq!(
        check(
            "SELECT count(*) FROM wp_comments WHERE comment_ID=11 AND comment_parent=10 AND comment_content='Corrected question' AND comment_approved='hold'"
        ),
        1
    );
    assert_eq!(
        check(
            "SELECT count(*) FROM wp_commentmeta WHERE comment_id=11 AND meta_value='Updated note'"
        ),
        1
    );
    assert_eq!(
        check(
            "SELECT count(*) FROM wp_comments WHERE comment_ID IN(12,13) AND comment_author_email='visitor@example.test'"
        ),
        2
    );
    assert_eq!(
        check(
            "SELECT count(*) FROM wpr_comment_privacy_receipts WHERE changed=2 AND operator_id=1"
        ),
        1
    );
    db.execute_batch("INSERT INTO wp_comments(comment_post_ID,comment_author,comment_author_email,comment_content,comment_approved)
        VALUES(20,'New guest','visitor@example.test','Later comment','approved')").unwrap();
    let retry = run(PERSON, Some(&proof), true);
    assert_eq!(retry["already_applied"], true);
    assert_eq!(retry["changed"], 0);
    assert_eq!(
        check("SELECT count(*) FROM wp_comments WHERE comment_author='New guest'"),
        1
    );
    run(PERSON, None, false);
}

#[test]
fn a_mixed_unverified_or_ambiguous_batch_fails_closed() {
    let s = site();
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path();
    for bad in [
        String::new(),
        "{}".into(),
        PERSON.replace("[10,11]", "[10,10]"),
        PERSON.replace("[10,11]", "[-1]"),
        PERSON.replace("[10,11]", "[]"),
        PERSON.replace("visitor@example.test", ""),
        PERSON.replace("visitor@example.test", "Visitor @example.test"),
        r#"{"email":"member@example.test","comment_ids":[14]}"#.into(),
        r#"{"email":"visitor@example.test","comment_ids":[10],"include_all":true}"#.into(),
        json!({"email":"visitor@example.test","comment_ids":(1..=257).collect::<Vec<_>>()})
            .to_string(),
    ] {
        cli(&s, cwd, EXPORT, &bad, false);
    }
    for id in [13, 14, 15, 16, 17, 18, 19, 2000] {
        let input = json!({"email":"visitor@example.test","comment_ids":[10,id]}).to_string();
        cli(&s, cwd, EXPORT, &input, false);
        cli(&s, cwd, REMOVE, &input, false);
    }
    cli(
        &s,
        cwd,
        &["export-guest", "--operator", "2", "review"],
        PERSON,
        false,
    );
    cli(
        &s,
        cwd,
        &["anonymize-guest", "--operator", "2"],
        PERSON,
        false,
    );
    db::set(&s.db(), "_wpr_network_archived", "1").unwrap();
    cli(&s, cwd, REMOVE, PERSON, false);
    db::set(&s.db(), "_wpr_network_archived", "0").unwrap();
    db::set(&s.db(), "siteurl", "https://elsewhere.example.test").unwrap();
    cli(&s, cwd, EXPORT, PERSON, false);
    assert!(!cwd.join("review").exists());
    assert_eq!(affected(&s), 0);
}
