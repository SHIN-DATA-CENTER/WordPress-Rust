mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn field(s: &str) -> String {
    format!("s:{}:\"{s}\";", s.len())
}
fn map(items: &[(&str, String)]) -> String {
    let mut out = format!("a:{}:{{", items.len());
    for (key, value) in items {
        out.push_str(&field(key));
        out.push_str(value);
    }
    out.push('}');
    out
}
fn instances(field_data: &[(&str, String)]) -> String {
    format!(r#"a:2:{{i:2;{}s:12:"_multiwidget";i:1;}}"#, map(field_data))
}
fn list(items: &[&str]) -> String {
    let mut data = format!("a:{}:{{", items.len());
    for (i, text) in items.iter().enumerate() {
        data.push_str(&format!("i:{i};{}", field(text)));
    }
    data.push('}');
    data
}
fn dump(prefix: &str, items: &[(&str, String)]) -> String {
    // Actual SQL quoting is separate from the byte lengths inside an option.
    let mut sql = String::new();
    for (i, (name, value)) in items.iter().enumerate() {
        let escaped = value.replace('\\', "\\\\").replace('\'', "''");
        if i % 2 == 0 {
            sql.push_str(&format!("INSERT INTO {prefix}options (option_name,option_value) VALUES ('{name}','{escaped}');\n"));
        } else {
            sql.push_str(&format!("INSERT INTO {prefix}options (option_value,option_name) VALUES ('{escaped}','{name}');\n"));
        }
    }
    sql
}
fn source() -> String {
    let areas = map(&[
        (
            "sidebar-1",
            list(&[
                "recent-posts-2",
                "categories-2",
                "archives-2",
                "search-2",
                "calendar-2",
                "text-2",
            ]),
        ),
        (
            "footer-1",
            list(&["recent-comments-2", "tag_cloud-2", "pages-2", "block-2"]),
        ),
        ("wp_inactive_widgets", list(&["rss-2"])),
        ("array_version", "i:3;".into()),
    ]);
    dump(
        "news_",
        &[
            ("sidebars_widgets", areas),
            (
                "widget_recent-posts",
                instances(&[
                    ("title", field("最新記事")),
                    ("number", "i:2;".into()),
                    ("show_date", "b:1;".into()),
                ]),
            ),
            (
                "widget_categories",
                instances(&[
                    ("count", "b:1;".into()),
                    ("dropdown", "i:1;".into()),
                    ("hierarchical", "i:1;".into()),
                ]),
            ),
            ("widget_archives", instances(&[("count", field("1"))])),
            (
                "widget_search",
                instances(&[("title", field("Find stories"))]),
            ),
            ("widget_calendar", instances(&[])),
            (
                "widget_text",
                instances(&[
                    ("title", field("Editor's picks")),
                    ("text", field("Tokyo & London\nA second line")),
                ]),
            ),
            (
                "widget_recent-comments",
                instances(&[("number", "i:5;".into())]),
            ),
            (
                "widget_tag_cloud",
                instances(&[("taxonomy", field("post_tag")), ("count", "i:1;".into())]),
            ),
            (
                "widget_pages",
                instances(&[("sortby", field("menu_order"))]),
            ),
            (
                "widget_block",
                instances(&[(
                    "content",
                    field(r#"<!-- wp:archives {"type":"yearly"} /-->"#),
                )]),
            ),
            ("widget_rss", field("Ignored feed settings")),
            ("admin_email", field("never-print@example.test")),
        ],
    )
}
fn run(site: &Site, file: &Path, args: &[&str], ok: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .arg("import-widgets")
        .arg(file)
        .args(args)
        .env("WP_DATA_DIR", site.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .env_remove("WP_SETUP_KEY")
        .output()
        .unwrap();
    let text = format!(
        "{} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.status.success(), ok, "{text}");
    for private in [
        "Tokyo & London",
        "最新記事",
        "Ignored feed settings",
        "never-print@example.test",
        "skip this confidential text",
    ] {
        assert!(!text.contains(private));
    }
    if ok {
        serde_json::from_slice(&result.stdout).unwrap()
    } else {
        Value::Null
    }
}
fn count(site: &Site) -> i64 {
    site.db()
        .query_row(
            "SELECT count(*) FROM wp_posts WHERE post_type='wp_block'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}
#[tokio::test]
async fn preview_then_stage_and_publish_only_one_selected_pattern_for_a_real_page() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let path = s.temp.path().join("widgets.sql");
    let raw = source();
    fs::write(&path, &raw).unwrap();
    let preview = run(
        &s,
        &path,
        &["--author", "1", "--prefix", "news_", "--dry-run"],
        true,
    );
    assert_eq!(preview["supported"], 10);
    assert_eq!(preview["skipped"], 0);
    assert_eq!(preview["inactive"], 1);
    assert_eq!(preview["areas"][1]["sidebar"], "sidebar-1");
    assert!(preview["dry_run"].as_bool().unwrap());
    assert_eq!(count(&s), 0);
    let digest = preview["plan_sha256"].as_str().unwrap();
    assert_eq!(digest.len(), 64);
    let flags = ["--author", "1", "--prefix", "news_", "--apply", digest];
    fs::write(&path, format!("{raw}\n")).unwrap();
    run(&s, &path, &flags, false);
    assert_eq!(count(&s), 0);
    fs::write(&path, &raw).unwrap();
    let applied = run(&s, &path, &flags, true);
    assert_eq!(applied["staged"], 2);
    assert_eq!(count(&s), 2);
    let id = applied["areas"][1]["draft_id"].as_i64().unwrap();
    let get = |id| format!("blocks/{id}?context=edit");
    let pattern = s
        .api(&admin, "GET", &get(id), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(pattern["status"], "draft");
    let saved = pattern["content"]["raw"].as_str().unwrap();
    for wanted in [
        "wp:latest-posts",
        "wp:categories",
        "wp:archives",
        "wp:search",
        "wp:calendar",
        "Tokyo &amp; London",
    ] {
        assert!(saved.contains(wanted), "{saved}");
    }
    assert!(saved.find("wp:latest-posts").unwrap() < saved.find("wp:categories").unwrap());
    s.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Regional news","status":"publish"}),
    )
    .await
    .expect(201);
    s.api(&admin,"POST","pages",json!({"title":"Portal","status":"publish","content":format!("<!-- wp:block {{\"ref\":{id}}} /-->")})).await.expect(201);
    let before = s.visit("/portal/").await.expect(200).text();
    assert!(!before.contains("Tokyo &amp; London"));
    s.api(
        &admin,
        "POST",
        &format!("blocks/{id}"),
        json!({"status":"publish","version":pattern["version"]}),
    )
    .await
    .expect(200);
    let public = s.visit("/portal/").await.expect(200).text();
    for wanted in [
        "最新記事",
        "Regional news",
        "wp-block-latest-posts__post-date",
        "Find stories",
        "Tokyo &amp; London",
    ] {
        assert!(public.contains(wanted), "{wanted}");
    }
    // Publication alone does not opt a site into the primary sidebar.
    assert!(
        !s.visit("/")
            .await
            .expect(200)
            .text()
            .contains("Tokyo &amp; London")
    );
    s.api(&admin, "POST", "settings", json!({"sidebar_pattern":id}))
        .await
        .expect(200);
    let home = s.visit("/").await.expect(200).text();
    let area = home
        .split_once(r#"<aside class="wpr-widget-area""#)
        .unwrap()
        .1
        .split_once("</aside>")
        .unwrap()
        .0;
    for wanted in [
        "最新記事",
        "Regional news",
        "Find stories",
        "Tokyo &amp; London",
    ] {
        assert!(area.contains(wanted), "{wanted}");
    }
    let again = run(&s, &path, &flags, true);
    assert_eq!(again["existing"], 2);
    assert_eq!(again["staged"], 0);
    assert_eq!(count(&s), 2);
    assert_eq!(
        s.api(&admin, "GET", &get(id), Value::Null).await.json()["status"],
        "publish"
    );
    assert_eq!(fs::read_to_string(path).unwrap(), raw);
}

#[test]
fn unsupported_instances_require_review_never_execute_or_emit_opaque_settings() {
    let s = Site::new(true);
    let path = s.temp.path().join("partial.sql");
    let raw = dump(
        "wp_",
        &[
            (
                "sidebars_widgets",
                map(&[(
                    "aside",
                    list(&[
                        "search-2",
                        "text-2",
                        "rss-2",
                        "custom_html-2",
                        "categories-2",
                        "block-2",
                        "recent-posts-4",
                        "calendar-2",
                    ]),
                )]),
            ),
            ("widget_search", instances(&[])),
            (
                "widget_text",
                instances(&[("text", field("<b>skip this confidential text</b>"))]),
            ),
            (
                "widget_block",
                instances(&[("content", field("<!-- wp:block {\"ref\":123} /-->"))]),
            ),
            ("widget_categories", "invalid".into()),
            (
                "widget_calendar",
                instances(&[("custom_flag", "b:1;".into())]),
            ),
        ],
    );
    fs::write(&path, raw).unwrap();
    let preview = run(&s, &path, &["--author", "1"], true);
    assert_eq!(preview["skipped"], 7);
    assert_eq!(preview["supported"], 1);
    let reasons = &preview["areas"][0]["reasons"];
    assert_eq!(reasons["unsupported-widget"], 2);
    assert_eq!(reasons["non-plain-text"], 1);
    assert_eq!(reasons["unsupported-block"], 1);
    assert_eq!(reasons["unknown-settings"], 1);
    let digest = preview["plan_sha256"].as_str().unwrap();
    run(&s, &path, &["--author", "1", "--apply", digest], false);
    run(&s, &path, &["--author", "1", "--allow-partial"], false);
    assert_eq!(count(&s), 0);
    let out = run(
        &s,
        &path,
        &["--author", "1", "--apply", digest, "--allow-partial"],
        true,
    );
    assert_eq!(out["staged"], 1);
    let content: String = s
        .db()
        .query_row(
            "SELECT post_content FROM wp_posts WHERE post_type='wp_block'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        content.contains("wp:search") && !content.contains("skip this") && !content.contains("123")
    );
}

#[test]
fn invalid_area_sources_and_non_admins_cannot_stage_and_failed_batches_rollback() {
    let s = Site::new(true);
    let path = s.temp.path().join("options.sql");
    for raw in [
        dump("wp_", &[("sidebars_widgets", "a:3:{}".to_owned())]),
        dump(
            "wp_",
            &[
                (
                    "sidebars_widgets",
                    map(&[("sidebar", list(&["calendar-2"]))]),
                ),
                ("sidebars_widgets", map(&[])),
            ],
        ),
        dump(
            "wp_",
            &[(
                "sidebars_widgets",
                map(&[("sidebar", map(&[("not-an-index", field("search-2"))]))]),
            )],
        ),
    ] {
        fs::write(&path, raw).unwrap();
        run(&s, &path, &["--author", "1"], false);
    }
    fs::write(&path, source()).unwrap();
    s.db()
        .execute("UPDATE wp_users SET role='subscriber' WHERE ID=1", [])
        .unwrap();
    run(&s, &path, &["--author", "1", "--prefix", "news_"], false);
    s.db()
        .execute("UPDATE wp_users SET role='administrator' WHERE ID=1", [])
        .unwrap();
    let plan = run(&s, &path, &["--author", "1", "--prefix", "news_"], true);
    s.db().execute_batch("CREATE TRIGGER stop_widget BEFORE INSERT ON wp_posts WHEN NEW.post_type='wp_block' AND EXISTS (SELECT 1 FROM wp_posts WHERE post_type='wp_block') BEGIN SELECT RAISE(ABORT,'fixture stop'); END;").unwrap();
    run(
        &s,
        &path,
        &[
            "--author",
            "1",
            "--prefix",
            "news_",
            "--apply",
            plan["plan_sha256"].as_str().unwrap(),
        ],
        false,
    );
    assert_eq!(count(&s), 0);
    let n: i64 = s
        .db()
        .query_row(
            "SELECT count(*) FROM wp_options WHERE option_name LIKE 'wpr_widget_draft:%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
}
