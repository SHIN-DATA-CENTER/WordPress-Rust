#[path = "import_audit/attachments.rs"]
mod attachments;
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
    assert!(
        !out.to_lowercase().contains("canary") && !err.to_lowercase().contains("canary"),
        "unexpected data for {args:?}"
    );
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
fn revisions_rewrite_reviewable_links_and_audit_covers_settings_without_replacing_edits() {
    let site = Site::new(true);
    let sql = r#"INSERT INTO lab_options(option_name,option_value) VALUES
        ('home','https://canary.example.test'),('timezone_string','Asia/Tokyo'),('blogname','Canary site'),('WPLANG','ja'),
        ('page_on_front','13'),('show_on_front','page'),('wp_page_for_privacy_policy','13'),('posts_per_page','24');
      INSERT INTO lab_users(ID,user_login,user_email) VALUES(9,'history-writer','writer@example.test'),(7,'byline-old','old@example.test');
      INSERT INTO lab_posts(ID,post_author,post_type,post_status,post_password,post_name,post_title,post_content,post_excerpt,post_date_gmt,post_modified,post_parent) VALUES
        (13,9,'page','publish','','entry','Canary entry','Current content','Current excerpt','2026-01-13 10:02:01','2026-01-14 13:00:00',0),
        (18,7,'revision','inherit','','13-revision-v1','Canary v1','<a href="https://canary.example.test/?page_id=13">Archive</a>','<a href="https://canary.example.test/?page_id=13">Excerpt</a>','2026-01-12 13:00:00','2026-01-13 15:04:01',13),
        (19,9,'revision','inherit','','13-autosave-v1','Canary v2','Working copy before migration','','2026-01-13 06:03:02','',13);
      INSERT INTO lab_postmeta(post_id,meta_key,meta_value) VALUES(18,'footnotes','[]');
    "#;
    fs::write(site.temp.path().join("source.sql"), sql).unwrap();
    let args = ["import-mysql", "source.sql", "--prefix", "lab_"];
    let importing = [
        "import-mysql",
        "source.sql",
        "--prefix",
        "lab_",
        "--settings",
    ];
    let checking = [
        "audit-import",
        "mysql",
        "source.sql",
        "--prefix",
        "lab_",
        "--settings",
        "--strict",
    ];
    let imported = run(&site, &importing, true);
    assert_eq!(imported["revisions"], 2);
    let db = site.db();
    let version_after = version(&db);
    let audit = run(&site, &checking, true);
    let details = &audit["checks"]["sql_history"];
    assert_eq!(details["source_revisions"], 2);
    assert_eq!(details["checked_revisions"], 2);
    assert_eq!(details["rewritten_revision_texts"], 2);
    assert_eq!(details["checked_options"], 7);
    assert_eq!(details["check_settings"], true);
    assert_eq!(version(&db), version_after);
    let (body, summary, stamp, notes, autosave): (String, String, String, Option<String>, bool) =
        db.query_row(
            "SELECT content,excerpt,date,footnotes,autosave FROM revisions ORDER BY id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(body, format!("<a href=\"{BASE}/?page_id=13\">Archive</a>"));
    assert_eq!(
        summary,
        format!("<a href=\"{BASE}/?page_id=13\">Excerpt</a>")
    );
    assert_eq!(stamp, "2026-01-13 06:04:01");
    assert_eq!(notes.as_deref(), Some("[]"));
    assert!(!autosave);
    assert_eq!(run(&site, &args, true)["skipped_existing_revisions"], 2);
    assert_eq!(run(&site, &checking, true), audit);
    db.execute(
        "UPDATE wp_options SET option_value='changed' WHERE option_name='blogname'",
        [],
    )
    .unwrap();
    assert_eq!(
        run(&site, &checking, false)["checks"]["differences"]["option_changes"],
        1
    );
    let without = run(&site, &checking[..5], true);
    assert_eq!(without["needs_review"], false);
    assert_eq!(without["checks"]["sql_history"]["checked_options"], 0);
    db.execute_batch("UPDATE revisions SET date='2020-01-01 00:00:00',title='changed',author=1,footnotes=NULL,autosave=1 WHERE id=(SELECT min(id) FROM revisions);
       DELETE FROM revisions WHERE id=(SELECT max(id) FROM revisions);
       UPDATE wp_posts SET post_modified='2020-01-01 00:00:00' WHERE ID=13;").unwrap();
    let before = version(&db);
    let drift = run(&site, &checking, false);
    let d = &drift["checks"]["differences"];
    for name in [
        "revision_author_changes",
        "revision_time_changes",
        "revision_note_changes",
        "revision_text_changes",
        "revision_became_autosave",
        "missing_revisions",
        "modification_changes",
        "option_changes",
    ] {
        assert_eq!(d[name], 1, "{name}");
    }
    assert_eq!(version(&db), before);
}

