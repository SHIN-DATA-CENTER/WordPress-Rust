use rusqlite::Connection;
use tempfile::TempDir;
use wordpress_rust::{data::Data, db, posts, terms, wxr};
const XML: &str = include_str!("fixtures/wordpress-7.2.xml");
const BASE: &str = "http://127.0.0.1:8787";
fn site(dir: &TempDir, empty: bool) -> Connection {
    let p = dir.path().join("main.sqlite");
    let mut d = Data::default();
    d.set("title", "New site");
    d.set("email", "test@example.test");
    d.set("user", "admin");
    d.set("empty", empty);
    db::install(&p, BASE, &d, &wordpress_rust::auth::random()).unwrap();
    db::open(&p, false).unwrap()
}
fn count(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}
#[test]
fn upstream_reference_and_synthetic_roundtrip() {
    let php = include_str!("../wp-admin/includes/export.php");
    assert!(php.contains("define( 'WXR_VERSION', '1.2' )"));
    for key in [
        "post_id",
        "author_login",
        "post_date_gmt",
        "comment_parent",
        "category_nicename",
        "attachment_url",
        "postmeta",
        "termmeta",
        "commentmeta",
    ] {
        assert!(php.contains(&format!("<wp:{key}>")));
        assert!(XML.contains(&format!("<wp:{key}>")));
    }
    let a = tempfile::tempdir().unwrap();
    let db = site(&a, true);
    let uploads = a.path().join("uploads");
    std::fs::create_dir_all(uploads.join("2026/12")).unwrap();
    image::RgbImage::new(320, 240)
        .save(uploads.join("2026/12/cover.png"))
        .unwrap();
    let dry = wxr::import(&db, BASE, XML, Some(&uploads), true).unwrap();
    assert_eq!(dry.created, 6);
    assert_eq!(dry.images_created, 1);
    assert_eq!(count(&db, "SELECT count(*) FROM wp_posts"), 0);
    assert_eq!(count(&db, "SELECT count(*) FROM wp_users"), 1);
    let result = wxr::import(&db, BASE, XML, Some(&uploads), false).unwrap();
    assert_eq!(result.authors_disabled, 1);
    assert_eq!(result.comments_created, 2);
    assert_eq!(result.images_created, 1);
    assert_eq!(result.protected_made_private, 1);
    assert_eq!(result.unsupported_types_private, 1);
    assert_eq!(result.missing_parents, 0);
    assert_eq!(result.missing_featured_images, 0);
    let p = posts::get(&db, "post", 1).unwrap();
    assert_eq!(p.slug, "日本語");
    assert_eq!(p.title, "日本語 & English");
    assert_eq!(p.date, "2026-12-01 04:00:00");
    assert!(p.content.contains("<!-- wp:paragraph -->"));
    assert!(
        p.content
            .contains("127.0.0.1:8787/wp-content/uploads/cover-")
    );
    assert!(p.sticky);
    assert_eq!(p.featured, 8);
    assert_ne!(p.author, 1);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM wp_users WHERE role='administrator'"
        ),
        1
    );
    assert_eq!(posts::get(&db, "page", 5).unwrap().parent, 6);
    assert_eq!(posts::get(&db, "post", 7).unwrap().status, "private");
    assert_eq!(posts::get(&db, "product", 9).unwrap().status, "private");
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM wp_comments WHERE comment_parent<>0 AND comment_approved='hold'"
        ),
        1
    );
    let field = terms::by_slug(&db, "category", "field").unwrap().unwrap();
    assert_eq!(
        terms::get(&db, "category", field).unwrap().parent,
        terms::by_slug(&db, "category", "all").unwrap().unwrap()
    );
    assert_eq!(
        terms::relationships(&db, 1, "category").unwrap(),
        vec![field]
    );
    assert_eq!(terms::relationships(&db, 1, "post_tag").unwrap().len(), 1);
    assert_eq!(count(&db, "SELECT count(*) FROM media_sizes"), 2);
    let twice = wxr::import(&db, BASE, XML, Some(&uploads), false).unwrap();
    assert_eq!(twice.created, 0);
    assert_eq!(twice.skipped_existing, 6);
    assert_eq!(twice.authors_disabled, 0);
    let exported = wxr::export(&db, BASE).unwrap();
    roxmltree::Document::parse(&exported).unwrap();
    assert!(exported.contains("flag") && exported.contains("colour") && exported.contains("a:1:"));
    assert!(!exported.contains("synthetic-only") && !exported.contains("argon2"));
    let b = tempfile::tempdir().unwrap();
    let fresh = site(&b, true);
    let reimport = wxr::import(&fresh, BASE, &exported, None, false).unwrap();
    assert_eq!(reimport.created, 6);
    assert_eq!(reimport.pending_attachments, 1);
    let copy = posts::get(&fresh, "post", 1).unwrap();
    assert_eq!(copy.content, p.content);
    assert_eq!(copy.guid, p.guid);
    assert_eq!(copy.excerpt, p.excerpt);
}
#[test]
fn failure_rolls_back_and_collisions_never_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let db = site(&dir, false);
    let broken = XML.replace(
        "<wp:post_parent>6</wp:post_parent>",
        "<wp:post_parent>5</wp:post_parent>",
    );
    assert!(wxr::import(&db, BASE, &broken, None, false).is_err());
    assert_eq!(count(&db, "SELECT count(*) FROM wp_posts"), 2);
    assert_eq!(count(&db, "SELECT count(*) FROM wp_comments"), 0);
    let report = wxr::import(&db, BASE, XML, None, false).unwrap();
    assert_eq!(report.pending_attachments, 1);
    assert_eq!(report.missing_featured_images, 1);
    assert_eq!(posts::get(&db, "post", 1).unwrap().slug, "hello-world");
    let p = posts::by_slug(&db, "日本語").unwrap();
    assert_ne!(p.id, 1);
    assert_eq!(posts::get(&db, "attachment", 8).unwrap().parent, p.id);
    assert_eq!(count(&db, "SELECT count(*) FROM wp_posts"), 8);
}
