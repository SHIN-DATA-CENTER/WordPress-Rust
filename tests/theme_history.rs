mod common;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{
    auth, db,
    themes::{self, Package},
};

const START: &str = include_str!("../themes/dist/fieldnotes.wpr.json");
const HISTORY: &str = "themes/fieldnotes/wpr-revisions";
const SWAP: &str = "themes/fieldnotes/wpr-rollback";
fn install(s: &Site, next: &str) -> String {
    let mut source: Value = serde_json::from_str(START).unwrap();
    source["version"] = json!(next);
    source["script"] = json!(format!("/* trusted test build {next} */"));
    Package::parse(&source.to_string())
        .unwrap()
        .install(&s.db(), true)
        .unwrap()
}
fn asset(rev: &str) -> String {
    format!("/assets/themes/fieldnotes/{rev}/theme.js")
}
fn swap(current: &str, old: &str, active: bool) -> Value {
    json!({"revision":current,"restore_revision":old,"active":active})
}
async fn user(s: &Site, admin: &Client, role: &str) -> Client {
    let pass = auth::random();
    s.api(
        admin,
        "POST",
        "users",
        json!({"username":role,"email":format!("{role}@example.test"),
        "password":pass,"roles":[role]}),
    )
    .await
    .expect(201);
    s.login(role, &pass).await
}
#[tokio::test]
async fn discovery_and_status_filter_respect_active_only_readers() {
    let s = Site::new(true);
    let a = s.admin().await;
    let first = install(&s, "1.0");
    let public = Client::default();
    s.api(&public, "GET", "themes?status=active", Value::Null)
        .await
        .expect(401);
    let options = s.api(&public, "OPTIONS", "themes", Value::Null).await;
    assert_eq!(options.expect(200).headers["allow"], "GET");
    assert_eq!(
        options.json()["endpoints"][0]["args"]["status"]["items"]["enum"],
        json!(["active", "inactive"])
    );
    let path = "themes?status[]=active&status[]=inactive&_fields=status,stylesheet";
    let all = s.api(&a, "GET", path, Value::Null).await;
    assert_eq!(all.expect(200).headers["x-wp-total"], "3");
    assert_eq!(all.headers["x-wp-totalpages"], "1");
    assert!(
        all.json()
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row.as_object().unwrap().len() == 2)
    );
    let inactive = s
        .api(&a, "GET", "themes?status=inactive", Value::Null)
        .await;
    assert_eq!(inactive.expect(200).headers["x-wp-total"], "2");
    assert_eq!(inactive.json()[1]["wpr_revision"], first);
    s.api(&a, "GET", "themes?status=installed", Value::Null)
        .await
        .expect(400);
    s.api(&a, "GET", "themes/not-installed", Value::Null)
        .await
        .expect(404);
    s.api(&a, "POST", "themes/fieldnotes", json!({"status":"active"}))
        .await
        .expect(403);
    let writer = user(&s, &a, "contributor").await;
    s.api(&writer, "GET", "themes", Value::Null)
        .await
        .expect(403);
    s.api(&writer, "GET", "themes?status=active,inactive", Value::Null)
        .await
        .expect(403);
    s.api(&writer, "GET", "themes/fieldnotes", Value::Null)
        .await
        .expect(403);
    s.api(&writer, "GET", "themes/paper", Value::Null)
        .await
        .expect(200);
    s.api(
        &a,
        "POST",
        "settings",
        json!({"theme":"fieldnotes","theme_revision":first,"theme_expected_active":"paper"}),
    )
    .await
    .expect(200);
    let active = s
        .api(&writer, "GET", "themes?status[0]=active", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(active[0]["stylesheet"], "fieldnotes");
    assert!(active[0].get("wpr_revision").is_none());
    assert_eq!(
        s.api(
            &writer,
            "GET",
            "themes/fieldnotes?_fields=name.raw",
            Value::Null
        )
        .await
        .expect(200)
        .json(),
        json!({"name":{"raw":active[0]["name"]["raw"]}})
    );
    s.api(&writer, "GET", HISTORY, Value::Null)
        .await
        .expect(403);
    s.api(&writer, "POST", SWAP, swap(&first, &first, true))
        .await
        .expect(403);
    let subscriber = user(&s, &a, "subscriber").await;
    s.api(&subscriber, "GET", "themes?status=active", Value::Null)
        .await
        .expect(403);
}

