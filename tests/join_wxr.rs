//! Explicit parts, not directory traversal or ordered imports with dangling IDs.
mod common;

use common::{BASE, Site};
use flate2::{Compression, write::GzEncoder};
use serde_json::Value;
use std::{fs, io::Write, path::Path, process::Command};

const AUTHOR: &str = r#"<wp:author><wp:author_id>3</wp:author_id><wp:author_login>PrivateByline</wp:author_login><wp:author_email>private@example.test</wp:author_email></wp:author>"#;
const CATEGORY: &str = r#"<wp:category><wp:term_id>53</wp:term_id><wp:category_nicename>reports</wp:category_nicename><wp:cat_name>Reports</wp:cat_name></wp:category>"#;
const CHILD: &str = r#"<item><title>Notes</title><link>https://origin.example.test/series/notes/</link><wp:post_id>2</wp:post_id>
<wp:post_parent>1</wp:post_parent><wp:post_name>notes</wp:post_name><wp:post_type>page</wp:post_type><wp:status>publish</wp:status>
<wp:post_date_gmt>2025-03-24 09:02:01</wp:post_date_gmt><dc:creator>PrivateByline</dc:creator>
<content:encoded><![CDATA[<p>雨と山 &amp; 海</p><a href="https://origin.example.test/series/">Series</a>]]></content:encoded>
<wp:comment><wp:comment_id>99</wp:comment_id><wp:comment_approved>1</wp:comment_approved><wp:comment_date_gmt>2025-03-24 10:03:00</wp:comment_date_gmt><wp:comment_content>PrivateReply</wp:comment_content></wp:comment></item>"#;
const PARENT: &str = r#"<item><title>Series</title><link>https://origin.example.test/series/</link><wp:post_id>1</wp:post_id>
<wp:post_name>series</wp:post_name><wp:post_type>page</wp:post_type><wp:status>publish</wp:status>
<wp:post_date_gmt>2025-03-23 08:01:02</wp:post_date_gmt><dc:creator>PrivateByline</dc:creator></item>"#;

fn part(extra: &str, item: &str, day: u32) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:wp="http://wordpress.org/export/1.2/" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/"><channel>
<title>PrivateSite</title><pubDate>{day} Dec 2026</pubDate>
<wp:wxr_version>1.2</wp:wxr_version>
<wp:base_blog_url>https://origin.example.test</wp:base_blog_url>
{AUTHOR}{extra}{item}</channel></rss>"#
    )
}
fn command(folder: &Path, args: &[&str], success: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .current_dir(folder)
        .args(args)
        .env("WP_DATA_DIR", folder)
        .env("WP_ORIGIN", BASE)
        .env("WP_LISTEN", "127.0.0.1:8787")
        .env_remove("WP_SITE")
        .env_remove("WP_SETUP_KEY")
        .output()
        .unwrap();
    let out = String::from_utf8(result.stdout).unwrap();
    let err = String::from_utf8(result.stderr).unwrap();
    for check in [
        "PrivateByline",
        "PrivateSite",
        "PrivateReply",
        "private@example.test",
        "雨と山",
        "origin.example.test",
    ] {
        assert!(
            !out.contains(check) && !err.contains(check),
            "unexpected WXR value"
        );
    }
    assert_eq!(result.status.success(), success, "{args:?} {err} {out}");
    if !success {
        assert!(out.trim().is_empty());
        return Value::Null;
    }
    serde_json::from_str(&out).unwrap()
}

#[tokio::test]
async fn offline_join_reconciles_forward_page_links_collisions_comments_and_repeated_catalogs() {
    let site = Site::new(false);
    let p = site.temp.path();
    let child = part(CATEGORY, CHILD, 1);
    let parent = part("", PARENT, 2);
    fs::write(p.join("child.xml"), &child).unwrap();
    let mut zip = GzEncoder::new(Vec::new(), Compression::fast());
    zip.write_all(parent.as_bytes()).unwrap();
    fs::write(p.join("parent.xml.gz"), zip.finish().unwrap()).unwrap();
    let args = ["join-wxr", "all.xml", "child.xml", "parent.xml.gz"];
    let report = command(p, &args, true);
    assert_eq!(report["dry_run"], true);
    for (key, num) in [
        ("items", 2),
        ("authors", 1),
        ("comments", 1),
        ("terms", 1),
        ("duplicate_catalog_entries", 1),
    ] {
        assert_eq!(report[key], num, "{key}");
    }
    assert!(!p.join("all.xml").exists());
    let proof = report["plan_sha256"].as_str().unwrap();
    let apply = [&args[..], &["--apply", proof]].concat();
    let written = command(p, &apply, true);
    assert_eq!(written["dry_run"], false);
    assert_eq!(report["sha256"], written["sha256"]);
    let body = fs::read_to_string(p.join("all.xml")).unwrap();
    assert_eq!(body.matches(AUTHOR).count(), 1);
    assert_eq!(body.matches(CATEGORY).count(), 1);
    assert!(body.contains(CHILD) && body.contains(PARENT));
    assert_eq!(fs::read_to_string(p.join("child.xml")).unwrap(), child);
    assert!(!p.join("parent.xml").exists());
    command(p, &apply, false);
    assert_eq!(fs::read_to_string(p.join("all.xml")).unwrap(), body);
    let preview = command(p, &["import", "all.xml", "--dry-run"], true);
    assert_eq!(preview["created"], 2);
    assert_eq!(preview["missing_parents"], 0);
    let imported = command(p, &["import", "all.xml"], true);
    assert_eq!(imported["created"], 2);
    assert_eq!(imported["content_urls_rewritten"], 1);
    assert_eq!(imported["comments_created"], 1);
    let rendered = site.visit("/series/notes/").await.expect(200).text();
    assert!(
        rendered.contains("雨と山") && !rendered.contains("https://origin.example.test/series/")
    );
    let audit = command(p, &["audit-import", "wxr", "all.xml", "--strict"], true);
    assert_eq!(audit["needs_review"], false);
    let rerun = command(p, &["import", "all.xml"], true);
    assert_eq!(rerun["created"], 0);
    assert_eq!(rerun["skipped_existing"], 2);
    assert_eq!(rerun["comments_created"], 0);
}

