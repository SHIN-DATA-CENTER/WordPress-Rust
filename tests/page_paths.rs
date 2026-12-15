//! Scope slugs to page parents, including import-compatible IDs and live moves.
mod common;
use common::{BASE, Client, Site};
use rusqlite::Connection;
use serde_json::{Value, json};
use wordpress_rust::db;

async fn page(site: &Site, admin: &Client, parent: i64, slug: &str, text: &str) -> Value {
    site.api(
        admin,
        "POST",
        "pages",
        json!({"parent":parent,"title":text,"content":text,
        "slug":slug,"status":"publish"}),
    )
    .await
    .expect(201)
    .json()
}

#[tokio::test]
async fn paths_are_resolved_by_lineage_and_never_pick_an_arbitrary_cousin() {
    let reference = include_str!("../wp-includes/post.php");
    assert!(
        reference.contains("post_type IN ( %s, 'attachment' ) AND ID != %d AND post_parent = %d")
    );
    let site = Site::new(true);
    let admin = site.admin().await;
    page(&site, &admin, 0, "map", "Guide").await;
    page(&site, &admin, 0, "atlas", "Atlas").await;
    let a = page(&site, &admin, 1, "north", "first-child-body").await;
    let b = page(&site, &admin, 2, "north", "second-child-body").await;
    let other = page(&site, &admin, 1, "north", "sibling-body").await;
    assert_eq!(a["link"], format!("{BASE}/map/north/"));
    assert_eq!(b["link"], format!("{BASE}/atlas/north/"));
    assert_eq!(other["link"], format!("{BASE}/map/north-2/"));
    for (url, body) in [
        ("/map/north/", "first-child-body"),
        ("/atlas/north/", "second-child-body"),
        ("/?pagename=atlas%2Fnorth", "second-child-body"),
        ("/?pagename=map/north-2", "sibling-body"),
    ] {
        assert!(
            site.visit(url).await.expect(200).text().contains(body),
            "{url}"
        );
    }
    for url in [
        "/north/",
        "/?name=north",
        "/?pagename=north",
        "/?pagename=typo/north",
        "/typo/north/",
    ] {
        site.visit(url).await.expect(404);
    }
    let root = page(&site, &admin, 0, "north", "official-root-body").await;
    assert_eq!(root["slug"], "north");
    assert!(
        site.visit("/north/")
            .await
            .expect(200)
            .text()
            .contains("official-root-body")
    );
    let nested = page(&site, &admin, 3, "north", "deeper-child-body").await;
    assert_eq!(nested["link"], format!("{BASE}/map/north/north/"));
    let rest = site
        .visit("/wp-json/wp/v2/pages?slug=north&parent=2")
        .await
        .expect(200)
        .json();
    assert_eq!(rest.as_array().unwrap().len(), 1);
    assert_eq!(rest[0]["id"], b["id"]);
    let moved = site
        .api(&admin, "POST", "pages/3", json!({"parent":2}))
        .await
        .expect(200)
        .json();
    assert_eq!(moved["link"], format!("{BASE}/atlas/north-2/"));
    for (old, new) in [
        ("/map/north/", "/atlas/north-2/"),
        ("/map/north/north/", "/atlas/north-2/north/"),
    ] {
        let response = site.visit(old).await;
        assert_eq!(
            response.expect(301).headers["location"],
            format!("{BASE}{new}")
        );
        site.visit(new).await.expect(200);
    }
    // Reusing an old URL wins over a stale redirect.
    let replacement = page(&site, &admin, 1, "north", "replacement-body").await;
    assert_eq!(replacement["slug"], "north");
    assert!(
        site.visit("/map/north/")
            .await
            .expect(200)
            .text()
            .contains("replacement-body")
    );
    site.api(&admin, "POST", "pages/2", json!({"parent":7}))
        .await
        .expect(400);
}