#[test]
fn reply_identity_type_and_time_are_checked_without_ever_reporting_saved_values() {
    let site = Site::new(true);
    let xml=WXR.replace("<wp:comment_id>9</wp:comment_id>","<wp:comment_id>9</wp:comment_id><wp:comment_user_id>7</wp:comment_user_id><wp:comment_type>comment</wp:comment_type><wp:comment_author>CanaryUser</wp:comment_author><wp:comment_author_email>canary@example.test</wp:comment_author_email><wp:comment_date_gmt>2025-03-23 12:11:00</wp:comment_date_gmt>");
    fs::write(site.temp.path().join("history.xml"), xml).unwrap();
    run(&site, &["import", "history.xml"], true);
    let db = site.db();
    let args = ["audit-import", "wxr", "history.xml", "--strict"];
    let result = run(&site, &args, true);
    assert_eq!(result["checks"]["reply_dates_omitted"], 1);
    assert_eq!(result["checks"]["modification_dates_omitted"], 2);
    assert!(
        run(
            &site,
            &["audit-import", "wxr", "history.xml", "--settings"],
            false
        )
        .is_null()
    );
    db.execute("UPDATE wp_comments SET user_id=NULL,comment_author_email='different@example.test',comment_date='2024-01-01 00:00:00',comment_type='pingback' WHERE comment_author='CanaryUser'",[]).unwrap();
    let before = version(&db);
    let changed = run(&site, &args, false);
    for key in [
        "reply_identity_changes",
        "reply_time_changes",
        "reply_type_changes",
    ] {
        assert_eq!(changed["checks"]["differences"][key], 1, "{key}");
    }
    assert_eq!(version(&db), before);
}

