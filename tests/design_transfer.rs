//! Native editor overlay: scopes intentionally narrower than the upstream ZIP.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, db, themes::Package};

const TRANSFER: &str = "site-design-imports/transfer";
const FRONT: &str = "templates/paper//front-page";
const HEADER: &str = "template-parts/paper//header";
const STYLE: &str = "global-styles/themes/paper";
const LAYOUT: &str = "  {{header}}<main>Newsroom {{content}}</main>{{footer}}\n";

async fn get(s: &Site, a: &Client, path: &str) -> Value {
    s.api(a, "GET", path, Value::Null).await.expect(200).json()
}

async fn write(s: &Site, a: &Client, path: &str, value: Value) -> Value {
    s.api(a, "POST", path, value).await.expect(200).json()
}

fn design(items: Value) -> String {
    json!({"format":"wordpress-rust/design-v1","theme":"paper","revision":"builtin-v1","overrides":items}).to_string()
}
fn apply(file: &str, review: &Value) -> Value {
    json!({"source":file,"apply":review["plan_sha256"]})
}
#[tokio::test]
async fn only_published_edits_move_between_sites_with_normal_history_and_restart() {
    let source = Site::new(true);
    let a = source.admin().await;
    let empty = get(&source, &a, TRANSFER).await;
    assert_eq!(empty["count"], 0);
    write(
        &source,
        &a,
        FRONT,
        json!({"version":0,"content":"<main>Old draft {{content}}</main>"}),
    )
    .await;
    write(&source, &a, FRONT, json!({"version":1,"content":LAYOUT})).await;
    write(
        &source,
        &a,
        HEADER,
        json!({"version":0,"content":"<header>Source heading {{siteTitle}}</header>"}),
    )
    .await;
    let style = get(&source, &a, STYLE).await;
    write(
        &source,
        &a,
        &format!("global-styles/{}", style["id"]),
        json!({"version":0,"styles":{"color":{"text":"#256789"}}}),
    )
    .await;
    source.api(&a,"POST",&format!("{FRONT}/autosaves"),json!({"version":2,"autosave_id":0,"content":"<main>Private scratch {{content}}</main>"})).await.expect(201);
    let response = get(&source, &a, TRANSFER).await;
    let raw = response["file"].as_str().unwrap();
    assert_eq!(response["count"], 3);
    assert_eq!(response["file_sha256"], auth::digest(raw));
    for excluded in [
        "Private scratch",
        "Old draft",
        "admin@example.test",
        "revision_history",
        "author",
        "modified",
    ] {
        assert!(!raw.contains(excluded));
    }
    let mut sink = Site::new(true);
    let b = sink.admin().await;
    write(
        &sink,
        &b,
        HEADER,
        json!({"version":0,"content":"<header>Prior heading</header>"}),
    )
    .await;
    write(
        &sink,
        &b,
        "template-parts/paper//footer",
        json!({"version":0,"content":"<footer>Keep local</footer>"}),
    )
    .await;
    sink.api(
        &b,
        "POST",
        &format!("{FRONT}/autosaves"),
        json!({"version":0,"autosave_id":0,"content":"<main>Dest scratch {{content}}</main>"}),
    )
    .await
    .expect(201);
    let review = write(&sink, &b, TRANSFER, json!({"source":raw})).await;
    assert_eq!(review["applied"], false);
    assert_eq!(review["changes"], 3);
    assert_eq!(review["entries"][1]["action"], "replace");
    assert_eq!(
        review["entries"][1]["previous"],
        "<header>Prior heading</header>"
    );
    assert!(
        review["entries"][2]["normalized"]
            .as_str()
            .unwrap()
            .contains("#256789")
    );
    assert!(!sink.visit("/").await.text().contains("Newsroom"));
    assert_eq!(get(&sink, &b, FRONT).await["version"], 0);
    let result = write(&sink, &b, TRANSFER, apply(raw, &review)).await;
    assert_eq!(result["applied"], true);
    sink.reset_server();
    let page = sink.visit("/").await.expect(200).text();
    for value in ["Newsroom", "Source heading", "Keep local", "site-style.css"] {
        assert!(page.contains(value), "{value}");
    }
    assert!(!page.contains("scratch"));
    assert!(
        sink.visit("/assets/site-style.css")
            .await
            .text()
            .contains("#256789")
    );
    assert_eq!(get(&sink, &b, FRONT).await["content"]["raw"], LAYOUT);
    let autosaves = get(&sink, &b, &format!("{FRONT}/autosaves")).await;
    assert_eq!(autosaves[0]["wpr_stale"], true);
    let history = get(&sink, &b, &format!("{HEADER}/revisions")).await;
    assert_eq!(
        history[0]["content"]["raw"],
        "<header>Prior heading</header>"
    );
    sink.api(&b, "POST", TRANSFER, apply(raw, &review))
        .await
        .expect(409);
    let again = write(&sink, &b, TRANSFER, json!({"source":raw})).await;
    assert_eq!(again["changes"], 0);
    write(&sink, &b, TRANSFER, apply(raw, &again)).await;
    assert_eq!(get(&sink, &b, HEADER).await["version"], 2);
    write(
        &sink,
        &b,
        &format!("{HEADER}/revisions/1/restore"),
        json!({"version":2}),
    )
    .await;
    assert!(sink.visit("/").await.text().contains("Prior heading"));
    assert_eq!(get(&source, &a, TRANSFER).await, response);
}

