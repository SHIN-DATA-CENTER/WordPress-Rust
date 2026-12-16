mod common;
use common::{BASE, Site};
use serde_json::Value;
use std::{fs, process::Command};

const WXR: &str = r#"<rss xmlns:wp="http://wordpress.org/export/1.2/" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/"><channel>
<wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>https://canary.example.test</wp:base_blog_url>
<wp:author><wp:author_id>7</wp:author_id><wp:author_login>CanaryByline</wp:author_login></wp:author>
<item>
<title>CanaryParent</title><link>https://canary.example.test/parent/</link><wp:post_id>1</wp:post_id>
<wp:post_type>page</wp:post_type><wp:post_name>parent</wp:post_name><wp:status>publish</wp:status>
<dc:creator>CanaryByline</dc:creator><wp:post_date_gmt>2025-03-23 08:01:02</wp:post_date_gmt>
<category domain="post_tag" nicename="canary-term">Canary tag</category>
<wp:comment><wp:comment_id>9</wp:comment_id><wp:comment_approved>1</wp:comment_approved>
<wp:comment_content>CanaryReply</wp:comment_content><wp:commentmeta><wp:meta_key>comment-meta</wp:meta_key><wp:meta_value>CanaryKey</wp:meta_value></wp:commentmeta></wp:comment>
<wp:comment><wp:comment_id>10</wp:comment_id><wp:comment_parent>9</wp:comment_parent><wp:comment_approved>0</wp:comment_approved><wp:comment_content>Second</wp:comment_content></wp:comment>
</item>
<item>
<title>CanaryChild</title><wp:post_id>2</wp:post_id><wp:post_type>page</wp:post_type><wp:post_name>child</wp:post_name>
<wp:status>publish</wp:status><wp:post_password>CanaryPassword</wp:post_password><wp:post_parent>1</wp:post_parent>
<wp:post_date_gmt>2025-03-24 09:02:01</wp:post_date_gmt>
<content:encoded><![CDATA[<p><a href="https://canary.example.test/parent/">Canary link</a></p>]]></content:encoded>
<wp:postmeta><wp:meta_key>repeat</wp:meta_key><wp:meta_value>CanaryOne</wp:meta_value></wp:postmeta>
<wp:postmeta><wp:meta_key>repeat</wp:meta_key><wp:meta_value>a:1:{i:0;s:3:"two";}</wp:meta_value></wp:postmeta>
<wp:postmeta><wp:meta_key>_edit_lock</wp:meta_key><wp:meta_value>Ignored</wp:meta_value></wp:postmeta>
</item>
</channel></rss>"#;

