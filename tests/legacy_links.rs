mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use std::process::{Command, Output};
use wordpress_rust::{posts, wxr};

const OLD: &str = "https://old.example.test/library";
fn doc(items: &str) -> String {
    format!(
        r#"<rss xmlns:wp="http://wordpress.org/export/1.2/" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel><wp:base_blog_url>{OLD}</wp:base_blog_url><wp:wxr_version>1.2</wp:wxr_version>{items}</channel></rss>"#
    )
}
fn item(id: i64, slug: &str, path: &str) -> String {
    format!(
        r#"<item><title>Public {id}</title><link>{OLD}/{path}</link><wp:post_id>{id}</wp:post_id><wp:post_type>post</wp:post_type><wp:post_name>{slug}</wp:post_name><wp:status>publish</wp:status><wp:post_password></wp:post_password><wp:post_date_gmt>2025-05-03 15:01:00</wp:post_date_gmt><content:encoded>Here {id}</content:encoded></item>"#
    )
}
fn import(s: &Site, xml: &str) {
    wxr::import(&s.db(), BASE, xml, None, false).unwrap();
}
fn run(s: &Site, xml: &str, flags: &[&str]) -> Output {
    let path = s.temp.path().join("legacy.xml");
    std::fs::write(&path, xml).unwrap();
    Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", s.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .args(["import-redirects", "wxr"])
        .arg(path)
        .args(flags)
        .output()
        .unwrap()
}
fn ok(s: &Site, xml: &str, flags: &[&str]) -> Value {
    let res = run(s, xml, flags);
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    serde_json::from_slice(&res.stdout).unwrap()
}
fn digest(v: &Value) -> &str {
    v["plan_sha256"].as_str().unwrap()
}

#[tokio::test]
async fn reviewed_old_paths_redirect_once_follow_renames_and_can_be_removed() {
    let mut s = Site::new(false);
    let xml = doc(&(item(1, "first", "2024/12/old/")
        + &item(3, "second", "book/%E6%9D%B1%E4%BA%AC/").replace(">post<", ">page<")));
    assert!(!run(&s, &xml, &[]).status.success());
    import(&s, &xml);
    let id = posts::by_slug(&s.db(), "first").unwrap().id;
    assert_ne!(id, 1);
    s.visit("/2024/12/old/").await.expect(404);
    let plan = ok(&s, &xml, &[]);
    assert_eq!(plan["dry_run"], true);
    assert_eq!(plan["changed"], 0);
    assert_eq!(plan["paths"].as_array().unwrap().len(), 2);
    assert_eq!(plan["paths"][0]["local_id"], id);
    assert_eq!(plan["paths"][1]["path"], "book/東京");
    assert_eq!(plan["paths"][1]["kind"], "page");
    assert_eq!(plan, ok(&s, &xml, &["--dry-run"]));
    assert!(!run(&s, &xml, &["--apply", "wrong"]).status.success());
    assert!(
        !run(&s, &xml, &["--dry-run", "--apply", digest(&plan)])
            .status
            .success()
    );
    assert!(
        !run(
            &s,
            &xml.replace("old/", "elsewhere/"),
            &["--apply", digest(&plan)]
        )
        .status
        .success()
    );
    assert!(
        !s.db()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='migration_redirects')",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
    );
    assert_eq!(ok(&s, &xml, &["--apply", digest(&plan)])["changed"], 2);
    s.reset_server();
    assert_eq!(
        s.visit("/2024/12/old/?arbitrary=5")
            .await
            .expect(301)
            .headers["location"],
        format!("{BASE}/first/")
    );
    assert_eq!(
        s.visit("/book/%E6%9D%B1%E4%BA%AC")
            .await
            .expect(301)
            .headers["location"],
        format!("{BASE}/second/")
    );
    assert!(
        s.visit("/first/")
            .await
            .expect(200)
            .text()
            .contains("Here 1")
    );
    s.visit("/library/2024/12/old/").await.expect(404);
    let again = ok(&s, &xml, &[]);
    assert_eq!(again["skipped"]["already_served"], 2);
    assert_eq!(ok(&s, &xml, &["--apply", digest(&again)])["changed"], 0);
    let a = s.admin().await;
    let p = posts::by_id(&s.db(), id).unwrap();
    s.api(
        &a,
        "POST",
        &format!("posts/{id}"),
        json!({"slug":"renamed","version":p.version}),
    )
    .await
    .expect(200);
    assert_eq!(
        s.visit("/2024/12/old/").await.expect(301).headers["location"],
        format!("{BASE}/renamed/")
    );
    let remove = ok(&s, &xml, &["--remove"]);
    assert_eq!(remove["operation"], "remove");
    assert!(
        !run(&s, &xml, &["--apply", digest(&remove)])
            .status
            .success()
    );
    assert_eq!(
        ok(&s, &xml, &["--remove", "--apply", digest(&remove)])["changed"],
        2
    );
    s.visit("/2024/12/old/").await.expect(404);
    s.visit("/book/%E6%9D%B1%E4%BA%AC").await.expect(404);
    // The local slug history is not a migration redirect.
    assert_eq!(
        s.visit("/first/").await.expect(301).headers["location"],
        format!("{BASE}/renamed/")
    );
}