#[test]
fn file_order_output_path_and_all_decoded_input_bytes_are_covered_by_the_review() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join("one"), part(CATEGORY, CHILD, 1)).unwrap();
    fs::write(p.join("two"), part(CATEGORY, PARENT, 2)).unwrap();
    let review = command(p, &["join-wxr", "a.xml", "one", "two", "--dry-run"], true);
    assert_eq!(review["duplicate_catalog_entries"], 2);
    let proof = review["plan_sha256"].as_str().unwrap();
    for [out, a, b] in [["a.xml", "two", "one"], ["b.xml", "one", "two"]] {
        command(p, &["join-wxr", out, a, b, "--apply", proof], false);
        assert!(!p.join(out).exists());
    }
    fs::write(p.join("two"), part(CATEGORY, PARENT, 4)).unwrap();
    command(
        p,
        &["join-wxr", "a.xml", "one", "two", "--apply", proof],
        false,
    );
    assert!(!p.join("a.xml").exists());
    assert!(!p.join("main.sqlite").exists());
}
#[test]
fn ambiguous_sources_duplicate_ids_catalog_changes_and_unrecognized_args_leave_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join("one"), part(CATEGORY, CHILD, 1)).unwrap();
    let normal = part(CATEGORY, PARENT, 2);
    for bad in [
        normal.replace("origin.example.test", "elsewhere.example.test"),
        normal.replace("PrivateByline", "OtherByline"),
        normal.replace("author_id>3", "author_id>4"),
        normal.replace(">Reports<", ">Other reports<"),
        normal.replace("term_id>53", "term_id>54"),
        normal
            .replace("term_id>53", "term_id>54")
            .replace(">reports<", ">%72eports<"),
        normal.replace("post_id>1", "post_id>2"),
        normal.replace("wp:post_id>1", "wp:post_id>0"),
        normal.replace(
            "</item>",
            "<wp:comment><wp:comment_id>99</wp:comment_id></wp:comment></item>",
        ),
        normal.replace("</item>", "<wp:post_id>8</wp:post_id></item>"),
        normal.replace("<channel>", "<channel><wp:wxr_version>1.2</wp:wxr_version>"),
        normal.replace("<channel>", "<channel><?example probe?>"),
        normal.replace("<rss ", "<!DOCTYPE rss><rss "),
        normal.replace("<rss ", "<rss xmlns:extra=\"urn:extra\" "),
        normal.replace("</rss>", "<channel/></rss>"),
        normal.replace("version=\"2.0\"", "version=\"1.0\""),
        normal.replace("PrivateSite", "Moved"),
    ] {
        fs::write(p.join("two"), bad).unwrap();
        command(p, &["join-wxr", "joined.xml", "one", "two"], false);
        assert!(!p.join("joined.xml").exists());
    }
    fs::write(p.join("two"), normal).unwrap();
    for args in [
        vec!["join-wxr", "joined.xml", "one"],
        vec!["join-wxr", "joined.xml", "one", "one"],
        vec!["join-wxr", "joined.txt", "one", "two"],
        vec!["join-wxr", "joined.xml", "one", "two", "--other"],
        vec![
            "join-wxr",
            "joined.xml",
            "one",
            "two",
            "--dry-run",
            "--apply",
            "hash",
        ],
    ] {
        command(p, &args, false);
    }
    assert!(!p.join("joined.xml").exists());
    assert!(!p.join("main.sqlite").exists());
}
#[cfg(unix)]
#[test]
fn refuses_symlinked_input_and_output_parents() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join("one"), part(CATEGORY, CHILD, 1)).unwrap();
    fs::write(p.join("two"), part("", PARENT, 2)).unwrap();
    symlink(p.join("one"), p.join("alias")).unwrap();
    symlink(p, p.join("alias-dir")).unwrap();
    command(p, &["join-wxr", "joined.xml", "alias", "two"], false);
    command(
        p,
        &["join-wxr", "alias-dir/joined.xml", "one", "two"],
        false,
    );
    assert!(!p.join("joined.xml").exists());
}
