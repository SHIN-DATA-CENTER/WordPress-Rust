mod common;
use common::{BASE, Site};
use serde_json::Value;
use std::process::Command;
use wordpress_rust::{
    mysql::{self, Options},
    posts,
};

const SOURCE: &str = "https://original.example.test/wiki";
const PRETTY: &str =
    "/%year%/%monthnum%/%day%/%hour%/%minute%/%second%/%category%/%author%/%post_id%/%postname%/";
const PATH: &str = "2025/01/01/03/04/05/library/topics/public-name/1/story/";
fn fixture() -> String {
    format!(
        r#"
INSERT INTO wp_options VALUES (1,'home','{SOURCE}','yes'),(2,'permalink_structure','{PRETTY}','yes'),(3,'show_on_front','page','yes'),(4,'page_on_front','2','yes');
INSERT INTO wp_users(ID,user_login,user_nicename,display_name) VALUES(11,'owner','public-name','Writer');
INSERT INTO wp_terms VALUES(12,'Library','library',0),(23,'Topics','topics',0),(30,'Other','other',0);
INSERT INTO wp_term_taxonomy VALUES(5,12,'category','',0,0),(9,23,'category','',12,1),(2,30,'category','',0,1);
INSERT INTO wp_term_relationships VALUES(1,2,0),(1,9,1);
INSERT INTO wp_posts(ID,post_author,post_type,post_status,post_password,post_parent,post_name,post_date,post_date_gmt,post_title,post_content,post_excerpt,guid) VALUES
(1,11,'post','publish','',0,'story','2025-01-01 03:04:05','2024-12-31 18:04:05','Story','<p><a href="/wiki/guide/leaf/#part">Jump</a></p>','<a href="{SOURCE}/guide/">Parent</a>','{SOURCE}/never-a-link/'),
(2,11,'page','publish','',0,'front','2025-01-01 03:04:05','2024-12-31 18:04:05','Front','<a href="{SOURCE}/{PATH}">Article</a>','',''),
(3,11,'page','publish','',4,'leaf','2025-01-01 03:04:05','2024-12-31 18:04:05','Leaf','<a href="{SOURCE}/{PATH}#hello">A</a> <a href="{SOURCE}/{PATH}?campaign=review">Q</a> <a href="{SOURCE}/front/">H</a> <a href="{SOURCE}/secret/">P</a> <a href="{SOURCE}/later/">D</a> <a href="{SOURCE}/never-a-link/">G</a> <a href="https://other.example.test/wiki/guide/">O</a>','',''),
(4,11,'page','publish','',0,'guide','2025-01-01 03:04:05','2024-12-31 18:04:05','Guide','Guide body','',''),
(5,11,'page','publish','placeholder',0,'secret','2025-01-01 03:04:05','2024-12-31 18:04:05','Private','Protected','',''),
(6,11,'page','draft','',0,'later','2025-01-01 03:04:05','2024-12-31 18:04:05','Draft','Later','','');
"#
    )
}
fn options() -> Options<'static> {
    Options {
        source_permalinks: true,
        ..Default::default()
    }
}

#[tokio::test]
async fn old_clock_category_ancestry_author_slug_and_forward_pages_resolve_after_collisions() {
    let s = Site::new(false);
    let db = s.db();
    let source = fixture();
    let mut opts = options();
    opts.dry_run = true;
    let dry = mysql::import(&db, BASE, &source, &opts).unwrap();
    assert_eq!(
        (
            dry.source_permalinks_indexed,
            dry.source_permalinks_unavailable,
            dry.source_front_pages_skipped
        ),
        (3, 0, 1)
    );
    assert_eq!(dry.content.content_urls_rewritten, 4);
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM wp_posts", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    opts.dry_run = false;
    let result = mysql::import(&db, BASE, &source, &opts).unwrap();
    assert_eq!(result.content.content_urls_rewritten, 4);
    let story = posts::by_slug(&db, "story").unwrap();
    let leaf = posts::by_slug(&db, "leaf").unwrap();
    let guide = posts::by_slug(&db, "guide").unwrap();
    assert_ne!(story.id, 1);
    assert!(
        story
            .content
            .contains(&format!("{BASE}/?page_id={}#part", leaf.id))
    );
    assert!(
        story
            .excerpt
            .contains(&format!("{BASE}/?page_id={}", guide.id))
    );
    assert!(
        leaf.content
            .contains(&format!("{BASE}/?p={}#hello", story.id))
    );
    for unchanged in [
        format!("{SOURCE}/{PATH}?campaign=review"),
        format!("{SOURCE}/front/"),
        format!("{SOURCE}/secret/"),
        format!("{SOURCE}/later/"),
        format!("{SOURCE}/never-a-link/"),
        "https://other.example.test/wiki/guide/".into(),
    ] {
        assert!(leaf.content.contains(&unchanged), "missing {unchanged}");
    }
    let actual = s.visit("/guide/leaf/").await.expect(200).text();
    assert!(actual.contains(&format!("{BASE}/?p={}#hello", story.id)));
    assert!(
        s.visit(&format!("/?p={}", story.id))
            .await
            .expect(200)
            .text()
            .contains("Jump")
    );
    let replay = mysql::import(&db, BASE, &source, &opts).unwrap();
    assert_eq!(replay.content.content_urls_rewritten, 0);
    assert_eq!(posts::by_slug(&db, "leaf").unwrap().content, leaf.content);
}