#[tokio::test]
async fn deletion_promotes_descendants_without_overwriting_existing_paths() {
    let site = Site::new(true);
    let admin = site.admin().await;
    page(&site, &admin, 0, "north", "existing-root-body").await;
    page(&site, &admin, 0, "atlas", "parent-body").await;
    page(&site, &admin, 2, "north", "new-root-body").await;
    page(&site, &admin, 3, "route", "route-body").await;
    page(&site, &admin, 2, "atlas", "same-as-parent-body").await;
    site.api(&admin, "DELETE", "pages/2?force=true", Value::Null)
        .await
        .expect(200);
    for (old, new, body) in [
        ("/atlas/north/", "/north-2/", "new-root-body"),
        ("/atlas/north/route/", "/north-2/route/", "route-body"),
        ("/atlas/atlas/", "/atlas/", "same-as-parent-body"),
    ] {
        let response = site.visit(old).await;
        assert_eq!(
            response.expect(301).headers["location"],
            format!("{BASE}{new}")
        );
        assert!(site.visit(new).await.expect(200).text().contains(body));
    }
    assert!(
        site.visit("/north/")
            .await
            .expect(200)
            .text()
            .contains("existing-root-body")
    );
    site.api(
        &admin,
        "POST",
        "pages/3",
        json!({"version":1,"title":"stale parent"}),
    )
    .await
    .expect(409);
    site.api(&admin, "POST", "pages/3", json!({"status":"private"}))
        .await
        .expect(200);
    let child = site
        .visit("/wp-json/wp/v2/pages/4")
        .await
        .expect(200)
        .json();
    assert_eq!(child["link"], format!("{BASE}/?page_id=4"));
    site.visit("/north-2/route/").await.expect(404);
    assert!(
        site.visit("/?page_id=4")
            .await
            .expect(200)
            .text()
            .contains("route-body")
    );
}

fn version(db: &Connection) -> i64 {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

#[test]
fn migration_keeps_foreign_keys_passwords_and_deleted_id_high_watermark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite");
    let backup = dir.path().join("before.sqlite");
    let old = Connection::open(&path).unwrap();
    old.execute_batch(include_str!("../src/schema.sql"))
        .unwrap();
    old.execute_batch(include_str!("../src/migrations/002-post-access.sql"))
        .unwrap();
    old.execute_batch(
        "INSERT INTO wp_users(ID,user_login,user_pass,user_nicename,user_email,display_name,role)
           VALUES(1,'test','disabled','test','test@example.test','Test','subscriber');
        INSERT INTO wp_posts(ID,post_type,post_author,post_name,post_parent)
            VALUES (7,'page',1,'first',0),(8,'page',1,'second',7),(900,'post',1,'removed',0);
        INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(8,'note','preserved');
        INSERT INTO post_passwords(post_id,password_hash) VALUES(8,'protected');
        INSERT INTO post_grants(token_hash,post_id,expires) VALUES('pending',8,9999999999);
        INSERT INTO revisions(post_id,author,title,content,excerpt,autosave)
            VALUES(8,1,'revision','preserved','',0);
        DELETE FROM wp_posts WHERE ID=900;",
    )
    .unwrap();
    assert_eq!(version(&old), 2);
    drop(old);
    assert!(db::open(&path, false).is_err());
    db::upgrade(&path, &backup).unwrap();
    let saved = Connection::open(&backup).unwrap();
    let live = db::open(&path, false).unwrap();
    assert_eq!((version(&saved), version(&live)), (2, 4));
    for db in [&saved, &live] {
        for (table, expected) in [
            ("wp_posts", 2),
            ("wp_postmeta", 1),
            ("post_passwords", 1),
            ("post_grants", 1),
            ("revisions", 1),
        ] {
            assert_eq!(
                db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                expected
            );
        }
        assert!(
            !db.prepare("PRAGMA foreign_key_check")
                .unwrap()
                .exists([])
                .unwrap()
        );
    }
    let insert = "INSERT INTO wp_posts(post_type,post_author,post_name) VALUES('page',1,'second')";
    assert!(saved.execute(insert, []).is_err());
    live.execute(insert, []).unwrap();
    assert_eq!(live.last_insert_rowid(), 901);
    assert!(live.execute(insert, []).is_err());
    live.execute("DELETE FROM wp_posts WHERE ID=8", []).unwrap();
    assert_eq!(
        live.query_row("SELECT count(*) FROM post_grants", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        saved
            .query_row("SELECT count(*) FROM post_grants", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn custom_posts_schema_is_rejected_without_dropping_extra_indexes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("custom.sqlite");
    let backup = dir.path().join("before.sqlite");
    let custom = Connection::open(&path).unwrap();
    custom
        .execute_batch(include_str!("../src/schema.sql"))
        .unwrap();
    custom
        .execute_batch("CREATE INDEX custom_by_title ON wp_posts(post_title);")
        .unwrap();
    assert!(db::upgrade(&path, &backup).is_err());
    assert_eq!(version(&custom), 1);
    assert!(
        custom
            .prepare("SELECT 1 FROM sqlite_schema WHERE name='custom_by_title'")
            .unwrap()
            .exists([])
            .unwrap()
    );
    assert!(!backup.exists());
}
