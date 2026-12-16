mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use std::{fs, process::Command};
use wordpress_rust::{mysql, wxr};

const SQL: &str = include_str!("fixtures/wordpress-7.2.sql");
fn comment(id: i64, parent: i64, message: &str, status: &str) -> String {
    format!(
        r#"<wp:comment><wp:comment_id>{id}</wp:comment_id><wp:comment_parent>{parent}</wp:comment_parent>
<wp:comment_type>comment</wp:comment_type><wp:comment_user_id>1</wp:comment_user_id>
<wp:comment_author>Sample Guest</wp:comment_author><wp:comment_author_email>internal@example.invalid</wp:comment_author_email>
<wp:comment_date_gmt>2026-10-01 01:02:03</wp:comment_date_gmt>
<wp:comment_approved>{status}</wp:comment_approved><wp:comment_content><![CDATA[{message}]]></wp:comment_content>
<wp:commentmeta><wp:meta_key>sample</wp:meta_key><wp:meta_value>private metadata</wp:meta_value></wp:commentmeta>
<wp:commentmeta><wp:meta_key>_wpr_ignore</wp:meta_key><wp:meta_value>ignored</wp:meta_value></wp:commentmeta>
</wp:comment>"#
    )
}
fn item(id: i64, body: &str) -> String {
    format!(
        r#"<item><title>Imported {id}</title><link>https://before.example.test/read-{id}/</link>
        <guid>https://before.example.test/?p={id}</guid>
        <wp:post_id>{id}</wp:post_id><wp:post_type>post</wp:post_type>
        <wp:post_name>read-{id}</wp:post_name><wp:status>publish</wp:status>
        <wp:post_password></wp:post_password><wp:comment_status>open</wp:comment_status>
        <wp:post_date_gmt>2026-09-11 01:00:00</wp:post_date_gmt>{body}</item>"#
    )
}
fn export(body: &str) -> String {
    format!(
        r#"<rss version="2.0" xmlns:wp="http://wordpress.org/export/1.2/"><channel>
        <wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>https://before.example.test</wp:base_blog_url>
        {body}</channel></rss>"#
    )
}
fn initial() -> Site {
    let site = Site::new(false);
    let raw = export(&(item(1, &comment(91, 0, "First", "1")) + &item(8, "")));
    wxr::import(&site.db(), BASE, &raw, None, false).unwrap();
    site
}
fn id(site: &Site, kind: &str, old: i64) -> i64 {
    site.db()
        .query_row(
            "SELECT local_id FROM wxr_objects WHERE kind=? AND external_id=?",
            [kind, &old.to_string()],
            |r| r.get(0),
        )
        .unwrap()
}
fn count(site: &Site, query: &str) -> i64 {
    site.db().query_row(query, [], |r| r.get(0)).unwrap()
}
fn run(site: &Site, input: &str, format: &str, flags: &[&str], ok: bool) -> Value {
    let file = site.temp.path().join("discussion.dat");
    fs::write(&file, input).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"));
    cmd.env("WP_DATA_DIR", site.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .args(["import-comments", format])
        .arg(&file);
    if format == "mysql" {
        cmd.args(["--prefix", "lab_"]);
    }
    let result = cmd.args(flags).output().unwrap();
    let out = String::from_utf8(result.stdout).unwrap();
    let error = String::from_utf8(result.stderr).unwrap();
    assert_eq!(result.status.success(), ok, "{out} {error}");
    for private in [
        "Sample Guest",
        "internal@example.invalid",
        "private metadata",
        "Private follow-up",
        "local note",
    ] {
        assert!(!out.contains(private) && !error.contains(private));
    }
    if ok {
        serde_json::from_str(&out).unwrap()
    } else {
        Value::Null
    }
}
fn queue(site: &Site, input: &str, format: &str) -> Value {
    let plan = run(site, input, format, &["--dry-run"], true);
    run(
        site,
        input,
        format,
        &["--apply", plan["plan_sha256"].as_str().unwrap()],
        true,
    )
}

#[tokio::test]
async fn new_replies_follow_colliding_ids_are_held_and_only_moderators_can_publish() {
    let site = initial();
    let admin = site.admin().await;
    let post = id(&site, "post", 1);
    let previous = id(&site, "comment", 91);
    assert_ne!(post, 1);
    site.db()
        .execute(
            "UPDATE wp_comments SET comment_content='local note' WHERE comment_ID=?",
            [previous],
        )
        .unwrap();
    let before = count(&site, "SELECT COUNT(*) FROM wp_comments");
    let input = export(&item(
        1,
        &(comment(93, 92, "Private follow-up", "1")
            + &comment(
                92,
                91,
                r#"<a href="https://before.example.test/read-1/">Local article</a>"#,
                "0",
            )
            + &comment(91, 0, "Changed upstream", "trash")),
    ));
    let review = run(&site, &input, "wxr", &[], true);
    assert_eq!(review["counts"]["to_moderate"], 2);
    assert_eq!(review["counts"]["previously_approved"], 1);
    assert_eq!(review["counts"]["links_rewritten"], 1);
    assert_eq!(review["counts"]["existing"], 1);
    assert_eq!(count(&site, "SELECT COUNT(*) FROM wp_comments"), before);
    let apply = ["--apply", review["plan_sha256"].as_str().unwrap()];
    run(
        &site,
        &input.replace("Private follow-up", "Other text"),
        "wxr",
        &apply,
        false,
    );
    assert_eq!(count(&site, "SELECT COUNT(*) FROM wp_comments"), before);
    let promoted = run(&site, &input, "wxr", &apply, true);
    assert_eq!(promoted["counts"]["metadata_rows"], 2);
    assert_eq!(count(&site, "SELECT COUNT(*) FROM wp_comments"), before + 2);
    let parent = id(&site, "comment", 92);
    let child = id(&site, "comment", 93);
    let (mapped,reply,status,linked,body):(i64,i64,String,Option<i64>,String)=site.db().query_row(
        "SELECT comment_post_ID,comment_parent,comment_approved,user_id,comment_content FROM wp_comments WHERE comment_ID=?",
        [parent],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap();
    assert_eq!(
        (mapped, reply, status.as_str(), linked),
        (post, previous, "hold", None)
    );
    assert!(body.contains(&format!("{BASE}/?p={post}")));
    assert_eq!(
        count(
            &site,
            "SELECT count(*) FROM wp_comments WHERE comment_content='local note' AND comment_approved='approved'"
        ),
        1
    );
    assert_eq!(
        count(
            &site,
            "SELECT count(*) FROM wp_commentmeta WHERE meta_key='_wpr_ignore'"
        ),
        0
    );
    assert_eq!(
        site.db()
            .query_row(
                "SELECT comment_parent FROM wp_comments WHERE comment_ID=?",
                [child],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        parent
    );
    let public = format!("/wp-json/wp/v2/comments/{child}");
    site.visit(&public).await.expect(404);
    for id in [parent, child] {
        let row = site
            .api(
                &admin,
                "GET",
                &format!("comments/{id}?context=edit"),
                Value::Null,
            )
            .await
            .expect(200)
            .json();
        assert_eq!(row["status"], "hold");
        site.api(
            &admin,
            "POST",
            &format!("comments/{id}"),
            json!({"version":row["version"],"status":"approved"}),
        )
        .await
        .expect(200);
    }
    let visible = site.visit(&public).await.expect(200).json();
    assert_eq!(visible["parent"], parent);
    assert!(visible.get("author_email").is_none());
    run(&site, &input, "wxr", &apply, false);
    assert_eq!(queue(&site, &input, "wxr")["counts"]["to_moderate"], 0);
    assert_eq!(count(&site, "SELECT COUNT(*) FROM wp_comments"), before + 2);
}
#[test]
fn removed_hidden_and_filtered_parents_are_not_bypassed() {
    let site = initial();
    let old = id(&site, "comment", 91);
    site.db()
        .execute("DELETE FROM wp_comments WHERE comment_ID=?", [old])
        .unwrap();
    let data = comment(91, 0, "First", "1")
        + &comment(92, 91, "child", "1")
        + &comment(93, 92, "grandchild", "1")
        + &comment(94, 0, "filtered", "spam")
        + &comment(95, 94, "hidden parent", "1")
        + &comment(96, 0, "remote ping", "1").replace(">comment</", ">pingback</");
    let input = export(
        &(item(1, &data)
            + &item(8, &comment(97, 0, "sensitive", "1"))
                .replace("<wp:post_password>", "<wp:post_password>locked")
            + &item(99, &comment(98, 0, "not mapped", "1"))),
    );
    let report = queue(&site, &input, "wxr");
    let counts = &report["counts"];
    assert_eq!(counts["to_moderate"], 0);
    assert_eq!(counts["locally_removed_or_blocked"], 1);
    assert_eq!(counts["blocked_by_parent"], 3);
    assert_eq!(counts["excluded_type_or_status"], 2);
    assert_eq!(counts["ineligible_post"], 2);
}
#[test]
fn graph_errors_and_stale_target_plans_roll_back_even_after_an_earlier_insert() {
    let site = initial();
    let before = count(&site, "SELECT COUNT(*) FROM wp_comments");
    let first = comment(92, 91, "A", "1");
    for second in [
        comment(92, 0, "dup", "1"),
        comment(93, 94, "cycle", "1") + &comment(94, 93, "cycle", "1"),
        comment(94, 999, "orphan", "0"),
        comment(95, 0, "bad date", "0").replace("2026-10-01 01:02:03", ""),
        comment(96, 92, "dup parent", "0").replace(
            "</wp:comment>",
            "<wp:comment_parent>0</wp:comment_parent></wp:comment>",
        ),
    ] {
        run(
            &site,
            &export(&item(1, &(first.clone() + &second))),
            "wxr",
            &[],
            false,
        );
    }
    run(
        &site,
        &export(&(item(1, &first) + &item(8, &comment(93, 92, "cross", "1")))),
        "wxr",
        &[],
        false,
    );
    let input = export(&item(1, &first));
    run(&site, &input.replace("?p=1", "?p=333"), "wxr", &[], false);
    run(
        &site,
        &input.replace("before.example.test", "another.invalid"),
        "wxr",
        &[],
        false,
    );
    let plan = run(&site, &input, "wxr", &[], true);
    site.db()
        .execute(
            "UPDATE wp_posts SET version=version+1 WHERE ID=?",
            [id(&site, "post", 1)],
        )
        .unwrap();
    run(
        &site,
        &input,
        "wxr",
        &["--apply", plan["plan_sha256"].as_str().unwrap()],
        false,
    );
    assert_eq!(count(&site, "SELECT COUNT(*) FROM wp_comments"), before);
    assert_eq!(
        count(
            &site,
            "SELECT COUNT(*) FROM wxr_objects WHERE kind='comment' AND external_id='92'"
        ),
        0
    );
}
#[test]
fn mysql_preserves_source_local_time_and_existing_moderation() {
    let site = Site::new(true);
    mysql::import(
        &site.db(),
        BASE,
        SQL,
        &mysql::Options {
            prefix: Some("lab_"),
            ..Default::default()
        },
    )
    .unwrap();
    let source = format!(
        "{SQL}\nINSERT INTO lab_options VALUES (999,'timezone_string','Asia/Tokyo','yes');\nINSERT INTO lab_comments VALUES (52,4,'Sample Guest','internal@example.invalid','','','2026-12-10 11:15:00','0000-00-00 00:00:00','Private follow-up',0,'1','','comment',51,22);\n"
    );
    let plan = queue(&site, &source, "mysql");
    assert_eq!(plan["counts"]["to_moderate"], 1);
    assert_eq!(plan["counts"]["local_dates_converted"], 1);
    assert_eq!(plan["counts"]["existing"], 2);
    let (stamp,parent,status):(String,i64,String)=site.db().query_row(
       "SELECT comment_date,comment_parent,comment_approved FROM wp_comments WHERE comment_ID=?",[id(&site,"comment",52)],
       |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(stamp, "2026-12-10 02:15:00");
    assert_eq!(parent, id(&site, "comment", 51));
    assert_eq!(status, "hold");
    assert_eq!(queue(&site, &source, "mysql")["counts"]["to_moderate"], 0);
    run(
        &site,
        &source.replace("(52,4,", "(52,999,"),
        "mysql",
        &[],
        false,
    );
}