#[tokio::test]
async fn transfer_requires_admin_and_approval_binds_operator_file_and_destination() {
    let site = Site::new(true);
    let a = site.admin().await;
    let raw = design(json!([{"key":"front-page","source":LAYOUT}]));
    let review = write(&site, &a, TRANSFER, json!({"source":raw})).await;
    let other = Site::new(true);
    let owner = other.admin().await;
    other
        .api(&owner, "POST", TRANSFER, apply(&raw, &review))
        .await
        .expect(409);
    let g = Client::default();
    for role in ["editor", "administrator"] {
        let password = auth::random();
        site.api(&a,"POST","users",json!({"username":role,"email":format!("{role}@example.test"),"password":password,"roles":[role]})).await.expect(201);
        let actor = site.login(role, &password).await;
        if role == "editor" {
            for method in ["GET", "OPTIONS", "POST"] {
                let body = if method == "POST" {
                    apply(&raw, &review)
                } else {
                    Value::Null
                };
                site.api(&g, method, TRANSFER, body.clone())
                    .await
                    .expect(401);
                site.api(&actor, method, TRANSFER, body).await.expect(403);
            }
        } else {
            site.api(&actor, "POST", TRANSFER, apply(&raw, &review))
                .await
                .expect(409);
        }
    }
    let descriptor = site
        .api(&a, "OPTIONS", TRANSFER, Value::Null)
        .await
        .expect(200)
        .json();
    let index = get(&site, &a, "?context=help").await;
    assert_eq!(index["routes"][format!("/wp/v2/{TRANSFER}")], descriptor);
    site.api(&a, "POST", TRANSFER, apply(&(raw.clone() + " "), &review))
        .await
        .expect(409);
    assert_eq!(get(&site, &a, FRONT).await["version"], 0);
    write(
        &site,
        &a,
        FRONT,
        json!({"version":0,"content":"<main>New {{content}}</main>"}),
    )
    .await;
    site.api(&a, "POST", TRANSFER, apply(&raw, &review))
        .await
        .expect(409);
    assert!(site.visit("/").await.text().contains("New "));
}

#[tokio::test]
async fn strict_source_contract_and_failing_second_write_never_publish_a_partial_design() {
    let site = Site::new(true);
    let a = site.admin().await;
    let one = json!({"key":"front-page","source":LAYOUT});
    for items in [
        json!([]),
        json!([one, one]),
        json!([one,{"key":"unregistered","source":"unknown"}]),
        json!([one,{"key":"footer","source":"{{content}}"}]),
        json!([one,{"key":"header","source":"<header>Header</header>","unknown":true}]),
        json!([one,{"key":"header","source":"a".repeat(65_537)}]),
        json!([one,{"key":"global-styles","source":r#"{"settings":{},"styles":{"typography":{"fontSize":"75px"}}}"#}]),
        json!([one,{"key":"global-styles","source":"{}"}]),
    ] {
        site.api(&a, "POST", TRANSFER, json!({"source":design(items)}))
            .await
            .expect(400);
    }
    let file = design(json!([one,{"key":"header","source":"<header>Second</header>"}]));
    let review = write(&site, &a, TRANSFER, json!({"source":file})).await;
    // Disposable fixture only: make the *last* save fail after an earlier
    // override has been written in this transaction.
    db::set(
        &site.db(),
        "wpr_design_history:paper:header",
        "invalid-history",
    )
    .unwrap();
    site.api(&a, "POST", TRANSFER, apply(&file, &review))
        .await
        .expect(409);
    assert_eq!(get(&site, &a, FRONT).await["version"], 0);
    assert_eq!(get(&site, &a, HEADER).await["version"], 0);
    assert_eq!(get(&site, &a, TRANSFER).await["count"], 0);
}

#[tokio::test]
async fn external_theme_transfer_refuses_changed_or_fallback_builds() {
    let site = Site::new(true);
    let a = site.admin().await;
    let mut package = Package::parse(include_str!("../themes/dist/fieldnotes.wpr.json")).unwrap();
    let revision = package.install(&site.db(), false).unwrap();
    write(&site, &a, "settings", json!({"theme":"fieldnotes"})).await;
    write(
        &site,
        &a,
        "templates/fieldnotes//front-page",
        json!({"version":0,"content":LAYOUT}),
    )
    .await;
    let report = get(&site, &a, TRANSFER).await;
    assert_eq!(report["revision"], revision);
    let file = report["file"].as_str().unwrap();
    assert!(!file.contains("script"));
    let reviewed = write(&site, &a, TRANSFER, json!({"source":file})).await;
    package.version = "2.0.0-transfer".into();
    package.install(&site.db(), true).unwrap();
    site.api(&a, "POST", TRANSFER, apply(file, &reviewed))
        .await
        .expect(409);
    site.api(&a, "POST", TRANSFER, json!({"source":file}))
        .await
        .expect(409);
    db::set(&site.db(), "stylesheet", "missing-theme").unwrap();
    site.api(&a, "GET", TRANSFER, Value::Null).await.expect(409);
}
