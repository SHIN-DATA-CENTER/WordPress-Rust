mod common;

use common::{BASE, Site};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use wordpress_rust::{mysql, posts, wxr};

const XML: &str = include_str!("fixtures/wordpress-7.2.xml");
const SQL: &str = include_str!("fixtures/wordpress-7.2.sql");
const SOURCE: &str = "https://archive.example.test";
const COVER: &str = "2026/12/cover.png";

fn stage(site: &Site, path: &str) -> PathBuf {
    let file = site.temp.path().join("recover/uploads").join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    image::RgbImage::new(320, 240).save(&file).unwrap();
    file
}
fn run(site: &Site, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", site.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .env_remove("WP_SETUP_KEY")
        .env_remove("WP_LISTEN")
        .arg("reconcile-attachments")
        .arg(site.temp.path().join("recover"))
        .args(args)
        .output()
        .unwrap()
}
fn ok(site: &Site, args: &[&str]) -> Value {
    let output = run(site, args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn failed(site: &Site, args: &[&str]) {
    let output = run(site, args);
    assert!(!output.status.success(), "{:?}", output.stdout);
}
fn count(site: &Site, sql: &str) -> i64 {
    site.db().query_row(sql, [], |r| r.get(0)).unwrap()
}
fn prepare(site: &Site, source: &str) -> String {
    let result = ok(site, &["--prepare", source]);
    let raw = fs::read(site.temp.path().join("recover/manifest.json")).unwrap();
    let sha = hex::encode(Sha256::digest(&raw));
    assert_eq!(result["manifest_sha256"], sha);
    assert_eq!(result["prepared"], true);
    sha
}

#[tokio::test]
async fn cli_recovers_only_mapped_id_and_requires_separate_publication() {
    let site = Site::new(true);
    let db = site.db();
    // Occupy the original ID with another site's import first.
    let previous = XML.replace(SOURCE, "https://other.example.test");
    wxr::import(&db, BASE, &previous, None, false).unwrap();
    wxr::import(&db, BASE, XML, None, false).unwrap();
    let id = count(
        &site,
        "SELECT local_id FROM wxr_objects WHERE source='https://archive.example.test' AND kind='post' AND external_id='8'",
    );
    assert_ne!(id, 8);
    let original = posts::by_id(&db, id).unwrap();
    stage(&site, COVER);
    let sha = prepare(&site, SOURCE);
    failed(&site, &["--prepare", SOURCE]);
    let dry = ok(&site, &["--dry-run"]);
    assert_eq!(dry["would_recover"], 1);
    assert_eq!(dry["recovered_private"], 0);
    assert_eq!(dry["manifest_sha256"], sha);
    assert_eq!(ok(&site, &[])["dry_run"], true);
    assert_eq!(count(&site, "SELECT count(*) FROM media"), 0);
    assert_eq!(count(&site, "SELECT count(*) FROM media_sizes"), 0);
    assert_eq!(posts::by_id(&db, id).unwrap().version, original.version);
    let result = ok(&site, &["--apply", &sha]);
    assert_eq!(result["recovered_private"], 1);
    assert_eq!(result["published"], 0);
    assert_eq!(
        count(&site, "SELECT count(*) FROM media WHERE attachment=8"),
        0
    );
    let after = posts::by_id(&db, id).unwrap();
    assert_eq!(after.status, "private");
    assert_eq!(after.parent, original.parent);
    assert_eq!(after.modified, original.modified);
    assert_eq!(after.version, original.version + 1);
    assert_eq!(posts::by_id(&db, after.parent).unwrap().featured, 0);
    let repeat = ok(&site, &["--apply", &sha]);
    assert_eq!(repeat["already_recovered"], 1);
    assert_eq!(repeat["recovered_private"], 0);
    assert_eq!(posts::by_id(&db, id).unwrap().version, after.version);
    let (name, alt): (String, String) = db
        .query_row(
            "SELECT filename,alt_text FROM media WHERE attachment=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(alt, "Blue sky");
    let thumb: String = db
        .query_row(
            "SELECT filename FROM media_sizes WHERE attachment=? AND size='thumbnail'",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    site.visit(&format!("/wp-json/wp/v2/media/{id}"))
        .await
        .expect(404);
    for file in [&name, &thumb] {
        site.visit(&format!("/wp-content/uploads/{file}"))
            .await
            .expect(404);
    }
    let exported = wxr::export_bundle(&db, BASE, &site.temp.path().join("bundle")).unwrap();
    assert_eq!(exported.files, 0);
    // Only an explicit separate authenticated decision changes public access.
    let admin = site.admin().await;
    site.api(
        &admin,
        "POST",
        &format!("media/{id}"),
        json!({"status":"inherit","version": after.version}),
    )
    .await
    .expect(200);
    site.visit(&format!("/wp-content/uploads/{name}"))
        .await
        .expect(200);
    failed(&site, &["--apply", &sha]);
    assert_eq!(posts::by_id(&db, id).unwrap().status, "inherit");
}

#[test]
fn sql_private_and_password_protected_retain_quarantine() {
    let site = Site::new(true);
    let db = site.db();
    let sql = SQL.replace(
        "'Cover','inherit','','cover'",
        "'Cover','inherit','fixture-password','cover'",
    );
    assert_ne!(sql, SQL);
    let report = mysql::import(
        &db,
        BASE,
        &sql,
        &mysql::Options {
            prefix: Some("lab_"),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(report.content.protected_made_private, 2);
    let old = posts::by_id(&db, 4).unwrap();
    stage(&site, "2026/11/cover.png");
    let sha = prepare(&site, "https://old.example.test/");
    let result = ok(&site, &["--apply", &sha]);
    assert_eq!(result["recovered_private"], 1);
    assert_eq!(posts::by_id(&db, 6).unwrap().status, "private");
    assert_eq!(posts::by_id(&db, 6).unwrap().parent, 4);
    let new = posts::by_id(&db, 4).unwrap();
    assert_eq!(old.content, new.content);
    assert_eq!(old.featured, new.featured);
    assert_eq!(
        count(
            &site,
            "SELECT count(*) FROM wp_postmeta WHERE meta_key='_wpr_pending_attachment'"
        ),
        0
    );
    // Replaying an old batch cannot silently replace changed stored media.
    db.execute(
        "UPDATE media SET bytes=? WHERE attachment=6",
        [vec![1_u8, 2, 3]],
    )
    .unwrap();
    failed(&site, &["--apply", &sha]);
    assert_eq!(
        count(&site, "SELECT length(bytes) FROM media WHERE attachment=6"),
        3
    );
}

#[test]
fn changed_staging_mapping_and_duplicate_metadata_are_atomic_failures() {
    let site = Site::new(true);
    let db = site.db();
    wxr::import(&db, BASE, XML, None, false).unwrap();
    let path = stage(&site, COVER);
    failed(&site, &["--prepare", "https://different.example.test"]);
    let sha = prepare(&site, SOURCE);
    failed(&site, &["--apply"]);
    failed(&site, &["--apply", "wrong-digest"]);
    failed(&site, &["--dry-run", "--apply", &sha]);
    let index = site.temp.path().join("recover/manifest.json");
    let bytes = fs::read(&index).unwrap();
    let mut modified: Value = serde_json::from_slice(&bytes).unwrap();
    modified["files"][0]["local_id"] = json!(7);
    let changed = serde_json::to_vec(&modified).unwrap();
    fs::write(&index, &changed).unwrap();
    failed(&site, &["--apply", &sha]);
    failed(&site, &["--apply", &hex::encode(Sha256::digest(&changed))]);
    fs::write(&index, bytes).unwrap();
    let original = fs::read(&path).unwrap();
    image::RgbImage::new(5, 5).save(&path).unwrap();
    failed(&site, &["--apply", &sha]);
    fs::write(&path, &original).unwrap();
    let extra = stage(&site, "2026/12/extra.png");
    failed(&site, &["--apply", &sha]);
    fs::remove_file(extra).unwrap();
    db.execute(
        "INSERT INTO wxr_objects VALUES('https://other.example.test','post','82',8)",
        [],
    )
    .unwrap();
    failed(&site, &["--apply", &sha]);
    db.execute(
        "DELETE FROM wxr_objects WHERE source='https://other.example.test'",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(8,'_wp_attached_file',?)",
        [COVER],
    )
    .unwrap();
    failed(&site, &["--apply", &sha]);
    assert_eq!(count(&site, "SELECT count(*) FROM media"), 0);
    assert_eq!(
        count(
            &site,
            "SELECT count(*) FROM wp_postmeta WHERE meta_key='_wpr_pending_attachment'"
        ),
        1
    );
}

#[test]
fn later_decode_failure_rolls_back_the_entire_batch() {
    let site = Site::new(true);
    let db = site.db();
    let xml = XML.replace(
        "</channel>",
        r#"
        <item><title>Second</title><wp:post_id>89</wp:post_id>
        <wp:post_type>attachment</wp:post_type><wp:status>private</wp:status>
        <wp:postmeta><wp:meta_key>_wp_attached_file</wp:meta_key>
        <wp:meta_value>2026/12/second.png</wp:meta_value></wp:postmeta></item></channel>"#,
    );
    let report = wxr::import(&db, BASE, &xml, None, false).unwrap();
    assert_eq!(report.pending_attachments, 2);
    stage(&site, COVER);
    let second = stage(&site, "2026/12/second.png");
    // A correctly identified signature but not a decodable original.
    fs::write(second, b"\x89PNG\r\n\x1a\n").unwrap();
    let sha = prepare(&site, SOURCE);
    failed(&site, &["--dry-run"]);
    failed(&site, &["--apply", &sha]);
    assert_eq!(count(&site, "SELECT count(*) FROM media"), 0);
    assert_eq!(count(&site, "SELECT count(*) FROM media_sizes"), 0);
    assert_eq!(
        count(
            &site,
            "SELECT count(*) FROM wp_postmeta WHERE meta_key='_wpr_pending_attachment'"
        ),
        2
    );
    assert_eq!(
        count(
            &site,
            "SELECT count(*) FROM wp_posts WHERE post_type='attachment' AND post_mime_type='' AND post_status='private'"
        ),
        2
    );
}

#[tokio::test]
async fn later_imports_and_stale_featured_ids_keep_private_media_out_of_public_markup() {
    let site = Site::new(true);
    let db = site.db();
    wxr::import(&db, BASE, XML, None, false).unwrap();
    stage(&site, COVER);
    let sha = prepare(&site, SOURCE);
    ok(&site, &["--apply", &sha]);
    let update = r#"<rss xmlns:wp="http://wordpress.org/export/1.2/"><channel>
        <wp:wxr_version>1.2</wp:wxr_version>
        <wp:base_blog_url>https://archive.example.test</wp:base_blog_url>
        <item><title>Later addition</title><wp:post_id>91</wp:post_id>
        <wp:post_type>post</wp:post_type><wp:status>publish</wp:status>
        <wp:postmeta><wp:meta_key>_thumbnail_id</wp:meta_key>
        <wp:meta_value>8</wp:meta_value></wp:postmeta></item></channel></rss>"#;
    let report = wxr::import(&db, BASE, update, None, false).unwrap();
    assert_eq!(report.missing_featured_images, 1);
    assert_eq!(posts::by_id(&db, 91).unwrap().featured, 0);
    // Even a legacy association must not render the private filename or alt text.
    db.execute("UPDATE wp_posts SET featured_media=8 WHERE ID=91", [])
        .unwrap();
    let filename: String = db
        .query_row("SELECT filename FROM media WHERE attachment=8", [], |row| {
            row.get(0)
        })
        .unwrap();
    let listing = site.visit("/").await.expect(200).text();
    assert!(listing.contains("Later addition"));
    assert!(!listing.contains("Blue sky"));
    assert!(!listing.contains(&filename));
}

#[cfg(unix)]
#[test]
fn refuses_linked_originals_without_creating_a_manifest() {
    let site = Site::new(true);
    wxr::import(&site.db(), BASE, XML, None, false).unwrap();
    let path = site.temp.path().join("recover/uploads").join(COVER);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let source = site.temp.path().join("local.png");
    image::RgbImage::new(2, 2).save(&source).unwrap();
    std::os::unix::fs::symlink(source, path).unwrap();
    failed(&site, &["--prepare", SOURCE]);
    assert!(!site.temp.path().join("recover/manifest.json").exists());
}