#[tokio::test]
async fn active_theme_metadata_tracks_the_editor_and_only_references_real_asset_directories() {
    let s = Site::new(true);
    let a = s.admin().await;
    let digest = install(&s, "1.2");
    let writer = user(&s, &a, "author").await;
    let schema = s
        .api(&Client::default(), "OPTIONS", "themes", Value::Null)
        .await
        .expect(200)
        .json()["schema"]
        .clone();
    assert_eq!(schema["title"], "theme");
    assert_eq!(
        schema["properties"]["tags"]["properties"]["raw"]["items"]["type"],
        "string"
    );
    assert_eq!(
        schema["properties"]["status"]["enum"],
        json!(["inactive", "active"])
    );
    assert_eq!(
        s.api(&a, "OPTIONS", "themes/paper", Value::Null)
            .await
            .expect(200)
            .json()["schema"],
        schema
    );
    let builtin = s
        .api(&writer, "GET", "themes/paper", Value::Null)
        .await
        .expect(200)
        .json();
    let url = format!("{}/wp-json/wp/v2/themes", common::BASE);
    assert_eq!(builtin["_links"]["self"][0]["href"], format!("{url}/paper"));
    assert_eq!(builtin["_links"]["collection"][0]["href"], url);
    assert!(builtin.get("stylesheet_uri").is_none());
    assert_eq!(builtin["theme_supports"], json!({}));
    assert_eq!(builtin["tags"], json!({"raw":[],"rendered":""}));
    assert_eq!(builtin["requires_php"], "");
    assert_eq!(builtin["requires_wp"], "");
    for (route, field, slug, label) in [
        ("templates", "default_template_types", "slug", "title"),
        (
            "template-parts",
            "default_template_part_areas",
            "area",
            "label",
        ),
    ] {
        let actual = s
            .api(
                &a,
                "GET",
                &format!("{route}?per_page=100&_fields=slug,title.raw"),
                Value::Null,
            )
            .await
            .expect(200)
            .json();
        let choices = builtin[field].as_array().unwrap();
        assert!(!choices.is_empty());
        assert_eq!(actual.as_array().unwrap().len(), choices.len());
        for choice in choices {
            let found = actual
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["slug"] == choice[slug])
                .unwrap();
            assert_eq!(found["title"]["raw"], choice[label]);
            if slug == "area" {
                assert_eq!(choice["area_tag"], choice[slug]);
                assert_eq!(choice["icon"], choice[slug]);
            }
        }
    }
    let inactive = s
        .api(&a, "GET", "themes/fieldnotes", Value::Null)
        .await
        .expect(200)
        .json();
    for key in [
        "stylesheet_uri",
        "template_uri",
        "theme_supports",
        "default_template_types",
        "default_template_part_areas",
    ] {
        assert!(inactive.get(key).is_none(), "{key}");
    }
    s.api(
        &a,
        "POST",
        "settings",
        json!({"theme":"fieldnotes","theme_expected_active":"paper","theme_revision":digest}),
    )
    .await
    .expect(200);
    let changed = s
        .api(
            &a,
            "GET",
            "themes?status=active&_fields=stylesheet_uri,template_uri,name.raw,_links.self",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    let dir = format!("/assets/themes/fieldnotes/{digest}");
    let uri = format!("{}{dir}", common::BASE);
    assert_eq!(changed[0]["stylesheet_uri"], uri);
    assert_eq!(changed[0]["template_uri"], uri);
    assert_eq!(
        changed[0]["_links"]["self"][0]["href"],
        format!("{url}/fieldnotes")
    );
    assert!(changed[0]["_links"].get("collection").is_none());
    assert!(changed[0]["name"].get("rendered").is_none());
    s.visit(&format!("{dir}/style.css")).await.expect(200);
    let projection = s
        .api(&writer, "GET", "themes/fieldnotes", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(
        projection["_links"]["self"][0]["href"],
        format!("{url}/fieldnotes")
    );
    assert!(!projection.to_string().contains(&digest));
    assert!(!projection.to_string().contains("trusted test build"));
    s.api(
        &a,
        "POST",
        "settings",
        json!({"theme":"midnight","theme_expected_active":"fieldnotes"}),
    )
    .await
    .expect(200);
    s.visit(&format!("{dir}/style.css")).await.expect(404);
    s.api(&writer, "GET", "themes/fieldnotes", Value::Null)
        .await
        .expect(403);
}

#[tokio::test]
async fn guarded_activation_and_rollback_hold_across_changes_and_restarts() {
    let mut s = Site::new(false);
    let a = s.admin().await;
    let first = install(&s, "1.0");
    let second = install(&s, "2.0");
    assert_eq!(install(&s, "2.0"), second);
    let history = s
        .api(&a, "GET", HISTORY, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(history["current"]["revision"], second);
    assert_eq!(history["previous"]["revision"], first);
    assert_eq!(history["previous"]["patterns"], 1);
    assert_eq!(history["active"], false);
    assert!(!history.to_string().contains("trusted test build"));
    for bad in [
        json!({"theme":"fieldnotes","theme_revision":first,"title":"Do not keep"}),
        json!({"theme":"fieldnotes","theme_expected_active":"midnight","theme_revision":second}),
    ] {
        s.api(&a, "POST", "settings", bad).await.expect(409);
    }
    s.api(&a, "POST", "settings", json!({"theme_revision":second}))
        .await
        .expect(400);
    assert_eq!(db::opt(&s.db(), "blogname", "").unwrap(), "Testing & Notes");
    assert_eq!(themes::active(&s.db()).unwrap().slug, "paper");
    s.api(
        &a,
        "POST",
        "settings",
        json!({"theme":"fieldnotes","theme_revision":second,"theme_expected_active":"paper"}),
    )
    .await
    .expect(200);
    for bad in [
        swap(&second, &first, false),
        swap(&first, &second, true),
        swap(&second, &second, true),
    ] {
        s.api(&a, "POST", SWAP, bad).await.expect(409);
    }
    s.visit(&asset(&second)).await.expect(200);
    s.visit(&asset(&first)).await.expect(404);
    let approved = swap(&second, &first, true);
    s.api(&a, "POST", SWAP, approved.clone()).await.expect(200);
    s.api(&a, "POST", SWAP, approved).await.expect(409);
    s.reset_server();
    s.visit(&asset(&second)).await.expect(404);
    assert!(
        s.visit(&asset(&first))
            .await
            .expect(200)
            .text()
            .contains("build 1.0")
    );
    assert!(
        s.visit("/")
            .await
            .expect(200)
            .text()
            .contains(&asset(&first))
    );
    s.api(
        &a,
        "POST",
        "settings",
        json!({"theme":"paper","theme_expected_active":"fieldnotes"}),
    )
    .await
    .expect(200);
    s.api(&a, "POST", SWAP, swap(&first, &second, false))
        .await
        .expect(200);
    assert_eq!(themes::active(&s.db()).unwrap().slug, "paper");
    s.visit(&asset(&second)).await.expect(404);
}

#[tokio::test]
async fn inventory_is_interactive_and_never_sends_javascript_or_damaged_backups() {
    let s = Site::new(true);
    let a = s.admin().await;
    let prior = install(&s, "1.0");
    let initial = s
        .api(&a, "GET", HISTORY, Value::Null)
        .await
        .expect(200)
        .json();
    assert!(initial["previous"].is_null());
    let current = install(&s, "2.0");
    let approved = swap(&current, &prior, false);
    let options = s.api(&a, "OPTIONS", SWAP, Value::Null).await;
    assert_eq!(options.expect(200).headers["allow"], "POST");
    assert_eq!(
        options.json()["endpoints"][0]["args"]["active"]["required"],
        true
    );
    for method in ["GET", "PUT", "PATCH", "DELETE"] {
        s.api(&a, method, SWAP, Value::Null).await.expect(403);
    }
    let late = Client {
        cookie: a.cookie.clone(),
        ..Default::default()
    };
    s.api(&late, "GET", HISTORY, Value::Null).await.expect(401);
    s.api(&late, "POST", SWAP, approved.clone())
        .await
        .expect(403);
    let key = s
        .api(
            &a,
            "POST",
            "users/me/application-passwords",
            json!({"name":"Theme reader"}),
        )
        .await
        .expect(201)
        .json();
    let api = Client {
        basic: format!(
            "Basic {}",
            STANDARD.encode(format!("admin:{}", key["password"].as_str().unwrap()))
        ),
        ..Default::default()
    };
    s.api(&api, "GET", "themes", Value::Null).await.expect(200);
    s.api(&api, "GET", HISTORY, Value::Null).await.expect(403);
    s.api(&api, "POST", SWAP, approved.clone())
        .await
        .expect(403);
    for bad in [
        json!({"revision":current,"restore_revision":prior}),
        json!({"revision":current,"restore_revision":prior,"active":"false"}),
        swap("wrong", &prior, false),
        json!({"revision":current,"restore_revision":prior,"active":false,"unapproved":true}),
    ] {
        s.api(&a, "POST", SWAP, bad).await.expect(400);
    }
    db::set(
        &s.db(),
        "wpr_theme_backup:fieldnotes",
        "invalid test package",
    )
    .unwrap();
    let summary = s
        .api(&a, "GET", HISTORY, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(summary["invalid_previous"], true);
    assert_eq!(summary["current"]["revision"], current);
    assert!(summary["previous"].is_null());
    assert!(!summary.to_string().contains("invalid test package"));
    s.api(&a, "POST", SWAP, approved).await.expect(400);
    s.api(&a, "POST", "settings", json!({"language":"ja"}))
        .await
        .expect(200);
    let shell = s
        .request(&a, "GET", "/wp-admin/themes.php", &[], vec![])
        .await
        .expect(200)
        .text();
    for part in [
        "data-themes-catalog=",
        r#"id="panel" lang="ja""#,
        "前のバージョンに戻す",
    ] {
        assert!(shell.contains(part), "missing {part}");
    }
}

#[test]
fn cli_history_and_guards_do_not_consume_the_previous_build_on_a_stale_request() {
    let s = Site::new(true);
    let prior = install(&s, "1.0");
    let current = install(&s, "2.0");
    let invoke = |args: &[&str]| {
        themes::command(
            &s.db(),
            &args.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        )
    };
    invoke(&["history", "fieldnotes"]).unwrap();
    let approved = [
        "rollback",
        "fieldnotes",
        "--expect-revision",
        &current,
        "--restore-revision",
        &prior,
    ];
    assert!(invoke(&approved[..4]).is_err());
    assert!(
        invoke(&[
            "rollback",
            "fieldnotes",
            "--expect-revision",
            &current,
            "--restore-revision",
            &current
        ])
        .is_err()
    );
    invoke(&approved).unwrap();
    assert!(invoke(&approved).is_err());
    let saved = db::opt(&s.db(), "wpr_theme:fieldnotes", "").unwrap();
    assert_eq!(auth::digest(&saved), prior);
    db::set(&s.db(), "wpr_theme:fieldnotes", "damaged").unwrap();
    invoke(&["rollback", "fieldnotes"]).unwrap();
    assert_eq!(
        auth::digest(&db::opt(&s.db(), "wpr_theme:fieldnotes", "").unwrap()),
        current
    );
}