#[tokio::test]
async fn source_and_current_visibility_versions_and_namespace_guards() {
    let s = Site::new(true);
    let mut records = item(1, "target", "old/one");
    records += &item(2, "occupied", "occupied");
    records += &item(3, "other", "occupied");
    records += &item(4, "private", "private-note").replace(">publish<", ">private<");
    records += &item(5, "secret", "hidden-url")
        .replace("<wp:post_password>", "<wp:post_password>never-print");
    records += &item(6, "first-twin", "old/twin/");
    records += &item(7, "second-twin", "old/%74win");
    records += &item(8, "remote", "elsewhere").replace(OLD, "https://elsewhere.example.test");
    records += &item(9, "other-site", "sibling").replace(OLD, "https://old.example.test/libraries");
    records +=
        &item(10, "missing", "incomplete").replace("<wp:post_password></wp:post_password>", "");
    for (index, path) in [
        "wp-admin/edited",
        "wp-json/route",
        "category/tag",
        "news/feed",
        "sites/sub",
        "2024/09/02",
        "author/editor",
        "assets/tool",
        "page/2",
        "wp-login",
    ]
    .into_iter()
    .enumerate()
    {
        records += &item(index as i64 + 11, &format!("hidden-{index}"), path);
    }
    for (index, path) in [
        "",
        "other/%2Fpage",
        "a/../z",
        "a//z",
        "a/%2e%2e/z",
        "file.php",
        "?p=27",
        "a#fragment",
        "segment%252Fz",
    ]
    .into_iter()
    .enumerate()
    {
        records += &item(index as i64 + 22, &format!("bad-{index}"), path);
    }
    let original = doc(&records);
    import(&s, &original);
    records += &item(40, "mapping", "old/unmapped");
    let xml = doc(&records);
    let plan = ok(&s, &xml, &[]);
    assert_eq!(plan["paths"].as_array().unwrap().len(), 1, "{plan}");
    assert_eq!(plan["paths"][0]["path"], "old/one");
    assert_eq!(plan["skipped"]["ambiguous"], 4);
    assert_eq!(plan["skipped"]["reserved"], 10);
    assert_eq!(plan["skipped"]["unmapped"], 1);
    assert_eq!(plan["skipped"]["outside_or_invalid"], 11);
    assert_eq!(plan["skipped"]["nonpublic_or_unsupported"], 3);
    assert!(!plan.to_string().contains("never-print") && !plan.to_string().contains("hidden-url"));
    let id = posts::by_slug(&s.db(), "target").unwrap().id;
    s.db()
        .execute("UPDATE wp_posts SET version=version+1 WHERE ID=?", [id])
        .unwrap();
    assert!(!run(&s, &xml, &["--apply", digest(&plan)]).status.success());
    s.visit("/old/one").await.expect(404);
    let review = ok(&s, &xml, &[]);
    assert_eq!(ok(&s, &xml, &["--apply", digest(&review)])["changed"], 1);
    s.visit("/old/one").await.expect(301);
    let a = s.admin().await;
    let p = posts::by_id(&s.db(), id).unwrap();
    s.api(
        &a,
        "POST",
        &format!("posts/{id}"),
        json!({"password":"testing-password","version":p.version}),
    )
    .await
    .expect(200);
    s.visit("/old/one").await.expect(404);
    s.db()
        .execute("UPDATE wp_posts SET post_status='private' WHERE ID=?", [id])
        .unwrap();
    s.visit("/old/one").await.expect(404);
    let remove = ok(&s, &xml, &["--remove"]);
    assert_eq!(remove["paths"][0]["current_url"], "");
    assert_eq!(
        ok(&s, &xml, &["--remove", "--apply", digest(&remove)])["changed"],
        1
    );
    assert_eq!(ok(&s, &xml, &[])["skipped"]["unavailable"], 1);
}

