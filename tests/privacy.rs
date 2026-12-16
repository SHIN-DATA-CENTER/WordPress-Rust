mod common;
use common::{BASE, Site};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn fixture() -> Site {
    let site = Site::new(true);
    site.db().execute_batch(r#"
      INSERT INTO wp_users(ID,user_login,user_pass,user_nicename,user_email,display_name,description,role) VALUES
       (2,'health-check','not-a-real-credential','user-two','member@example.test','Display & Example','Profile <sample>','subscriber'),
       (3,'import-placeholder','!disabled-wxr','user-three','byline@example.test','Byline','','subscriber');
      INSERT INTO wp_options(option_name,option_value) VALUES
       ('_wpr_profile_v1_2','{"first_name":"Native","last_name":"Tester","nickname":"季節","locale":"ja"}');
      INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(2,'private-extension','unknown-plugin-field');
      INSERT INTO sessions(token_hash,user_id,nonce,expires) VALUES('session-digest',2,'nonce-marker',1);
      INSERT INTO app_passwords(uuid,user_id,name,token_hash) VALUES('id',2,'app-name-marker','key-marker');
      INSERT INTO wp_posts(ID,post_author,post_type,post_name,post_title,post_content,post_status) VALUES
       (20,1,'post','news','other article title','other article body','publish'),
       (21,2,'attachment','public','public asset','','inherit'),
       (22,2,'attachment','private','private asset','','private'),
       (23,1,'attachment','other','unrelated asset','','inherit'),
       (24,2,'attachment','pending','pending asset','','private');
      INSERT INTO media(attachment,filename,width,height,bytes) VALUES
       (21,'visible.webp',1,1,x'00'),(22,'held.webp',1,1,x'00'),(23,'other.webp',1,1,x'00');
      INSERT INTO wp_comments(comment_post_ID,user_id,comment_author,comment_author_email,comment_content,comment_approved) VALUES
       (20,2,'Member','Member@example.test','Review <b>one</b> & two','approved'),
       (20,2,'Member','','Unpublished own reply','hold'),
       (20,NULL,'Guest','member@example.test','guest comment','approved'),
       (20,1,'Other','member@example.test','other account reply','approved'),
       (20,2,'Another','other@example.test','mismatched attribution','approved'),
       (20,2,'Member','member@example.test','trash comment','trash'),
       (20,2,'Member','member@example.test','spam comment','spam');
    "#).unwrap();
    site
}

fn run(s: &Site, cwd: &Path, args: &[&str], ok: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", s.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .current_dir(cwd)
        .args(["privacy", "export"])
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    for token in [
        "@example.test",
        "Display & Example",
        "unknown-plugin-field",
        "seasonal",
        "nonce-marker",
        "visible.webp",
        "Unpublished own reply",
    ] {
        assert!(!stdout.contains(token) && !stderr.contains(token));
    }
    assert_eq!(out.status.success(), ok, "{stderr}");
    if !ok {
        assert!(stdout.trim().is_empty());
        return Value::Null;
    }
    serde_json::from_str(&stdout).unwrap()
}

#[test]
fn profile_and_bound_records_are_rendered_privately_without_credential_or_cross_account_fields() {
    let s = fixture();
    let out = tempdir().unwrap();
    let dest = out.path().join("private");
    let args = ["2", "--operator", "1", "private"];
    let plan = run(&s, out.path(), &args, true);
    assert_eq!(plan["comments"], 2);
    assert_eq!(plan["media_urls"], 1);
    assert_eq!(plan["withheld_media"], 2);
    assert_eq!(plan["withheld_comments"], 3);
    assert_eq!(plan["files_written"], 0);
    assert!(!dest.exists());
    let digest = plan["plan_sha256"].as_str().unwrap();
    let export = ["2", "--operator", "1", "private", "--apply", digest];
    let done = run(&s, out.path(), &export, true);
    assert_eq!(done["files_written"], 3);
    assert_eq!(done["plan_sha256"], digest);
    let data = fs::read_to_string(dest.join("report.json")).unwrap();
    let html = fs::read_to_string(dest.join("report.html")).unwrap();
    let report: Value = serde_json::from_str(&data).unwrap();
    assert!(report["user"]["items"]["user-2"].is_array());
    assert_eq!(report["comments"]["items"].as_object().unwrap().len(), 2);
    assert!(report["media"]["items"]["post-21"].is_array());
    assert!(html.contains("default-src 'none'"));
    assert!(html.contains("Review &lt;b&gt;one&lt;/b&gt; &amp; two"));
    assert!(!html.contains("<b>one</b>"));
    for expected in [
        "季節",
        "Native",
        "Unpublished own reply",
        "visible.webp",
        "member@example.test",
    ] {
        assert!(
            html.contains(expected) && data.contains(expected),
            "{expected}"
        );
    }
    for denied in [
        "guest comment",
        "other account reply",
        "mismatched attribution",
        "trash comment",
        "spam comment",
        "other article",
        "held.webp",
        "other.webp",
        "unknown-plugin-field",
        "not-a-real-credential",
        "session-digest",
        "nonce-marker",
        "key-marker",
        "app-name-marker",
        "byline@example.test",
    ] {
        assert!(!html.contains(denied) && !data.contains(denied), "{denied}");
    }
    let manifest = fs::read_to_string(dest.join("SHA256SUMS")).unwrap();
    assert_eq!(
        manifest,
        format!(
            "{}  report.json\n{}  report.html\n",
            hex::encode(Sha256::digest(data.as_bytes())),
            hex::encode(Sha256::digest(html.as_bytes()))
        )
    );
    run(&s, out.path(), &export, false);
    assert_eq!(data, fs::read_to_string(dest.join("report.json")).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [
            &dest,
            &dest.join("report.json"),
            &dest.join("report.html"),
            &dest.join("SHA256SUMS"),
        ] {
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }
}

#[test]
fn preview_is_pinned_to_account_origin_destination_and_contents() {
    let s = fixture();
    let out = tempdir().unwrap();
    let plan = run(
        &s,
        out.path(),
        &["2", "--operator", "1", "report", "--dry-run"],
        true,
    );
    let digest = plan["plan_sha256"].as_str().unwrap();
    run(
        &s,
        out.path(),
        &["1", "--operator", "1", "report", "--apply", digest],
        false,
    );
    run(
        &s,
        out.path(),
        &["2", "--operator", "1", "elsewhere", "--apply", digest],
        false,
    );
    run(&s, out.path(), &["2", "--operator", "2", "report"], false);
    run(&s, out.path(), &["3", "--operator", "1", "report"], false);
    run(
        &s,
        out.path(),
        &["2", "--operator", "1", "../report"],
        false,
    );
    run(
        &s,
        s.temp.path(),
        &["2", "--operator", "1", "report"],
        false,
    );
    s.db()
        .execute("UPDATE wp_users SET display_name='Changed' WHERE ID=2", [])
        .unwrap();
    run(
        &s,
        out.path(),
        &["2", "--operator", "1", "report", "--apply", digest],
        false,
    );
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    assert_ne!(
        run(&s, out.path(), &["2", "--operator", "1", "report"], true)["plan_sha256"],
        digest
    );
}

#[tokio::test]
async fn policy_selection_tracks_ordinary_pages_and_displays_only_public_destinations() {
    use common::Client;
    use serde_json::json;
    use wordpress_rust::{db, themes::Package};
    let s = Site::new(true);
    let admin = s.admin().await;
    let marker = r#"class="privacy-policy-link""#;
    let public = s
        .api(
            &admin,
            "POST",
            "pages",
            json!({"title":"Privacy & choices","status":"publish","content":"Our policy."}),
        )
        .await
        .expect(201)
        .json();
    let id = public["id"].as_i64().unwrap();
    let route = format!("pages/{id}");
    let initial = s
        .api(&admin, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(initial["page_for_privacy_policy"], 0);
    s.api(
        &Client::default(),
        "POST",
        "settings",
        json!({"page_for_privacy_policy":id}),
    )
    .await
    .expect(401);
    let enabled = s
        .api(
            &admin,
            "POST",
            "settings",
            json!({"page_for_privacy_policy":id}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(enabled["page_for_privacy_policy"], id);
    assert_eq!(
        db::opt(&s.db(), "wp_page_for_privacy_policy", "").unwrap(),
        id.to_string()
    );
    for uri in ["/", "/wp-login.php", "/wp-login.php?action=lostpassword"] {
        let html = s.visit(uri).await.expect(200).text();
        assert!(
            html.contains(marker)
                && html.contains(r#"rel="privacy-policy">Privacy &amp; choices</a>"#),
            "{uri}"
        );
        assert!(html.contains(public["link"].as_str().unwrap()));
    }
    let other = s
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Not a page","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    s.api(
        &admin,
        "POST",
        "settings",
        json!({"title":"Must not persist","page_for_privacy_policy":other["id"]}),
    )
    .await
    .expect(400);
    let unchanged = s
        .api(&admin, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(unchanged["title"], initial["title"]);
    assert_eq!(unchanged["page_for_privacy_policy"], id);
    let mut theme: Value =
        serde_json::from_str(include_str!("../themes/dist/fieldnotes.wpr.json")).unwrap();
    theme["templates"]["index"] =
        json!("<main id=\"content\">{{content}}</main><p>{{privacyPolicyLink}}</p>{{footer}}");
    Package::parse(&theme.to_string())
        .unwrap()
        .install(&s.db(), false)
        .unwrap();
    s.api(&admin, "POST", "settings", json!({"theme":"fieldnotes"}))
        .await
        .expect(200);
    let themed = s.visit("/").await.expect(200).text();
    assert_eq!(themed.matches(marker).count(), 1);
    assert!(themed.contains("<p><a class=\"privacy-policy-link\""));
    for change in [
        json!({"status":"draft"}),
        json!({"status":"publish","password":"local-passphrase"}),
    ] {
        s.api(&admin, "POST", &route, change).await.expect(200);
        for path in ["/", "/wp-login.php"] {
            assert!(!s.visit(path).await.expect(200).text().contains(marker));
        }
    }
    s.api(
        &admin,
        "POST",
        &route,
        json!({"password":"","title":"New policy"}),
    )
    .await
    .expect(200);
    assert!(
        s.visit("/wp-login.php")
            .await
            .expect(200)
            .text()
            .contains("New policy")
    );
    s.api(&admin, "DELETE", &route, Value::Null)
        .await
        .expect(200);
    assert!(
        !s.visit("/wp-login.php")
            .await
            .expect(200)
            .text()
            .contains(marker)
    );
    assert_eq!(
        db::opt(&s.db(), "wp_page_for_privacy_policy", "").unwrap(),
        "0"
    );
}

#[tokio::test]
async fn opt_in_sql_settings_remap_the_wordpress_policy_selection_and_reject_non_pages() {
    use wordpress_rust::{db, mysql};
    let sql = include_str!("fixtures/wordpress-7.2.sql");
    for (external, expected) in [(2, "2"), (4, "0")] {
        let s = Site::new(true);
        let dump = format!(
            "{sql}\nINSERT INTO lab_options(option_name,option_value) VALUES ('wp_page_for_privacy_policy','{external}');"
        );
        let opts = mysql::Options {
            settings: true,
            prefix: Some("lab_"),
            ..Default::default()
        };
        let result = mysql::import(&s.db(), BASE, &dump, &opts).unwrap();
        let key = "wp_page_for_privacy_policy";
        assert_eq!(
            result.applied_settings.iter().any(|k| k == key),
            external == 2
        );
        assert_eq!(
            result.unsupported_settings.iter().any(|k| k == key),
            external == 4
        );
        assert_eq!(db::opt(&s.db(), key, "0").unwrap(), expected);
        assert_eq!(
            s.visit("/wp-login.php")
                .await
                .text()
                .contains("privacy-policy-link"),
            external == 2
        );
    }
}
