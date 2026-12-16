mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const SOURCE: &str = include_str!("fixtures/editor-mixed.html");

#[tokio::test]
async fn raw_syntax_survives_working_copy_revision_and_reopen_for_the_entire_pinned_inventory() {
    let mut site = Site::new(true);
    let user = site.admin().await;
    let assets = site
        .request(&user, "GET", "/wp-admin/editor.js", &[], vec![])
        .await;
    assert!(assets.expect(200).text().contains("window.wprOutline"));
    let kinds = site
        .api(&user, "GET", "block-types/core?_fields=name", Value::Null)
        .await
        .expect(200)
        .json();
    let expected = kinds
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap().strip_prefix("core/").unwrap())
        .collect::<BTreeSet<_>>();
    let actual = SOURCE
        .lines()
        .filter(|line| line.contains(r#""name":"Probe "#))
        .map(|line| {
            line.strip_prefix("<!-- wp:")
                .unwrap()
                .split(' ')
                .next()
                .unwrap()
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(expected.len(), 115);
    assert_eq!(actual, expected);
    let first = site
        .api(
            &user,
            "POST",
            "posts",
            json!({"title":"Draft block syntax","content":SOURCE,"status":"draft"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(first["content"]["raw"], SOURCE);
    let item = format!("posts/{}", first["id"]);
    site.api(&Client::default(), "GET", &item, Value::Null)
        .await
        .expect(404);
    let edited = SOURCE.replace("Before edit 📘", "After edit 📚");
    let copy = site
        .api(
            &user,
            "POST",
            &format!("{item}/autosaves"),
            json!({"version":first["version"],"autosave_id":0,"content":edited}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(copy["content"]["raw"], edited);
    site.api(
        &user,
        "POST",
        &item,
        json!({"version":first["version"],"autosave_id":0,"content":"stale copy"}),
    )
    .await
    .expect(409);
    let saved = site
        .api(
            &user,
            "POST",
            &item,
            json!({"version":first["version"],"autosave_id":copy["id"],"content":edited}),
        )
        .await
        .expect(200)
        .json();
    site.api(
        &user,
        "POST",
        &item,
        json!({"version":first["version"],"content":"stale document"}),
    )
    .await
    .expect(409);
    site.reset_server();
    let current = site
        .api(&user, "GET", &format!("{item}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(current["content"]["raw"], edited);
    assert_eq!(current["version"], saved["version"]);
    assert_eq!(
        site.api(&user, "GET", &format!("{item}/autosaves"), Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    let history = site
        .api(&user, "GET", &format!("{item}/revisions"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(history[0]["content"]["raw"], SOURCE);
    let restore = format!("{item}/revisions/{}/restore", history[0]["id"]);
    let restored = site
        .api(&user, "POST", &restore, json!({"version":saved["version"]}))
        .await
        .expect(200)
        .json();
    assert_eq!(restored["content"]["raw"], SOURCE);
    assert_eq!(restored["status"], "draft");
}

#[tokio::test]
async fn structured_cases_preserve_inner_markup_and_revisions_after_server_restart() {
    let cases: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("fixtures/editor-cases-72.json")).unwrap();
    assert_eq!(cases.len(), 18);
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let mut batch = Vec::new();
    let mut present = BTreeSet::new();
    for (title, source) in &cases {
        for rest in source.split("<!-- wp:").skip(1) {
            let name = rest.split_ascii_whitespace().next().unwrap();
            if !name.contains('/') {
                present.insert(format!("core/{name}"));
            }
        }
        let draft = site
            .api(
                &admin,
                "POST",
                "posts",
                json!({"title":title,"content":source,"status":"draft"}),
            )
            .await
            .expect(201)
            .json();
        assert_eq!(draft["content"]["raw"], *source, "{title}");
        let item = format!("posts/{}", draft["id"]);
        let edited = source.replacen("Edit this paragraph.", "編集中 🏔", 1);
        assert_ne!(*source, edited);
        let saved = site
            .api(
                &admin,
                "POST",
                &item,
                json!({"version":draft["version"],"content":edited}),
            )
            .await
            .expect(200)
            .json();
        assert_eq!(saved["content"]["raw"], edited, "{title}");
        batch.push((title, source, item, edited, saved["version"].clone()));
    }
    let kinds = site
        .api(&admin, "GET", "block-types/core?_fields=name", Value::Null)
        .await
        .expect(200)
        .json();
    let expected = kinds
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect::<BTreeSet<_>>();
    assert_eq!(present.len(), 115);
    assert_eq!(present, expected);
    site.reset_server();
    for (title, source, item, edited, version) in batch {
        site.api(&Client::default(), "GET", &item, Value::Null)
            .await
            .expect(404);
        let reopened = site
            .api(&admin, "GET", &format!("{item}?context=edit"), Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(reopened["content"]["raw"], edited, "{title}");
        assert_eq!(reopened["version"], version);
        let revisions = site
            .api(&admin, "GET", &format!("{item}/revisions"), Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(revisions[0]["content"]["raw"], *source, "{title}");
        let restore = format!("{item}/revisions/{}/restore", revisions[0]["id"]);
        let restored = site
            .api(&admin, "POST", &restore, json!({"version":version}))
            .await
            .expect(200)
            .json();
        assert_eq!(restored["content"]["raw"], *source, "{title}");
        assert_eq!(restored["status"], "draft");
    }
}