#[tokio::test]
async fn existing_pages_paginated_posts_and_new_canonical_paths_win() {
    let s = Site::new(true);
    let records = item(1, "entry", "old/root")
        + &item(2, "other", "entry")
        + &item(3, "numbered", "entry/2")
        + &item(4, "source", "spare");
    let xml = doc(&records.replace("Here 1", "Before&lt;!--nextpage--&gt;After"));
    import(&s, &xml);
    let plan = ok(&s, &xml, &[]);
    assert_eq!(plan["skipped"]["collision"], 2, "{plan}");
    assert_eq!(ok(&s, &xml, &["--apply", digest(&plan)])["changed"], 2);
    s.visit("/entry/").await.expect(200);
    assert!(
        s.visit("/entry/2/")
            .await
            .expect(200)
            .text()
            .contains("After")
    );
    assert_eq!(
        s.visit("/spare/").await.expect(301).headers["location"],
        format!("{BASE}/source/")
    );
    let a = s.admin().await;
    s.api(
        &a,
        "POST",
        "pages",
        json!({"title":"Spare","content":"Canonical page body","status":"publish"}),
    )
    .await
    .expect(201);
    assert!(
        s.visit("/spare/")
            .await
            .expect(200)
            .text()
            .contains("Canonical page body")
    );
    s.visit("/old/root").await.expect(301);
    let malformed = doc(&(item(1, "entry", "other") + &item(1, "entry", "other")));
    assert!(!run(&s, &malformed, &[]).status.success());
    assert!(!run(&s, &xml, &["--source-url", OLD]).status.success());
}