#[test]
fn no_implicit_opt_in_no_partial_urls_or_fallback_to_a_login_or_gmt_date() {
    let s = Site::new(true);
    let db = s.db();
    let ordinary = mysql::import(&db, BASE, &fixture(), &Options::default()).unwrap();
    assert_eq!(ordinary.source_permalinks_indexed, 0);
    assert_eq!(ordinary.content.content_urls_rewritten, 0);
    assert!(posts::by_slug(&db, "leaf").unwrap().content.contains(PATH));
    for input in [
        fixture().replace("'public-name'", "''"),
        fixture().replace("2025-01-01 03:04:05", ""),
        fixture().replace("'public-name'", "'%2Ffake'"),
    ] {
        let site = Site::new(true);
        let r = mysql::import(&site.db(), BASE, &input, &options()).unwrap();
        assert_eq!(
            (r.source_permalinks_indexed, r.source_permalinks_unavailable),
            (2, 1)
        );
        assert!(
            posts::by_slug(&site.db(), "leaf")
                .unwrap()
                .content
                .contains(PATH)
        );
    }
    let site = Site::new(true);
    for structure in [
        "",
        "/%postname%.php/",
        "/%unsupported%/",
        "/wp-admin/%postname%/",
    ] {
        let input = fixture().replace(PRETTY, structure);
        assert!(mysql::import(&site.db(), BASE, &input, &options()).is_err());
    }
    assert_eq!(
        site.db()
            .query_row("SELECT COUNT(*) FROM wp_posts", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn old_sql_inbound_path_can_be_reviewed_even_when_body_rewrites_were_not_requested() {
    let s = Site::new(false);
    let input = fixture().replace("wp_", "sample_")
        + "\nINSERT INTO sample_postmeta VALUES (500,1,'_wp_old_slug','former-story');\n";
    let file = s.temp.path().join("legacy.sql");
    std::fs::write(&file, &input).unwrap();
    let opts = Options {
        prefix: Some("sample_"),
        ..Default::default()
    };
    mysql::import(&s.db(), BASE, &input, &opts).unwrap();
    let before = posts::by_slug(&s.db(), "leaf").unwrap();
    assert!(before.content.contains(PATH));
    let run = |flags: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
            .env("WP_ORIGIN", BASE)
            .env("WP_DATA_DIR", s.temp.path())
            .env_remove("WP_SITE")
            .args(["import-redirects", "mysql"])
            .arg(&file)
            .args(["--prefix", "sample_", "--source-url", SOURCE])
            .args(flags)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let historic = run(&["--old-slugs", "--dry-run"]);
    let prior = PATH.replace("/story/", "/former-story/");
    assert_eq!(
        historic["paths"][0]["path"],
        prior.trim_end_matches('/'),
        "{historic}"
    );
    run(&[
        "--old-slugs",
        "--apply",
        historic["plan_sha256"].as_str().unwrap(),
    ]);
    assert_eq!(
        s.visit(&format!("/{prior}")).await.expect(301).headers["location"],
        format!("{BASE}/story/")
    );
    let plan = run(&["--dry-run"]);
    assert_eq!(plan["paths"].as_array().unwrap().len(), 1, "{plan}");
    assert_eq!(plan["paths"][0]["path"], PATH.trim_matches('/'));
    assert_eq!(plan["skipped"]["already_served"], 2);
    assert_eq!(plan["skipped"]["nonpublic_or_unsupported"], 2);
    assert_eq!(plan["skipped"]["outside_or_invalid"], 1);
    s.visit(&format!("/{PATH}")).await.expect(404);
    let applied = run(&["--apply", plan["plan_sha256"].as_str().unwrap()]);
    assert_eq!(applied["changed"], 1);
    assert_eq!(
        s.visit(&format!("/{PATH}")).await.expect(301).headers["location"],
        format!("{BASE}/story/")
    );
    assert!(s.visit("/story/").await.expect(200).text().contains("Jump"));
    assert_eq!(
        posts::by_id(&s.db(), before.id).unwrap().content,
        before.content
    );
    // A dump-specific path is scoped beneath the destination site, not
    // additionally prefixed by the source's old /wiki/ subdirectory.
    s.visit(&format!("/wiki/{PATH}")).await.expect(404);
}

#[test]
fn ambiguous_paths_remain_original_and_no_slash_sites_do_not_guess_aliases() {
    let s = Site::new(true);
    let raw = fixture()
        .replace(PRETTY, "/%postname%")
        .replace("'story'", "'guide'")
        .replace("/guide/leaf/#part", "/guide/leaf#part")
        .replace(
            "<p><a href=",
            "<a href=\"/wiki/guide\">Ambiguous</a><p><a href=",
        );
    let r = mysql::import(&s.db(), BASE, &raw, &options()).unwrap();
    assert_eq!(r.content.ambiguous_urls, 1);
    assert_eq!(r.content.content_urls_rewritten, 1);
    let p = posts::by_id(&s.db(), 1).unwrap();
    assert!(p.content.contains("/wiki/guide\"") && p.content.contains("/?page_id=3#part"));
    assert!(p.excerpt.contains("/wiki/guide/"));
}

#[test]
fn local_cli_switch_reports_dry_run_counts_without_changing_any_article() {
    let s = Site::new(true);
    let path = s.temp.path().join("source.sql");
    std::fs::write(&path, fixture()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", s.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .arg("import-mysql")
        .arg(&path)
        .args(["--source-permalinks", "--dry-run"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["source_permalinks_indexed"], 3);
    assert_eq!(report["content"]["content_urls_rewritten"], 4);
    assert!(!String::from_utf8_lossy(&output.stdout).contains("public-name"));
    assert_eq!(
        s.db()
            .query_row("SELECT COUNT(*) FROM wp_posts", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}
