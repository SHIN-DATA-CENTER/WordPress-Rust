mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use std::{fs, process::Command};
use wordpress_rust::extensions;

const LIBRARY: &[u8] = include_bytes!("../docs/examples/library.json");

fn run(site: &Site, args: &[&str], success: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .arg("plugin")
        .args(args)
        .env("WP_ORIGIN", BASE)
        .env("WP_SITE", "")
        .env("WP_DATA_DIR", site.temp.path())
        .output()
        .unwrap();
    assert_eq!(
        out.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    if !success {
        assert!(out.stdout.is_empty());
        return Value::Null;
    }
    serde_json::from_slice(&out.stdout).unwrap()
}
fn history(s: &Site) -> Value {
    run(s, &["history", "library"], true)
}
fn candidate() -> Value {
    let mut m: Value = serde_json::from_slice(LIBRARY).unwrap();
    m["version"] = json!("1.3.0");
    m["blocks"]["library/book-number"]["template"] = json!("Book ref {{meta:isbn}}");
    m["fields"]["book"]["isbn"]["label"] = json!("Book reference");
    m
}
fn hash(plan: &Value) -> &str {
    let value = plan["plan_sha256"].as_str().unwrap();
    assert_eq!(value.len(), 64);
    value
}
#[tokio::test]
async fn reviewed_replacement_survives_restart_preserves_data_and_has_reversible_history() {
    let mut s = Site::new(true);
    extensions::install(&s.db(), LIBRARY).unwrap();
    let a = s.admin().await;
    run(&s, &["activate", "library"], true);
    let raw = "<!-- wp:library/book-number /-->";
    let record=s.api(&a,"POST","book",json!({"title":"Stories","content":raw,"status":"publish","meta":{"isbn":"ABC","review_score":73.456}})).await.expect(201).json();
    let route = format!("book/{}?context=edit", record["id"]);
    let before = history(&s);
    assert_eq!(before["active"], true);
    assert!(before["previous"].is_null());
    run(&s, &["rollback", "library"], false);
    let path = s.temp.path().join("candidate.json");
    let file = path.to_str().unwrap();
    fs::write(file, candidate().to_string()).unwrap();
    let plan = run(&s, &["update", "library", file], true);
    assert_eq!(plan["dry_run"], true);
    assert_eq!(plan["would_change"], true);
    assert_eq!(plan["from"]["version"], before["current"]["version"]);
    assert_eq!(plan["to"]["version"], "1.3.0");
    assert_eq!(plan["applied"], false);
    assert!(!plan.to_string().contains("73.456"));
    assert_eq!(history(&s), before);
    assert!(
        s.visit("/book/stories/")
            .await
            .expect(200)
            .text()
            .contains("ISBN: ABC")
    );
    run(
        &s,
        &["update", "library", file, "--apply", &"0".repeat(64)],
        false,
    );
    let apply = ["update", "library", file, "--apply", hash(&plan)];
    let mut changed = candidate();
    changed["blocks"]["library/book-number"]["template"] = json!("Edited after review");
    fs::write(file, changed.to_string()).unwrap();
    run(&s, &apply, false);
    assert_eq!(history(&s), before);
    fs::write(file, candidate().to_string()).unwrap();
    run(&s, &["deactivate", "library"], true);
    run(&s, &apply, false);
    run(&s, &["activate", "library"], true);
    assert_eq!(run(&s, &apply, true)["applied"], true);
    s.reset_server();
    let updated = history(&s);
    assert_eq!(updated["previous"], before["current"]);
    assert_eq!(updated["current"], plan["proposed"]);
    assert_eq!(updated["active"], true);
    let page = s.visit("/book/stories/").await.expect(200).text();
    assert!(
        page.contains("Book ref ABC") && !page.contains("73.456"),
        "{page}"
    );
    let after = s
        .api(&a, "GET", &route, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(after["content"]["raw"], raw);
    assert_eq!(after["meta"], record["meta"]);
    assert_eq!(after["version"], record["version"]);
    let noop = run(&s, &["update", "library", file, "--dry-run"], true);
    assert_eq!(noop["would_change"], false);
    assert_eq!(
        run(
            &s,
            &["update", "library", file, "--apply", hash(&noop)],
            true
        )["applied"],
        false
    );
    assert_eq!(history(&s), updated);
    run(&s, &apply, false);
    let swap = run(&s, &["rollback", "library"], true);
    assert_eq!(swap["proposed"], before["current"]);
    assert_eq!(history(&s), updated);
    let back = ["rollback", "library", "--apply", hash(&swap)];
    run(&s, &back, true);
    assert_eq!(history(&s)["previous"], updated["current"]);
    assert!(
        s.visit("/book/stories/")
            .await
            .expect(200)
            .text()
            .contains("ISBN: ABC")
    );
    run(&s, &back, false);
    let redo = run(&s, &["rollback", "library"], true);
    run(&s, &["rollback", "library", "--apply", hash(&redo)], true);
    assert_eq!(history(&s), updated);
}
#[test]
fn storage_fields_visibility_and_routes_are_frozen_and_inactive_plugins_stay_inactive() {
    let s = Site::new(true);
    extensions::install(&s.db(), LIBRARY).unwrap();
    let before = history(&s);
    let path = s.temp.path().join("candidate.json");
    let file = path.to_str().unwrap();
    for (key, value) in [
        ("/id", json!("another")),
        ("/fields/book/review_score/public", json!(true)),
        ("/fields/book/isbn/display", json!(false)),
        ("/fields/book/isbn/type", json!("integer")),
        ("/fields", json!({})),
        ("/taxonomies/genre/types", json!(["post"])),
        ("/taxonomies/genre/hierarchical", json!(false)),
        ("/post_types", json!({"book":"Books","novel":"Novels"})),
        (
            "/blocks/library~1book-number/template",
            json!("{{meta:review_score}}"),
        ),
    ] {
        let mut m = candidate();
        // Private fields omit their default false public flag in the fixture.
        m["fields"]["book"]["review_score"]["public"] = json!(false);
        *m.pointer_mut(key).unwrap() = value;
        fs::write(file, m.to_string()).unwrap();
        run(&s, &["update", "library", file], false);
        assert_eq!(before, history(&s));
    }
    fs::write(file, candidate().to_string()).unwrap();
    let plan = run(&s, &["update", "library", file], true);
    run(
        &s,
        &["update", "library", file, "--apply", hash(&plan)],
        true,
    );
    let new = history(&s);
    assert_eq!(new["active"], false);
    assert_eq!(new["previous"], before["current"]);
    assert_eq!(new["current"]["version"], "1.3.0");
    assert!(
        extensions::Registry::load(&s.db())
            .unwrap()
            .types
            .is_empty()
    );
}
#[test]
fn restoration_revalidates_the_full_registry_and_never_displaces_a_new_tag_owner() {
    let s = Site::new(true);
    extensions::install(&s.db(), LIBRARY).unwrap();
    let mut m = candidate();
    m["shortcodes"]
        .as_object_mut()
        .unwrap()
        .remove("reading_source");
    let path = s.temp.path().join("candidate.json");
    let file = path.to_str().unwrap();
    fs::write(file, m.to_string()).unwrap();
    let plan = run(&s, &["update", "library", file], true);
    run(
        &s,
        &["update", "library", file, "--apply", hash(&plan)],
        true,
    );
    let back = run(&s, &["rollback", "library"], true);
    let other = json!({"api_version":1,"name":"Articles","id":"articles","version":"1","shortcodes":{"reading_source":{"post_type":"post","template":"Article: {{title}}"}}});
    extensions::install(&s.db(), other.to_string().as_bytes()).unwrap();
    let prior = history(&s);
    run(&s, &["rollback", "library", "--apply", hash(&back)], false);
    run(&s, &["rollback", "library"], false);
    assert_eq!(history(&s), prior);
    assert_eq!(run(&s, &["list"], true).as_array().unwrap().len(), 2);
}