fn run(site: &Site, args: &[&str], success: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", site.temp.path())
        .env("WP_ORIGIN", BASE)
        .env("WP_SITE", "")
        .env("WP_LISTEN", "127.0.0.1:8787")
        .current_dir(site.temp.path())
        .args(args)
        .output()
        .unwrap();
    let out = String::from_utf8(result.stdout).unwrap();
    let err = String::from_utf8(result.stderr).unwrap();
    assert!(!out.to_lowercase().contains("canary") && !err.to_lowercase().contains("canary"));
    assert_eq!(result.status.success(), success, "{args:?}: {out} {err}");
    if out.trim().is_empty() {
        assert!(!success);
        Value::Null
    } else {
        serde_json::from_str(&out).unwrap()
    }
}
fn version(db: &rusqlite::Connection) -> i64 {
    db.query_row("PRAGMA data_version", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn compares_remapped_parents_authors_urls_ordered_private_metadata_and_replies() {
    let site = Site::new(false);
    let source = site.temp.path().join("src.xml");
    fs::write(&source, WXR).unwrap();
    run(&site, &["import", "src.xml"], true);
    let db = site.db();
    let before = version(&db);
    let args = ["audit-import", "wxr", "src.xml", "--strict"];
    let data = run(&site, &args, true);
    assert_eq!(data["format"], "wordpress-rust/import-audit-v1");
    assert_eq!(data["read_only"], true);
    assert_eq!(data["needs_review"], false);
    let c = &data["checks"];
    for k in [
        "source_items",
        "checked_items",
        "source_replies",
        "checked_replies",
        "remapped_ids",
    ] {
        assert_eq!(c[k], 2, "{k}");
    }
    assert_eq!(c["policy_private"], 1);
    assert_eq!(c["rewritten_texts"], 1);
    assert_eq!(c["matched_by_kind"]["pages"], 2);
    assert_eq!(version(&db), before);

    db.execute_batch("UPDATE wp_posts SET post_parent=0, post_author=1, post_title='edited', post_status='publish', post_date='2024-01-01 00:00:00' WHERE post_name='child';
        DELETE FROM wp_postmeta WHERE meta_id=(SELECT max(meta_id) FROM wp_postmeta WHERE meta_key='repeat');
        DELETE FROM wp_term_relationships WHERE object_id=(SELECT ID FROM wp_posts WHERE post_name='parent');
        UPDATE wp_comments SET comment_parent=0,comment_approved='approved',comment_content='edited' WHERE comment_content='Second';
        DELETE FROM wp_commentmeta WHERE meta_key='comment-meta';").unwrap();
    let before = version(&db);
    let mismatch = run(&site, &args, false);
    assert_eq!(mismatch["needs_review"], true);
    assert_eq!(run(&site, &args[..3], true), mismatch);
    for key in [
        "title_changes",
        "status_changes",
        "parent_changes",
        "now_public",
        "byline_changes",
        "date_changes",
        "metadata_changes",
        "missing_term_links",
        "reply_relationship_changes",
        "reply_status_changes",
        "reply_body_changes",
        "reply_metadata_changes",
    ] {
        assert_eq!(
            mismatch["checks"]["differences"][key], 1,
            "{key} {mismatch}"
        );
    }
    assert_eq!(version(&db), before);
    assert_eq!(fs::read_to_string(&source).unwrap(), WXR);
    db.execute("DELETE FROM wp_posts WHERE post_name='child'", [])
        .unwrap();
    assert_eq!(
        run(&site, &args, false)["checks"]["differences"]["missing_items"],
        1
    );
}

fn sql(size: usize) -> String {
    let rows=(1..=size).map(|id|{
        let status=if id%5==0{"draft"}else{"publish"};
        let kind=if id%2==0{"page"}else{"post"};
        let parent=if id%4==0{id-2}else{0};
        format!("({id},'{kind}','{status}','','source-{id}','Canaryサンプル{id}','<p>{id}</p>','2026-02-03 09:45:10','0000-00-00 00:00:00',{parent})")
    }).collect::<Vec<_>>().join(",");
    format!("INSERT INTO lab_options(option_name,option_value) VALUES ('home','https://canary.example.test'),('timezone_string','Asia/Tokyo');
        INSERT INTO lab_posts(ID,post_type,post_status,post_password,post_name,post_title,post_content,post_date,post_date_gmt,post_parent) VALUES {rows};")
}

#[test]
fn sql_roundtrip_counts_three_sizes_and_idempotent_retries_in_source_time() {
    for n in [8, 128, 1024] {
        let site = Site::new(false);
        let source = site.temp.path().join("input.sql");
        fs::write(&source, sql(n)).unwrap();
        let args = ["import-mysql", "input.sql", "--prefix", "lab_"];
        let audit = [
            "audit-import",
            "mysql",
            "input.sql",
            "--prefix",
            "lab_",
            "--strict",
        ];
        run(&site, &args, true);
        let db = site.db();
        let before = version(&db);
        let report = run(&site, &audit, true);
        assert_eq!(report["needs_review"], false);
        assert_eq!(report["checks"]["source_by_kind"]["pages"], n / 2);
        assert_eq!(report["checks"]["matched_by_kind"]["posts"], n / 2);
        assert_eq!(report["checks"]["checked_items"], n);
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM wp_posts WHERE post_date='2026-02-03 00:45:10'",
                [],
                |r| r.get::<_, usize>(0)
            )
            .unwrap(),
            n
        );
        assert_eq!(version(&db), before);
        let retry = run(&site, &args, true);
        assert_eq!(retry["content"]["skipped_existing"], n);
        assert_eq!(retry["content"]["created"], 0);
        assert_eq!(run(&site, &audit, true), report);
        let orphan = format!(
            "{}\nINSERT INTO lab_postmeta(post_id,meta_key,meta_value) VALUES (9000,'canary','missing');",
            sql(n)
        );
        fs::write(&source, orphan).unwrap();
        let mismatch = run(&site, &audit, false);
        assert_eq!(mismatch["mysql"]["unpaired_postmeta"], 1);
        assert_eq!(mismatch["checks"]["differences"]["unpaired_sql_rows"], 1);
        let missing = sql(n + 1);
        fs::write(&source, missing).unwrap();
        assert_eq!(
            run(&site, &audit, false)["checks"]["differences"]["missing_items"],
            1
        );
    }
}

#[test]
fn cannot_initialize_unrelated_sites_or_silently_accept_wrong_flags() {
    let site = Site::new(true);
    let source = site.temp.path().join("src.xml");
    fs::write(&source, WXR).unwrap();
    let db = site.db();
    let before = version(&db);
    let args = ["audit-import", "wxr", "src.xml"];
    assert_eq!(run(&site, &args, false), Value::Null);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='wxr_objects'",
            [],
            |r| r.get::<_, i32>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(version(&db), before);
    run(&site, &["import", "src.xml"], true);
    let before = version(&db);
    for opt in ["--source-permalinks", "--apply", "--prefix"] {
        assert_eq!(
            run(&site, &["audit-import", "wxr", "src.xml", opt], false),
            Value::Null
        );
    }
    for text in [
        WXR.replace("canary.example.test", "different.example.test"),
        WXR.replace("<wp:post_id>2", "<wp:post_id>1"),
        String::from("<bad>CanaryInvalid"),
    ] {
        fs::write(&source, text).unwrap();
        assert_eq!(run(&site, &args, false), Value::Null);
    }
    assert_eq!(version(&db), before);
}

#[test]
fn optional_original_check_covers_generated_sizes_and_never_repairs_drift() {
    let site = Site::new(true);
    let root = site.temp.path();
    fs::create_dir(root.join("files")).unwrap();
    let source = root.join("files/frame.png");
    let image = image::DynamicImage::new_rgb8(400, 240);
    image.save(&source).unwrap();
    fs::write(root.join("input.sql"),"INSERT INTO lab_options(option_name,option_value) VALUES ('home','https://canary.example.test');
      INSERT INTO lab_posts(ID,post_type,post_status,post_password,post_name,post_title,post_date_gmt) VALUES (19,'attachment','inherit','','frame','Canary Frame','2026-03-14 10:20:30');
      INSERT INTO lab_postmeta(post_id,meta_key,meta_value) VALUES(19,'_wp_attached_file','frame.png');").unwrap();
    run(
        &site,
        &[
            "import-mysql",
            "input.sql",
            "--prefix",
            "lab_",
            "--uploads",
            "files",
        ],
        true,
    );
    let args = [
        "audit-import",
        "mysql",
        "input.sql",
        "--prefix",
        "lab_",
        "--uploads",
        "files",
        "--strict",
    ];
    let db = site.db();
    let now = version(&db);
    let clean = run(&site, &args, true);
    assert_eq!(clean["checks"]["compare_uploads"], true);
    assert_eq!(clean["checks"]["checked_originals"], 1);
    assert!(clean["checks"]["expected_sizes"].as_u64().unwrap() >= 2);
    assert_eq!(now, version(&db));
    db.execute(
        "UPDATE media_sizes SET bytes=x'01' WHERE attachment=19 AND size='thumbnail'",
        [],
    )
    .unwrap();
    db.execute("UPDATE media SET width=401 WHERE attachment=19", [])
        .unwrap();
    let now = version(&db);
    let drift = run(&site, &args, false);
    assert_eq!(
        drift["checks"]["differences"]["missing_or_changed_sizes"],
        1
    );
    assert_eq!(drift["checks"]["differences"]["changed_originals"], 1);
    assert_eq!(now, version(&db));
    assert_eq!(
        run(&site, &args[..5], true)["checks"]["compare_uploads"],
        false
    );
    fs::write(&source, b"Not an image").unwrap();
    assert_eq!(
        run(&site, &args, false)["checks"]["differences"]["unrecognized_source_files"],
        1
    );
    fs::rename(&source, root.join("files/source-moved.png")).unwrap();
    assert_eq!(
        run(&site, &args, false)["checks"]["differences"]["missing_source_files"],
        1
    );
}

#[test]
fn pending_images_and_unmapped_features_do_not_pass_strict_comparison() {
    let site = Site::new(true);
    let source = site.temp.path().join("src.xml");
    let xml=WXR.replace("</channel>",r#"<item><wp:post_id>44</wp:post_id>
        <wp:status>inherit</wp:status><wp:post_type>attachment</wp:post_type>
        <wp:post_name>photo</wp:post_name><wp:attachment_url>https://canary.example.test/photo.jpg</wp:attachment_url>
        </item></channel>"#).replace("<title>CanaryChild</title>",r#"<title>CanaryChild</title><wp:postmeta>
        <wp:meta_key>_thumbnail_id</wp:meta_key><wp:meta_value>44</wp:meta_value></wp:postmeta>"#);
    fs::write(&source, xml).unwrap();
    run(&site, &["import", "src.xml"], true);
    let result = run(
        &site,
        &["audit-import", "wxr", "src.xml", "--strict"],
        false,
    );
    let d = &result["checks"]["differences"];
    assert_eq!(d["missing_files"], 1);
    assert_eq!(d["featured_image_changes"], 1);
    assert_eq!(d["dates_unverifiable"], 1);
    assert_eq!(d["now_public"], 0);
}
