mod common;
use common::{BASE, Client, Site};
use rusqlite::Connection;
use serde_json::{Value, json};
use wordpress_rust::{db, mysql, wxr};

const ID: &str = "f3cdf9e9-9c55-471f-98c5-582b74278be8";
const SOURCE: &str = r##"<!-- wp:paragraph --><p>Text<sup data-fn="f3cdf9e9-9c55-471f-98c5-582b74278be8" class="fn"><a href="#f3cdf9e9-9c55-471f-98c5-582b74278be8" id="f3cdf9e9-9c55-471f-98c5-582b74278be8-link">1</a></sup></p><!-- /wp:paragraph --><!-- wp:footnotes /-->"##;
fn note(text: &str) -> String {
    json!([{"id":ID,"content":text}]).to_string()
}
async fn get(s: &Site, a: &Client, path: &str) -> Value {
    s.api(a, "GET", path, Value::Null).await.expect(200).json()
}
async fn put(s: &Site, a: &Client, path: &str, data: Value, expected: u16) -> Value {
    s.api(a, "POST", path, data).await.expect(expected).json()
}
#[tokio::test]
async fn the_stored_pair_round_trips_but_only_safe_data_is_published() {
    let s = Site::new(false);
    let a = s.admin().await;
    let raw = note("<em>Source</em> [gallery] <script>ignored()</script>");
    let source = format!(
        r#"<p id="random-name"><a id="example">example</a></p>{SOURCE}<!-- wp:footnotes /-->"#
    );
    let result = put(
        &s,
        &a,
        "posts/1",
        json!({"content":source,"meta":{"footnotes":raw}}),
        200,
    )
    .await;
    assert_eq!(result["meta"]["footnotes"], raw);
    assert_eq!(result["content"]["raw"], source);
    let html = s.visit("/hello-world/").await.expect(200).text();
    for expected in [
        format!(r#"data-fn="{ID}""#),
        format!(r#"id="{ID}-link""#),
        format!(r##"href="#{ID}""##),
        format!(r#"<li id="{ID}">"#),
        format!(r##"href="#{ID}-link""##),
        "Jump to footnote reference 1".into(),
        "<em>Source</em> [gallery]".into(),
    ] {
        assert!(html.contains(&expected), "missing {expected}");
    }
    assert_eq!(html.matches("<ol class=\"wp-block-footnotes\"").count(), 1);
    assert!(
        !html.contains("ignored()")
            && !html.contains("id=\"example\"")
            && !html.contains("random-name")
    );
    let public = get(&s, &Client::default(), "posts/1").await;
    let shown = public["meta"]["footnotes"].as_str().unwrap();
    assert!(!shown.contains("ignored()") && shown.contains("Source"));
    let xml = wxr::export(&s.db(), BASE).unwrap();
    let d = Site::new(true);
    wxr::import(&d.db(), BASE, &xml, None, false).unwrap();
    let moved = d.visit("/hello-world/").await.expect(200).text();
    assert!(
        moved.contains("<em>Source</em>") && moved.contains(&format!(r##"href="#{ID}-link""##))
    );
    put(
        &s,
        &a,
        "posts/1",
        json!({"content":"Ordinary text mentioning wp:footnotes."}),
        200,
    )
    .await;
    assert!(
        get(&s, &Client::default(), "posts/1").await["meta"]
            .get("footnotes")
            .is_none()
    );
    assert_eq!(
        get(&s, &a, "posts/1?context=edit").await["meta"]["footnotes"],
        raw
    );
    let db = s.db();
    db.execute("UPDATE wp_posts SET post_content=? WHERE ID=1", [SOURCE])
        .unwrap();
    db.execute(
        "INSERT INTO post_passwords(post_id,password_hash) VALUES(1,'placeholder')",
        [],
    )
    .unwrap();
    assert!(
        !s.visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("Source")
    );
    let public = get(&s, &Client::default(), "posts/1").await;
    assert!(public["meta"].get("footnotes").is_none());
    assert!(
        !public["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("Source")
    );
}

#[tokio::test]
async fn note_only_revisions_autosave_and_restore_keep_text_and_metadata_together() {
    let s = Site::new(true);
    let a = s.admin().await;
    let original = note("First");
    let updated = note("Second");
    let draft = note("Draft");
    let item = put(
        &s,
        &a,
        "posts",
        json!({"title":"Read","status":"publish","content":SOURCE,"meta":{"footnotes":original}}),
        201,
    )
    .await;
    let first = put(
        &s,
        &a,
        "posts/1",
        json!({"version":item["version"],"meta":{"footnotes":updated}}),
        200,
    )
    .await;
    let version = &first["version"];
    let revisions = get(&s, &a, "posts/1/revisions").await;
    assert_eq!(revisions.as_array().unwrap().len(), 1);
    assert_eq!(revisions[0]["meta"]["footnotes"], original);
    let copy = put(
        &s,
        &a,
        "posts/1/autosaves",
        json!({"version":version,"meta":{"footnotes":draft}}),
        201,
    )
    .await;
    assert_eq!(copy["meta"]["footnotes"], draft);
    assert_eq!(
        get(&s, &a, "posts/1?context=edit").await["meta"]["footnotes"],
        updated
    );
    let path = format!("posts/1/revisions/{}/restore", revisions[0]["id"]);
    put(&s, &a, &path, json!({"version":item["version"]}), 409).await;
    let restored = put(&s, &a, &path, json!({"version":version}), 200).await;
    assert_eq!(restored["meta"]["footnotes"], original);
    let cleared = put(&s, &a, "posts/1", json!({"meta":{"footnotes":null}}), 200).await;
    assert!(cleared["meta"].get("footnotes").is_none());
    put(&s, &a, "posts/1", json!({"meta":{"footnotes":draft}}), 200).await;
    let empty = &get(&s, &a, "posts/1/revisions").await[0];
    assert_eq!(empty["meta"]["footnotes"], "[]");
    let restored = put(
        &s,
        &a,
        &format!("posts/1/revisions/{}/restore", empty["id"]),
        json!({}),
        200,
    )
    .await;
    assert!(restored["meta"].get("footnotes").is_none());
}

#[tokio::test]
async fn invalid_or_ambiguous_notes_are_not_reinterpreted_or_overwritten() {
    let s = Site::new(false);
    let a = s.admin().await;
    for bad in [
        json!({}),
        json!("invalid"),
        json!(json!([{"id":"other","content":"not a uuid"}]).to_string()),
        json!(json!([{"id":ID,"content":"one"},{"id":ID,"content":"two"}]).to_string()),
        json!(note(&"x".repeat(65536))),
    ] {
        put(
            &s,
            &a,
            "posts/1",
            json!({"title":"not committed","meta":{"footnotes":bad}}),
            400,
        )
        .await;
        put(
            &s,
            &a,
            "posts/1/autosaves",
            json!({"meta":{"footnotes":bad}}),
            400,
        )
        .await;
    }
    let db = s.db();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM revisions", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        get(&s, &a, "posts/1?context=edit").await["title"]["raw"],
        "Hello world!"
    );
    db.execute("UPDATE wp_posts SET post_content=? WHERE ID=1", [SOURCE])
        .unwrap();
    for body in ["ambiguous 1", "ambiguous 2"] {
        db.execute(
            "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(1,'footnotes',?)",
            [note(body)],
        )
        .unwrap();
    }
    put(
        &s,
        &a,
        "posts/1",
        json!({"meta":{"footnotes":note("overwrite")}}),
        409,
    )
    .await;
    assert!(
        !s.visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("ambiguous")
    );
    assert_eq!(
        get(&s, &a, "posts/1?context=edit").await["wpr_footnotes_unavailable"],
        true
    );
    assert!(
        get(&s, &Client::default(), "posts/1")
            .await
            .get("wpr_footnotes_unavailable")
            .is_none()
    );
    let db_count: i64 = db
        .query_row(
            "SELECT count(*) FROM wp_postmeta WHERE meta_key='footnotes'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(db_count, 2);
}

#[tokio::test]
async fn mysql_migrates_revision_meta_by_source_revision_not_by_parent() {
    let s = Site::new(true);
    let sql = format!(
        "{}\nINSERT INTO lab_postmeta VALUES (80,4,'footnotes','{}'),(81,5,'footnotes','{}');",
        include_str!("fixtures/wordpress-7.2.sql"),
        note("Current"),
        note("Older revision")
    );
    let options = mysql::Options {
        prefix: Some("lab_"),
        ..Default::default()
    };
    let report = mysql::import(&s.db(), BASE, &sql, &options).unwrap();
    assert_eq!(report.revisions, 1);
    let a = s.admin().await;
    assert_eq!(
        get(&s, &a, "posts/4?context=edit").await["meta"]["footnotes"],
        note("Current")
    );
    let old = get(&s, &a, "posts/4/revisions").await;
    assert_eq!(old[0]["meta"]["footnotes"], note("Older revision"));
    assert_eq!(
        mysql::import(&s.db(), BASE, &sql, &options)
            .unwrap()
            .skipped_existing_revisions,
        1
    );
}

#[test]
fn schema_three_upgrade_adds_revision_snapshots_only_after_a_verified_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v3.sqlite");
    let backup = dir.path().join("before-v4.sqlite");
    let old = Connection::open(&path).unwrap();
    for sql in [
        include_str!("../src/schema.sql"),
        include_str!("../src/migrations/002-post-access.sql"),
        include_str!("../src/migrations/003-page-paths.sql"),
    ] {
        old.execute_batch(sql).unwrap();
    }
    old.execute_batch("CREATE INDEX existing_slug_index ON wp_posts(post_name);")
        .unwrap();
    drop(old);
    assert!(db::open(&path, false).is_err());
    db::upgrade(&path, &backup).unwrap();
    let saved = Connection::open(&backup).unwrap();
    let current = db::open(&path, false).unwrap();
    let version = |db: &Connection| {
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!((version(&saved), version(&current)), (3, 4));
    assert!(saved.prepare("SELECT footnotes FROM revisions").is_err());
    assert!(current.prepare("SELECT footnotes FROM revisions").is_ok());
    assert!(
        current
            .prepare("SELECT 1 FROM sqlite_schema WHERE name='existing_slug_index'")
            .unwrap()
            .exists([])
            .unwrap()
    );
}

#[tokio::test]
async fn private_field_names_stay_private_even_when_the_extension_is_inactive() {
    let s = Site::new(false);
    let db = s.db();
    let manifest = json!({"api_version":1,"id":"legacy","name":"Private notes","version":"1",
        "fields":{"post":{"footnotes":{"label":"Staff notes","type":"string","public":false}}}});
    wordpress_rust::extensions::install(&db, &serde_json::to_vec(&manifest).unwrap()).unwrap();
    db.execute(
        "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(1,'footnotes',?)",
        [note("Private office memo")],
    )
    .unwrap();
    db.execute("UPDATE wp_posts SET post_content=? WHERE ID=1", [SOURCE])
        .unwrap();
    for action in ["activate", "deactivate"] {
        wordpress_rust::extensions::command(&db, &[action.to_owned(), "legacy".to_owned()])
            .unwrap();
        let html = s.visit("/hello-world/").await.expect(200).text();
        assert!(!html.contains("Private office memo") && !html.contains("wp-block-footnotes"));
        let post = get(&s, &Client::default(), "posts/1").await;
        assert!(post["meta"].get("footnotes").is_none());
    }
}

#[tokio::test]
async fn old_history_has_unknown_note_state_and_does_not_wipe_known_notes() {
    let s = Site::new(false);
    let a = s.admin().await;
    let db = s.db();
    db.execute(
        "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(1,'footnotes',?)",
        [note("Preserve me")],
    )
    .unwrap();
    db.execute("INSERT INTO revisions(post_id,author,title,content,excerpt,autosave) VALUES(1,1,'Old title',?,'',0)",[SOURCE]).unwrap();
    let old = get(&s, &a, "posts/1/revisions/1").await;
    assert!(old.get("meta").is_none());
    let restored = put(&s, &a, "posts/1/revisions/1/restore", json!({}), 200).await;
    assert_eq!(restored["meta"]["footnotes"], note("Preserve me"));
    assert!(
        s.visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("Preserve me")
    );
}

#[tokio::test]
async fn private_preview_applies_unsaved_notes_without_any_database_write() {
    let s = Site::new(true);
    let a = s.admin().await;
    let db = s.db();
    let route = "/wp-admin/post-preview.php";
    let data = json!({"post_type":"post","id":0,"version":0,"title":"Transient","content":SOURCE,"footnotes":note("Local change")});
    let version = || {
        db.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    let html = s
        .request(
            &a,
            "POST",
            route,
            &[("content-type", "application/json")],
            serde_json::to_vec(&data).unwrap(),
        )
        .await
        .expect(200)
        .text();
    assert!(html.contains("Local change") && html.contains("wp-block-footnotes"));
    assert_eq!(version(), before);
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM wp_postmeta", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    let mut invalid = data;
    invalid["footnotes"] = json!("broken");
    s.request(
        &a,
        "POST",
        route,
        &[("content-type", "application/json")],
        serde_json::to_vec(&invalid).unwrap(),
    )
    .await
    .expect(400);
}