#[test]
fn mysql_projected_theme_logo_is_reviewed_opt_in_order_independent_and_audited() {
    use serde_json::json;
    use wordpress_rust::db;
    let input = r#"INSERT INTO wp_options(option_value,option_name) VALUES ('https://canary.example.test','home'),
      ('a:2:{s:11:"custom_logo";s:2:"12";s:7:"private";s:6:"Canary";}','theme_mods_current'),
      ('a:1:{s:11:"custom_logo";i:99;}','theme_mods_other'),
      ('current','stylesheet');
    INSERT INTO wp_posts(ID,post_type,post_status,post_password,post_name,post_title,post_date_gmt) VALUES(12,'attachment','inherit','','logo','Canary logo','2026-03-14 10:20:30');
    INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(12,'_wp_attached_file','logo.png');"#;
    let site = Site::new(true);
    let folder = site.temp.path();
    let db = site.db();
    fs::create_dir(folder.join("img")).unwrap();
    image::DynamicImage::new_rgb8(100, 37)
        .save(folder.join("img/logo.png"))
        .unwrap();
    fs::write(folder.join("logo.sql"), input).unwrap();
    let plain = run(
        &site,
        &["import-mysql", "logo.sql", "--uploads", "img", "--dry-run"],
        true,
    );
    assert!(plain.get("site_logo_source").is_none());
    let import = [
        "import-mysql",
        "logo.sql",
        "--uploads",
        "img",
        "--settings",
        "--dry-run",
    ];
    let report = run(&site, &import, true);
    assert_eq!(report["site_logo_source"], "theme_mods");
    assert!(
        report["applied_settings"]
            .as_array()
            .unwrap()
            .contains(&json!("site_logo"))
    );
    assert_eq!(db::opt(&db, "site_logo", "0").unwrap(), "0");
    assert_eq!(
        db.query_row("SELECT count(*) FROM wp_posts", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let missing = run(
        &site,
        &["import-mysql", "logo.sql", "--settings", "--dry-run"],
        true,
    );
    assert!(
        missing["unsupported_settings"]
            .as_array()
            .unwrap()
            .contains(&json!("site_logo"))
    );
    let explicit = format!(
        "{input} INSERT INTO wp_options(option_name,option_value) VALUES ('site_logo','0');"
    );
    fs::write(folder.join("logo.sql"), explicit).unwrap();
    let report = run(&site, &import, true);
    assert!(report.get("site_logo_source").is_none());
    fs::write(
        folder.join("logo.sql"),
        input.replace(r#"s:2:"12";"#, "b:1;"),
    )
    .unwrap();
    let ambiguous = run(&site, &import, true);
    assert!(
        ambiguous["unsupported_settings"]
            .as_array()
            .unwrap()
            .contains(&json!("site_logo"))
    );
    fs::write(folder.join("logo.sql"), input).unwrap();
    run(&site, &import[..5], true);
    assert_eq!(db::opt(&db, "site_logo", "0").unwrap(), "12");
    assert_ne!(db::opt(&db, "stylesheet", "paper").unwrap(), "current");
    assert_eq!(db.query_row("SELECT count(*) FROM wp_options WHERE option_name LIKE 'theme_mods_%' OR option_value LIKE '%Canary%'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    let args = [
        "audit-import",
        "mysql",
        "logo.sql",
        "--uploads",
        "img",
        "--settings",
        "--strict",
    ];
    let verified = run(&site, &args, true);
    assert_eq!(verified["checks"]["sql_history"]["checked_options"], 1);
    db::set(&db, "site_logo", "0").unwrap();
    let drift = run(&site, &args, false);
    assert_eq!(drift["checks"]["differences"]["option_changes"], 1);
    assert_eq!(db::opt(&db, "site_logo", "0").unwrap(), "0");
}

#[test]
fn active_site_icon_sizes_are_checked_as_expected_outputs_not_regenerated() {
    let site = Site::new(true);
    let root = site.temp.path();
    fs::create_dir(root.join("img")).unwrap();
    image::DynamicImage::new_rgb8(512, 512)
        .save(root.join("img/icon.png"))
        .unwrap();
    fs::write(root.join("icon.sql"),"INSERT INTO wp_options(option_name,option_value) VALUES ('home','https://canary.example.test'),('site_icon','12'),('site_logo','12');
    INSERT INTO wp_posts(ID,post_type,post_status,post_password,post_name,post_title,post_date_gmt) VALUES(12,'attachment','inherit','','icon','Canary icon','2026-03-14 10:20:30');
    INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(12,'_wp_attached_file','icon.png');").unwrap();
    run(
        &site,
        &["import-mysql", "icon.sql", "--uploads", "img", "--settings"],
        true,
    );
    let args = [
        "audit-import",
        "mysql",
        "icon.sql",
        "--uploads",
        "img",
        "--settings",
        "--strict",
    ];
    let db = site.db();
    let before = version(&db);
    let clean = run(&site, &args, true);
    assert_eq!(clean["checks"]["sql_history"]["checked_options"], 2);
    assert_eq!(clean["checks"]["differences"]["extra_sizes"], 0);
    assert!(clean["checks"]["expected_sizes"].as_u64().unwrap() >= 4);
    assert_eq!(version(&db), before);
    assert_eq!(
        db.execute("DELETE FROM media_sizes WHERE size='site_icon-180'", [])
            .unwrap(),
        1
    );
    let before = version(&db);
    let drift = run(&site, &args, false);
    assert_eq!(drift["checks"]["differences"]["unsupported_options"], 1);
    assert_eq!(
        drift["checks"]["differences"]["missing_or_changed_sizes"],
        1
    );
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

#[test]
fn audits_author_identities_unused_terms_hierarchies_and_ordered_assignment_changes() {
    let site = Site::new(false);
    let xml=WXR.replace("<item>\n<title>CanaryParent",r#"
    <wp:author><wp:author_id>28</wp:author_id><wp:author_login>CanaryEditor</wp:author_login><wp:author_display_name>Canary editor</wp:author_display_name><wp:author_email>Canary@example.test</wp:author_email></wp:author>
    <wp:category><wp:term_id>20</wp:term_id><wp:category_nicename>canary-parent</wp:category_nicename><wp:cat_name>Parent</wp:cat_name></wp:category>
    <wp:category><wp:term_id>24</wp:term_id><wp:category_nicename>canary-child</wp:category_nicename><wp:category_parent>canary-parent</wp:category_parent><wp:cat_name>Child</wp:cat_name><wp:category_description>Unused</wp:category_description>
    <wp:termmeta><wp:meta_key>rating</wp:meta_key><wp:meta_value>Canary one</wp:meta_value></wp:termmeta>
    <wp:termmeta><wp:meta_key>rating</wp:meta_key><wp:meta_value>Canary two</wp:meta_value></wp:termmeta>
    <wp:termmeta><wp:meta_key>_edit_lock</wp:meta_key><wp:meta_value>Canary ignored</wp:meta_value></wp:termmeta>
    </wp:category>
    <wp:tag><wp:term_id>27</wp:term_id><wp:tag_slug>canary-term</wp:tag_slug><wp:tag_name>Canary tag</wp:tag_name></wp:tag>
    <wp:term><wp:term_taxonomy>series</wp:term_taxonomy><wp:term_slug>canary-series</wp:term_slug><wp:term_name>Series</wp:term_name></wp:term>
    <item>
<title>CanaryParent"#);
    let source = site.temp.path().join("catalog.xml");
    fs::write(&source, &xml).unwrap();
    run(&site, &["import", "catalog.xml"], true);
    let db = site.db();
    let args = ["audit-import", "wxr", "catalog.xml", "--strict"];
    let report = run(&site, &args, true);
    let counts = &report["checks"]["catalog"];
    assert_eq!(counts["source_authors"], 2);
    assert_eq!(counts["implicit_authors"], 1);
    assert_eq!(counts["checked_authors"], 3);
    assert_eq!(counts["source_terms"], 4);
    assert_eq!(counts["checked_terms"], 4);
    assert_eq!(counts["terms_without_ids"], 1);
    assert_eq!(counts["source_assignments"], 1);
    db.execute_batch("
    UPDATE wp_users SET display_name='changed',user_email='test@example.invalid' WHERE ID=(SELECT local_id FROM wxr_objects WHERE kind='author' AND external_id='CanaryEditor');
    UPDATE wp_term_taxonomy SET description='changed',parent=0 WHERE term_id=(SELECT term_id FROM wp_terms WHERE slug='canary-child');
    DELETE FROM wp_termmeta WHERE meta_key='rating' AND meta_value='Canary two';
    UPDATE wp_terms SET slug='changed-tag' WHERE slug='canary-term';
    DELETE FROM wxr_objects WHERE kind='term' AND external_id='20';
    INSERT INTO wp_term_relationships(object_id,term_taxonomy_id,term_order)
      SELECT p.ID,x.term_taxonomy_id,0 FROM wp_posts p JOIN wp_term_taxonomy x ON x.taxonomy='series' WHERE p.post_name='parent';
    ").unwrap();
    let before = version(&db);
    let changed = run(&site, &args, false);
    let diff = &changed["checks"]["differences"];
    for (key, n) in [
        ("author_profile_changes", 1),
        ("author_placeholder_changes", 1),
        ("missing_terms", 1),
        ("term_identifier_changes", 1),
        ("term_definition_changes", 1),
        ("term_parent_changes", 1),
        ("term_metadata_changes", 1),
        ("missing_term_links", 1),
        ("extra_term_links", 2),
    ] {
        assert_eq!(diff[key], n, "{key}: {diff}");
    }
    assert_eq!(version(&db), before);
    for bad in [
        xml.replace("<wp:author_id>28", "<wp:author_id>7"),
        xml.replace("<wp:term_id>24", "<wp:term_id>20"),
        xml.replace(
            "<wp:term_name>Series",
            "<wp:term_name>First</wp:term_name><wp:term_name>Series",
        ),
    ] {
        fs::write(&source, bad).unwrap();
        assert!(run(&site, &args, false).is_null());
    }
}

#[test]
fn sql_assignments_follow_relative_term_order_and_expose_export_side_omissions() {
    let site = Site::new(false);
    let data = r#"INSERT INTO wp_options(option_name,option_value) VALUES('home','https://canary.example.test'),('permalink_structure','/%postname%/');
        INSERT INTO wp_terms VALUES (2,'West','west',0),(4,'East','east',0),(9,'Quote','post-format-quote',0);
        INSERT INTO wp_term_taxonomy VALUES(7,2,'category','',0,1),(8,4,'category','',0,1),(27,9,'post_format','',0,1);
        INSERT INTO wp_term_relationships VALUES(19,7,40),(19,27,11),(19,8,2);
        INSERT INTO wp_posts(ID,post_type,post_status,post_password,post_name,post_title,post_date_gmt,post_date) VALUES
        (19,'post','publish','','reporting','Canary post','2025-12-10 11:20:21','2025-12-10 11:20:21');"#;
    let file = site.temp.path().join("source.sql");
    fs::write(&file, data).unwrap();
    let import = ["import-mysql", "source.sql", "--source-permalinks"];
    run(&site, &import, true);
    let args = [
        "audit-import",
        "mysql",
        "source.sql",
        "--source-permalinks",
        "--public-paths",
        "--strict",
    ];
    let report = run(&site, &args, true);
    assert_eq!(report["checks"]["catalog"]["source_assignments"], 3);
    assert_eq!(report["checks"]["public_paths"]["direct"], 1);
    let db = site.db();
    let slugs=db.prepare("SELECT t.slug FROM wp_term_relationships r JOIN wp_term_taxonomy x USING(term_taxonomy_id)
        JOIN wp_terms t USING(term_id) WHERE r.object_id=19 AND x.taxonomy='category' ORDER BY r.term_order").unwrap()
        .query_map([],|row|row.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(slugs, ["east", "west"]);
    assert!(
        run(
            &site,
            &["audit-import", "mysql", "source.sql", "--public-paths"],
            false
        )
        .is_null()
    );
    run(&site, &import, true);
    assert_eq!(run(&site, &args, true), report);
    db.execute_batch(
        "UPDATE wp_posts SET post_format='standard' WHERE ID=19;
        UPDATE wp_term_relationships SET term_order=9 WHERE object_id=19 AND term_order=1;",
    )
    .unwrap();
    let changed = run(&site, &args, false);
    assert_eq!(changed["checks"]["differences"]["post_format_changes"], 1);
    assert_eq!(changed["checks"]["differences"]["term_order_changes"], 1);
    let input=format!("{data}
        INSERT INTO wp_terms VALUES(52,'Canary','unused',0);
        INSERT INTO wp_termmeta(term_id,meta_key,meta_value) VALUES(61,'private','Canary metadata');
        INSERT INTO wp_commentmeta(comment_id,meta_key,meta_value) VALUES(62,'private','Canary comment');")
        .replace("'category','',0,1),(8","'category','',72,1),(8")
        .replace("ID,post_type","ID,post_author,post_type").replace("(19,'post'","(19,98,'post'");
    fs::write(&file, input).unwrap();
    let orphan = run(&site, &args, false);
    for name in [
        "unpaired_termmeta",
        "unpaired_commentmeta",
        "unclassified_terms",
        "orphan_term_parents",
        "unresolved_sql_authors",
    ] {
        assert_eq!(orphan["mysql"][name], 1, "{name}: {orphan}");
    }
    assert_eq!(orphan["checks"]["differences"]["unpaired_sql_rows"], 5);
}

fn gzip(data: &[u8]) -> Vec<u8> {
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;
    let mut encoder = GzEncoder::new(vec![], Compression::fast());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}
#[test]
fn compressed_dumps_offline_cli_match_plain_text_and_never_create_an_extracted_file() {
    let site = Site::new(false);
    let dir = site.temp.path();
    let data = sql(12)
        .replace("canary.example.test", "synthetic.example.test")
        .replace(
            "('timezone_string','Asia/Tokyo')",
            "('timezone_string','Asia/Tokyo'),('permalink_structure','/%postname%/')",
        );
    fs::write(dir.join("backup.SQL.GZ"), gzip(data.as_bytes())).unwrap();
    fs::write(dir.join("copy.sql"), &data).unwrap();
    // Redirect and discussion plans explicitly include the source origin.
    // Reserve "canary" in this fixture for private data, not public URLs.
    let xml = WXR.replace("canary.example.test", "news.example.test");
    fs::write(dir.join("news.xml.gz"), gzip(xml.as_bytes())).unwrap();
    fs::write(dir.join("original.xml"), xml.as_bytes()).unwrap();
    for (format, compressed, plain) in [
        ("mysql", "backup.SQL.GZ", "copy.sql"),
        ("wxr", "news.xml.gz", "original.xml"),
    ] {
        let run_diagnostic = |command: &str, path: &str, dry: bool| {
            let mut args = vec![command, format, path];
            if format == "mysql" {
                args.extend(["--prefix", "lab_"]);
            }
            if dry {
                args.push("--dry-run");
            }
            if command == "audit-import" {
                args.push("--strict");
            }
            run(&site, &args, true)
        };
        assert_eq!(
            run_diagnostic("plugin-inventory", compressed, false),
            run_diagnostic("plugin-inventory", plain, false)
        );
        if format == "mysql" {
            run(
                &site,
                &["import-mysql", compressed, "--prefix", "lab_", "--dry-run"],
                true,
            );
            run(
                &site,
                &["import-mysql", compressed, "--prefix", "lab_"],
                true,
            );
        } else {
            run(&site, &["import", compressed, "--dry-run"], true);
            run(&site, &["import", compressed], true);
        }
        let before = version(&site.db());
        for cmd in ["audit-import", "import-redirects", "import-comments"] {
            let witness = run_diagnostic(cmd, plain, cmd != "audit-import");
            let zip = run_diagnostic(cmd, compressed, cmd != "audit-import");
            assert_eq!(witness, zip, "{cmd}/{format}");
        }
        assert_eq!(before, version(&site.db()));
    }
    let sidebar =
        "INSERT INTO wp_options (option_name,option_value) VALUES ('sidebars_widgets','a:0:{}');";
    fs::write(dir.join("sidebar.sql.gz"), gzip(sidebar.as_bytes())).unwrap();
    fs::write(dir.join("sidebar-copy.sql"), sidebar).unwrap();
    let widget_report = |file: &str| {
        run(
            &site,
            &["import-widgets", file, "--author", "1", "--dry-run"],
            true,
        )
    };
    assert_eq!(
        widget_report("sidebar.sql.gz"),
        widget_report("sidebar-copy.sql")
    );
    for path in ["backup.SQL", "news.xml", "sidebar.sql"] {
        assert!(!dir.join(path).exists())
    }
}
#[test]
fn failed_gzip_read_precedes_any_import_or_publication() {
    let site = Site::new(true);
    let file = site.temp.path().join("copy.sql.gz");
    let encoded = gzip(sql(8).as_bytes());
    for data in [
        &encoded[..encoded.len() - 2],
        b"not gzip".as_slice(),
        &[encoded.clone(), encoded.clone()].concat(),
    ] {
        fs::write(&file, data).unwrap();
        run(
            &site,
            &["import-mysql", "copy.sql.gz", "--prefix", "lab_"],
            false,
        );
        assert_eq!(
            site.db()
                .query_row("SELECT count(*) FROM wp_posts", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}