fn prior(id: i64, slug: &str, path: &str, history: &[&str]) -> String {
    let fields=history.iter().map(|old|format!("<wp:postmeta><wp:meta_key>_wp_old_slug</wp:meta_key><wp:meta_value>{old}</wp:meta_value></wp:postmeta>")).collect::<String>();
    item(id, slug, path).replace("</item>", &(fields + "</item>"))
}
#[tokio::test]
async fn historic_names_are_a_separate_checked_plan_and_ordinary_redirects_survive_removal() {
    let s = Site::new(false);
    let xml = doc(&prior(
        1,
        "current",
        "2022/05/current/",
        &["former", "%E6%97%A7%E5%90%8D", "former", "current"],
    ));
    import(&s, &xml);
    let normal = ok(&s, &xml, &[]);
    assert_eq!(normal["paths"].as_array().unwrap().len(), 1);
    let older = ok(&s, &xml, &["--old-slugs"]);
    assert_eq!(older["old_slugs"], true);
    assert_eq!(older["paths"].as_array().unwrap().len(), 2, "{older}");
    assert_eq!(older["paths"][0]["path"], "2022/05/former");
    assert_eq!(older["paths"][1]["path"], "2022/05/旧名");
    assert_eq!(older["skipped"]["repeated_slug"], 2);
    assert!(!run(&s, &xml, &["--apply", digest(&older)]).status.success());
    assert!(
        !run(&s, &xml, &["--old-slugs", "--apply", digest(&normal)])
            .status
            .success()
    );
    s.visit("/2022/05/former/").await.expect(404);
    assert_eq!(
        ok(&s, &xml, &["--old-slugs", "--apply", digest(&older)])["changed"],
        2
    );
    for path in ["/2022/05/former/", "/2022/05/%E6%97%A7%E5%90%8D/"] {
        assert_eq!(
            s.visit(path).await.expect(301).headers["location"],
            format!("{BASE}/current/")
        );
    }
    s.visit("/2022/05/current/").await.expect(404);
    ok(&s, &xml, &["--apply", digest(&normal)]);
    let remove = ok(&s, &xml, &["--old-slugs", "--remove"]);
    ok(
        &s,
        &xml,
        &["--old-slugs", "--remove", "--apply", digest(&remove)],
    );
    s.visit("/2022/05/former/").await.expect(404);
    s.visit("/2022/05/current/").await.expect(301);
}
#[test]
fn imported_history_must_match_and_cannot_claim_nested_or_nonpublic_source_paths() {
    let s = Site::new(false);
    let xml = doc(&(prior(
        5,
        "story",
        "story/",
        &["common", "taken", "wp-admin", "safe", "bad%2Fpart"],
    ) + &prior(6, "other", "other/", &["common"])
        + &prior(7, "another", "taken/", &["not-the-slug"])
        + &prior(8, "page", "page/", &["excluded-page"]).replace(">post<", ">page<")
        + &prior(9, "hidden", "hidden/", &["secret-name"]).replace(">publish<", ">private<")));
    import(&s, &xml);
    let plan = ok(&s, &xml, &["--old-slugs"]);
    assert_eq!(plan["paths"].as_array().unwrap().len(), 1, "{plan}");
    assert_eq!(plan["paths"][0]["path"], "safe");
    assert_eq!(plan["skipped"]["ambiguous"], 2);
    assert_eq!(plan["skipped"]["collision"], 1);
    assert_eq!(plan["skipped"]["reserved"], 1);
    assert_eq!(plan["skipped"]["non_slug_link"], 1);
    assert_eq!(plan["skipped"]["outside_or_invalid"], 1);
    assert_eq!(plan["skipped"]["nonpublic_or_unsupported"], 2);
    assert!(!plan.to_string().contains("secret-name"));
    let mismatch = ok(
        &s,
        &xml.replace(">safe<", ">not-imported<"),
        &["--old-slugs"],
    );
    assert_eq!(mismatch["skipped"]["missing_history"], 1);
    assert!(mismatch["paths"].as_array().unwrap().is_empty());
    s.db()
        .execute(
            "DELETE FROM wp_postmeta WHERE meta_key='_wp_old_slug' AND meta_value='safe'",
            [],
        )
        .unwrap();
    assert!(
        !run(&s, &xml, &["--old-slugs", "--apply", digest(&plan)])
            .status
            .success()
    );
}

fn path_audit(site: &Site, history: bool, success: bool) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"));
    cmd.env("WP_DATA_DIR", site.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .args(["audit-import", "wxr"])
        .arg(site.temp.path().join("legacy.xml"))
        .args(["--strict", "--public-paths"]);
    if history {
        cmd.arg("--old-slugs");
    }
    let res = cmd.output().unwrap();
    let output = String::from_utf8(res.stdout).unwrap();
    assert_eq!(
        res.status.success(),
        success,
        "{output} {}",
        String::from_utf8_lossy(&res.stderr)
    );
    assert!(
        !output.contains("private-canary") && !output.contains(OLD) && !output.contains("archive/")
    );
    serde_json::from_str(&output).unwrap()
}

