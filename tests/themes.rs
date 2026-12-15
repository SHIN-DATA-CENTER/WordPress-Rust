mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{
    db,
    themes::{self, Package},
};
const TS: &str = include_str!("../themes/dist/fieldnotes.wpr.json");
const JS: &str = include_str!("../themes/dist/afterhours.wpr.json");

fn module(html: &str) -> &str {
    html.split("data-theme-module=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
}
#[tokio::test]
async fn theme_activation_public_render_persistence_and_recovery() {
    let mut site = Site::new(false);
    let admin = site.admin().await;
    let db = site.db();
    let t = Package::parse(TS).unwrap();
    let revision = t.install(&db, false).unwrap();
    assert!(t.install(&db, false).is_err());
    Package::parse(JS).unwrap().install(&db, false).unwrap();
    assert_eq!(themes::catalog(&db).unwrap().len(), 4);
    assert!(site.visit("/").await.text().contains("site paper"));
    site.api(
        &Client::default(),
        "POST",
        "settings",
        json!({"theme":"fieldnotes"}),
    )
    .await
    .expect(401);
    site.api(&admin, "POST", "settings", json!({"theme":"fieldnotes"}))
        .await
        .expect(200);
    let first = site.visit("/").await;
    first.expect(200);
    let page = first.text();
    assert!(
        page.contains("THE JOURNAL")
            && page.contains("Hello world!")
            && page.contains("Testing &amp; Notes")
    );
    assert!(
        page.contains("assets/theme-runtime.js")
            && page.contains("style.css")
            && page.contains("data-view=\"front\"")
    );
    assert!(
        first.headers["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("script-src 'self'")
    );
    let original = module(&page);
    assert_eq!(
        original,
        format!("/assets/themes/fieldnotes/{revision}/theme.js")
    );
    let script = site.visit(original).await;
    assert!(script.expect(200).text().contains("export function mount"));
    assert!(
        script.headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/javascript")
    );
    let style = site.visit(&original.replace("theme.js", "style.css")).await;
    assert!(style.expect(200).text().contains("field-mast"));
    assert!(
        style.headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/css")
    );
    site.visit(&original.replace("theme.js", "other.js"))
        .await
        .expect(404);
    site.visit(&original.replace(&revision, "stale"))
        .await
        .expect(404);
    assert!(
        site.visit("/hello-world/")
            .await
            .text()
            .contains("FIELD NOTES")
    );
    assert!(
        site.visit("/assets/theme-runtime.js")
            .await
            .expect(200)
            .text()
            .contains("await mount(context)")
    );
    assert!(
        !site
            .request(&admin, "GET", "/wp-admin/", &[], vec![])
            .await
            .text()
            .contains("theme-runtime.js")
    );
    site.reset_server();
    assert!(site.visit("/").await.text().contains("THE JOURNAL"));
    site.api(&admin, "POST", "settings", json!({"theme":"afterhours"}))
        .await
        .expect(200);
    assert!(
        site.visit("/hello-world/")
            .await
            .text()
            .contains("LONG READ")
    );
    site.visit(original).await.expect(404);
    let mut update: Value = serde_json::from_str(JS).unwrap();
    update["version"] = json!("1.1.1");
    Package::parse(&update.to_string())
        .unwrap()
        .install(&db, true)
        .unwrap();
    assert_eq!(
        themes::catalog(&db)
            .unwrap()
            .iter()
            .find(|p| p["stylesheet"] == "afterhours")
            .unwrap()["version"],
        "1.1.1"
    );
    themes::rollback(&db, "afterhours").unwrap();
    assert_eq!(
        themes::catalog(&db)
            .unwrap()
            .iter()
            .find(|p| p["stylesheet"] == "afterhours")
            .unwrap()["version"],
        "1.1.0"
    );
    assert!(themes::activate(&db, "not-installed").is_err());
    assert_eq!(themes::active(&db).unwrap().slug, "afterhours");
    db::set(&db, "wpr_theme:afterhours", "malformed").unwrap();
    assert_eq!(themes::active(&db).unwrap().slug, "paper");
    assert!(
        !site
            .visit("/")
            .await
            .expect(200)
            .text()
            .contains("theme-runtime.js")
    );
    themes::activate(&db, "midnight").unwrap();
    assert!(site.visit("/").await.text().contains("site midnight"));
    themes::activate(&db, "paper").unwrap();
}
#[test]
fn theme_contract_validates_versions_slots_and_asset_identity() {
    let good: Value = serde_json::from_str(TS).unwrap();
    Package::parse(TS).unwrap();
    Package::parse(JS).unwrap();
    for (key, bad) in [
        ("apiVersion", json!(2)),
        ("slug", json!("../other")),
        ("slug", json!("midnight")),
        ("templates", json!({"index":"no body"})),
        ("templates", json!({"index":"{{content}}{{content}}"})),
        (
            "templates",
            json!({"index":"<div class=\"{{content}}\"></div>"}),
        ),
        ("templates", json!({"index":"<script></script>{{content}}"})),
        ("unexpected", json!(true)),
    ] {
        let mut p = good.clone();
        p[key] = bad;
        assert!(Package::parse(&p.to_string()).is_err(), "{key}");
    }
}
#[test]
fn cli_install_activate_and_restore_a_builtin() {
    let site = Site::new(true);
    let file = site.temp.path().join("sample.wpr.json");
    std::fs::write(&file, TS).unwrap();
    let run = |args: &[&str]| {
        let r = std::process::Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
            .env("WP_DATA_DIR", site.temp.path())
            .env_remove("WP_SITE")
            .env_remove("WP_SETUP_KEY")
            .arg("theme")
            .args(args)
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        String::from_utf8(r.stdout).unwrap()
    };
    run(&["check", file.to_str().unwrap()]);
    run(&["install", file.to_str().unwrap()]);
    run(&["activate", "fieldnotes"]);
    assert!(run(&["list"]).contains("fieldnotes\t1.1.0\tactive"));
    run(&["activate", "paper"]);
    assert!(run(&["list"]).contains("paper\t0.1.0\tactive"));
}