#[tokio::test]
async fn path_checks_measure_real_canonical_and_registered_results_before_and_after_review() {
    let site = Site::new(false);
    let xml=doc(&(item(37,"journal","archive/journal/").replace("</item>",r#"<wp:postmeta><wp:meta_key>_wp_old_slug</wp:meta_key><wp:meta_value>diary</wp:meta_value></wp:postmeta></item>"#)
        +&item(38,"direct","direct/")
        +&item(39,"private-canary","archive/private-canary/").replace(">publish<",">draft<")));
    import(&site, &xml);
    let plan = ok(&site, &xml, &[]);
    let report = path_audit(&site, true, false);
    let paths = &report["checks"]["public_paths"];
    assert_eq!(paths["published_paths"], 2);
    assert_eq!(paths["excluded_items"], 1);
    assert_eq!(paths["direct"], 1);
    assert_eq!(paths["not_found"], 1);
    assert_eq!(paths["historical"]["not_found"], 1);
    assert_eq!(report["checks"]["differences"]["public_path_issues"], 2);
    site.visit("/direct/").await.expect(200);
    site.visit("/archive/journal/").await.expect(404);
    site.visit("/archive/diary/").await.expect(404);
    assert_eq!(ok(&site, &xml, &["--apply", digest(&plan)])["changed"], 1);
    let reviewed = path_audit(&site, false, true);
    assert_eq!(reviewed["checks"]["public_paths"]["migration_redirects"], 1);
    assert!(
        reviewed["checks"]["public_paths"]
            .get("historical")
            .is_none()
    );
    let old = ok(&site, &xml, &["--old-slugs"]);
    assert_eq!(
        ok(&site, &xml, &["--old-slugs", "--apply", digest(&old)])["changed"],
        1
    );
    let report = path_audit(&site, true, true);
    assert_eq!(
        report["checks"]["public_paths"]["historical"]["migration_redirects"],
        1
    );
    for uri in ["/archive/journal/", "/archive/diary/"] {
        assert_eq!(
            site.visit(uri).await.expect(301).headers["location"],
            format!("{BASE}/journal/")
        );
    }
    site.visit("/journal/").await.expect(200);
    site.visit("/archive/private-canary/").await.expect(404);
    site.db()
        .execute("UPDATE wp_posts SET post_status='private' WHERE ID=37", [])
        .unwrap();
    let report = path_audit(&site, true, false);
    assert_eq!(report["checks"]["public_paths"]["unavailable"], 1);
    assert_eq!(
        report["checks"]["public_paths"]["historical"]["unavailable"],
        1
    );
    site.visit("/archive/journal/").await.expect(404);
    site.visit("/archive/diary/").await.expect(404);
}

#[test]
fn path_checks_refuse_to_credit_ambiguous_incomplete_or_reserved_routes() {
    let site = Site::new(false);
    let xml = doc(&(item(37, "one", "same/")
        + &item(38, "two", "same/")
        + &item(39, "three", "tag/fruits/")
        + &item(40, "four", "source/?p=40")
        + &item(41, "five", "five/").replace("<wp:post_password></wp:post_password>", "")
        + &item(42, "six", "one/")));
    import(&site, &xml);
    std::fs::write(site.temp.path().join("legacy.xml"), &xml).unwrap();
    let report = path_audit(&site, false, false);
    let paths = &report["checks"]["public_paths"];
    assert_eq!(paths["ambiguous"], 2);
    assert_eq!(paths["reserved"], 1);
    assert_eq!(paths["outside_or_invalid"], 1);
    assert_eq!(paths["missing_password_evidence"], 1);
    assert_eq!(paths["collisions"], 1);
    assert_eq!(report["checks"]["differences"]["public_path_issues"], 6);
}
