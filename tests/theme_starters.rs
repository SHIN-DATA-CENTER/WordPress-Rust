mod common;
use common::Site;
use serde_json::{Value, json};
use std::{fs, path::Path};
use wordpress_rust::{
    theme_convert::{Options, analyze},
    themes::{self, Package},
};

const TS: &str = include_str!("../themes/dist/fieldnotes.wpr.json");
const JS: &str = include_str!("../themes/dist/afterhours.wpr.json");
const LIST: &str = "block-patterns/patterns";
const GROUPS: &str = "block-patterns/categories";

fn install(site: &Site, raw: &str) {
    let p = Package::parse(raw).unwrap();
    p.install(&site.db(), false).unwrap();
    themes::activate(&site.db(), &p.slug).unwrap();
}
fn content(site: &Site, body: &str) {
    assert_eq!(site.db().execute("UPDATE wp_posts SET post_content=? WHERE post_name='hello-world' AND post_type='post'",[body]).unwrap(),1);
}
fn reference(name: &str) -> String {
    format!(r#"<!-- wp:pattern {{"slug":"{name}"}} /-->"#)
}

#[tokio::test]
async fn references_follow_the_active_theme_but_inserted_copies_survive_switches() {
    let mut site = Site::new(false);
    let admin = site.admin().await;
    install(&site, TS);
    site.reset_server();
    let entries = site
        .api(&admin, "GET", LIST, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(entries.as_array().unwrap().len(), 7);
    let field = &entries[6];
    assert_eq!(field["name"], "fieldnotes/field-report");
    assert_eq!(field["source"], "theme");
    assert_eq!(field["categories"], json!(["text"]));
    assert_eq!(
        site.api(&admin, "GET", GROUPS, Value::Null)
            .await
            .expect(200)
            .json()[1]["name"],
        "text"
    );
    let copy = field["content"].as_str().unwrap();
    assert!(copy.contains("<!-- wp:paragraph -->") && copy.contains("<!-- wp:separator -->"));
    let refs = format!(
        "{}\n{}",
        reference("fieldnotes/field-report"),
        reference("afterhours/late-notes")
    );
    content(&site, &refs);
    let text = site.visit("/hello-world/").await.expect(200).text();
    assert!(text.contains("Observation") && !text.contains("After dark"));
    install(&site, JS);
    let text = site.visit("/hello-world/").await.expect(200).text();
    assert!(!text.contains("Observation") && text.contains("After dark"));
    let projected = site
        .api(
            &admin,
            "GET",
            "block-patterns/patterns?_fields=name",
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(projected[6], json!({"name":"afterhours/late-notes"}));
    themes::activate(&site.db(), "paper").unwrap();
    assert_eq!(
        site.api(&admin, "GET", GROUPS, Value::Null)
            .await
            .expect(200)
            .json()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let text = site.visit("/hello-world/").await.expect(200).text();
    assert!(!text.contains("Observation") && !text.contains("After dark"));
    content(&site, copy);
    assert!(
        site.visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("Observation")
    );
}

#[test]
fn theme_starters_allow_only_bounded_typed_plain_text() {
    let base: Value = serde_json::from_str(TS).unwrap();
    let mut spec = base.clone();
    let example = &base["patterns"][0];
    for entries in [
        json!([example, example]),
        json!(vec![example; 25]),
        json!([{"slug":"bad/slug","title":"Test","blocks":example["blocks"]}]),
        json!([{"slug":"brief","title":"Test","blocks":[]}]),
    ] {
        spec["patterns"] = entries;
        assert!(Package::parse(&spec.to_string()).is_err());
    }
    spec = base.clone();
    spec["slug"] = json!("core");
    assert!(Package::parse(&spec.to_string()).is_err());
    spec = base.clone();
    for invalid in [
        json!([{"type":"heading","level":0,"text":"Test"}]),
        json!([{"type":"heading","level":7,"text":"Test"}]),
        json!([{"type":"separator"}]),
        json!([{"type":"button","text":"Go","href":"//outside.example.test"}]),
        json!([{"type":"button","text":"Go","href":"/../other"}]),
        json!([{"type":"button","text":"Go","href":"https://outside.example.test/"}]),
        json!([{"type":"link","text":"Open","href":""}]),
        json!([{"type":"link","text":"Open","href":"/page?key=value"}]),
        json!([{"type":"details","summary":"","text":"Body"}]),
        json!([{"type":"details","summary":"Title","text":"[gallery]"}]),
        json!([{"type":"details","summary":"Title","text":"Body","open":"yes"}]),
        json!([{"type":"paragraph","text":"<b>no</b>"}]),
        json!([{"type":"paragraph","text":"[gallery]"}]),
        json!([{"type":"paragraph","text":"{{siteTitle}}"}]),
        json!([{"type":"paragraph","text":"ok","html":"other"}]),
        json!([{"type":"paragraph","text":"a".repeat(2049)}]),
        json!([{"type":"html","text":"A"}]),
        json!(vec![json!({"type":"paragraph","text":"A"}); 33]),
        json!(vec![
            json!({"type":"paragraph","text":"&".repeat(2048)});
            12
        ]),
    ] {
        spec["patterns"][0]["blocks"] = invalid;
        assert!(Package::parse(&spec.to_string()).is_err());
    }
    spec["patterns"][0]["blocks"] = json!([{"type":"heading","level":3,"text":"日本語 & English"}]);
    Package::parse(&spec.to_string()).unwrap();
}

#[tokio::test]
async fn official_faq_patterns_turn_into_editable_blocks_in_the_converted_themes() {
    let site = Site::new(false);
    let admin = site.admin().await;
    for (name, slug, headline, javascript) in [
        ("ipsum", "text-faqs", "Frequently Asked Questions", false),
        ("twentytwentyfour", "text-faq", "FAQs", false),
        (
            "twentytwentyfive",
            "text-faqs",
            "Frequently Asked Questions",
            true,
        ),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("wp-content/themes")
            .join(name);
        let result = analyze(
            &path,
            &Options {
                starter_patterns: true,
                javascript,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.report.installable && result.report.partial);
        let registered = format!("{}/{slug}", result.report.slug);
        assert_eq!(
            result
                .report
                .starter_patterns
                .get(&format!("{name}/{slug}")),
            Some(&registered),
            "{:?}",
            result
                .report
                .excluded_starter_patterns
                .get(&format!("patterns/{slug}.php"))
        );
        assert!(!result.report.excluded_starter_patterns.is_empty());
        assert!(!result.source.contains("<?php") && !result.package.contains("<?php"));
        install(&site, &result.package);
        let entries = site
            .api(&admin, "GET", LIST, Value::Null)
            .await
            .expect(200)
            .json();
        let item = entries
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == registered)
            .unwrap();
        let body = item["content"].as_str().unwrap();
        assert!(body.contains(headline) && body.contains("<!-- wp:paragraph -->"));
        if name == "twentytwentyfour" {
            assert!(body.contains("like to get to meet fellow architects"));
        }
        content(&site, &reference(&registered));
        let html = site.visit("/hello-world/").await.expect(200).text();
        assert!(html.contains(headline) && !html.contains("esc_html_x("));
        if name == "ipsum" {
            assert_eq!(body.matches("<!-- wp:details").count(), 4);
            assert_eq!(body.matches(r#""showContent":true"#).count(), 1);
            assert!(html.contains("<summary>Who writes here?</summary>"));
            assert!(html.contains("A teacher in Porto."));
            assert_eq!(
                html.matches("<details class=\"wp-block-details\"").count(),
                4
            );
            assert_eq!(
                html.matches("<details class=\"wp-block-details\" open")
                    .count(),
                1
            );
        }
    }
}

#[tokio::test]
async fn local_links_are_escaped_and_source_placeholders_stay_unassigned() {
    let site = Site::new(false);
    let mut theme: Value = serde_json::from_str(TS).unwrap();
    theme["patterns"][0]["blocks"] = json!([
        {"type":"link","text":"Research & notes","href":"/notes/#index"},
        {"type":"button","text":"Get started","href":"/contact/"},
        {"type":"button","text":"Learn more"},
    ]);
    install(&site, &theme.to_string());
    content(&site, &reference("fieldnotes/field-report"));
    let html = site.visit("/hello-world/").await.expect(200).text();
    assert!(html.contains(r#"href="/notes/#index""#) && html.contains("Research &amp; notes"));
    assert!(html.contains(r#"href="/contact/""#) && html.contains("Get started"));
    let placeholder = html
        .split_once("Learn more</a>")
        .unwrap()
        .0
        .rsplit_once("<a ")
        .unwrap()
        .1;
    assert!(!placeholder.contains("href="));
    assert!(placeholder.contains("wp-block-button__link"));
}

#[tokio::test]
async fn explicit_source_namespace_preserves_existing_references_without_editing_the_post() {
    let site = Site::new(false);
    let original = reference("ipsum/text-faqs");
    content(&site, &original);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("wp-content/themes/ipsum");
    let converted = analyze(
        &path,
        &Options {
            starter_patterns: true,
            requested_slug: Some("ipsum".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        converted.report.starter_patterns["ipsum/text-faqs"],
        "ipsum/text-faqs"
    );
    install(&site, &converted.package);
    let html = site.visit("/hello-world/").await.expect(200).text();
    assert!(html.contains("<summary>Who writes here?</summary>"));
    themes::activate(&site.db(), "paper").unwrap();
    assert!(
        !site
            .visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("<summary>Who writes here?</summary>")
    );
    assert_eq!(
        wordpress_rust::posts::by_id(&site.db(), 1).unwrap().content,
        original
    );
}

#[tokio::test]
async fn local_search_starters_survive_conversion_activation_and_pattern_copy() {
    for (name, slug, hint, heading) in [
        (
            "ipsum",
            "cta-search",
            "A word you remember…",
            "Find the post you half-remember.",
        ),
        (
            "twentytwentyfive",
            "cta-heading-search",
            "Type here...",
            "What are you looking for?",
        ),
    ] {
        let mut site = Site::new(false);
        let actor = site.admin().await;
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("wp-content/themes")
            .join(name);
        let result = analyze(
            &path,
            &Options {
                starter_patterns: true,
                ..Default::default()
            },
        )
        .unwrap();
        let qualified = format!("{}/{slug}", result.report.slug);
        assert_eq!(
            result
                .report
                .starter_patterns
                .get(&format!("{name}/{slug}")),
            Some(&qualified)
        );
        install(&site, &result.package);
        site.reset_server();
        let index = site
            .api(&actor, "GET", LIST, Value::Null)
            .await
            .expect(200)
            .json();
        let item = index
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == qualified)
            .unwrap();
        let copied = item["content"].as_str().unwrap();
        assert!(
            copied.contains("<!-- wp:search ")
                && !copied.contains("<form")
                && !copied.contains("<?php")
        );
        content(&site, &reference(&qualified));
        let page = site.visit("/hello-world/").await.expect(200).text();
        assert!(page.contains(heading) && page.contains(hint));
        let article = site
            .visit("/wp-json/wp/v2/posts/1")
            .await
            .expect(200)
            .json();
        let rendered = article["content"]["rendered"].as_str().unwrap();
        assert!(rendered.contains(hint) && rendered.contains("wpr-screen-reader"));
        assert!(rendered.contains(r#"method="get" action="/" role="search""#));
        if name == "ipsum" {
            assert!(rendered.contains(r#"aria-label="Posts""#));
        }
        themes::activate(&site.db(), "paper").unwrap();
        assert!(
            !site
                .visit("/hello-world/")
                .await
                .expect(200)
                .text()
                .contains(hint)
        );
        content(&site, copied);
        site.reset_server();
        assert!(
            site.visit("/hello-world/")
                .await
                .expect(200)
                .text()
                .contains(hint)
        );
        assert!(
            site.visit("/?s=Hello")
                .await
                .expect(200)
                .text()
                .contains("Hello world!")
        );
    }
}

#[tokio::test]
async fn search_starter_fields_are_closed_and_markers_stay_parseable() {
    let mut spec: Value = serde_json::from_str(TS).unwrap();
    let base = json!({"type":"search","placeholder":"近く -- A & B","label":"件名","buttonText":"対象",
        "tagName":"search","ariaLabel":"Search \"books\" & news","buttonUseIcon":true});
    spec["patterns"][0]["blocks"] = json!([base]);
    let site = Site::new(false);
    let admin = site.admin().await;
    install(&site, &spec.to_string());
    let items = site
        .api(&admin, "GET", LIST, Value::Null)
        .await
        .expect(200)
        .json();
    let text = items
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["source"] == "theme")
        .unwrap()["content"]
        .as_str()
        .unwrap();
    assert!(text.contains(r#"\u002d\u002d"#) && text.contains(r#"\u0026"#));
    content(&site, text);
    let page = site.visit("/hello-world/").await.expect(200).text();
    assert!(page.contains(r#"<search class="wp-block-search" aria-label="Search &quot;books&quot; &amp; news"><form method="get" action="/">"#));
    assert!(page.contains("近く -- A &amp; B") && page.contains(r#"aria-label="対象""#));
    for (key, value) in [
        ("action", json!("/elsewhere")),
        ("query", json!({"post_type":"page"})),
        ("tagName", json!("section")),
        ("showLabel", json!("true")),
        ("buttonPosition", json!("no-button")),
        ("label", json!("x".repeat(161))),
        ("placeholder", json!("<b>format</b>")),
    ] {
        let mut invalid = spec.clone();
        invalid["patterns"][0]["blocks"][0][key] = value;
        assert!(Package::parse(&invalid.to_string()).is_err(), "{key}");
    }
}

#[test]
fn conversion_is_opt_in_and_excludes_restricted_or_unrepresentable_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("templates")).unwrap();
    fs::create_dir(root.join("patterns")).unwrap();
    fs::write(
        root.join("templates/index.html"),
        "<!-- wp:post-content /-->",
    )
    .unwrap();
    fs::write(
        root.join("style.css"),
        "/*\nTheme Name: Press\nText Domain: press\nLicense: GPL-2.0-or-later\n*/",
    )
    .unwrap();
    for (name, header, body) in [
        (
            "intro",
            "",
            "<!-- wp:heading --><h3>A &amp; B</h3><!-- /wp:heading --><!-- wp:paragraph --><p><?php esc_html_e( 'An observer\\'s log', 'press' ); ?></p><!-- /wp:paragraph -->",
        ),
        (
            "search-option",
            "",
            r#"<!-- wp:search {"label":"Local","query":{"post_type":"page"}} /-->"#,
        ),
        (
            "search-marker",
            "",
            r#"<!-- wp:search {"label":"wpr-theme-local&#58;icons"} /-->"#,
        ),
        (
            "search-child",
            "",
            r#"<!-- wp:search {"label":"Local"} --><p>Child</p><!-- /wp:search -->"#,
        ),
        (
            "hidden",
            "Inserter: no",
            "<!-- wp:paragraph --><p>Hello</p><!-- /wp:paragraph -->",
        ),
        (
            "limited",
            "Post Types: page",
            "<!-- wp:paragraph --><p>Hello</p><!-- /wp:paragraph -->",
        ),
        (
            "callback",
            "",
            "<!-- wp:paragraph --><p><?php echo get_the_title(); ?></p><!-- /wp:paragraph -->",
        ),
        (
            "widget",
            "",
            "<!-- wp:paragraph --><p><a href=\"https://other.example.test/\">Elsewhere</a></p><!-- /wp:paragraph -->",
        ),
        (
            "bound",
            "",
            r#"<!-- wp:paragraph {"metadata":{"bindings":{"content":{"source":"core/post-meta"}}}} --><p>Value</p><!-- /wp:paragraph -->"#,
        ),
        (
            "empty",
            "",
            "<!-- wp:paragraph --><p> </p><!-- /wp:paragraph -->",
        ),
    ] {
        let file = root.join("patterns").join(format!("{name}.php"));
        fs::write(
            file,
            format!(
                "<?php\n/**\n * Title: Title\n * Slug: press/{name}\n * {header}\n */\n?>\n{body}"
            ),
        )
        .unwrap();
    }
    let previous = analyze(root, &Options::default()).unwrap();
    assert!(previous.report.starter_patterns.is_empty());
    assert!(previous.report.excluded_starter_patterns.is_empty());
    let result = analyze(
        root,
        &Options {
            starter_patterns: true,
            dry_run: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(result.report.dry_run && result.report.partial && result.report.installable);
    assert_eq!(result.report.starter_patterns.len(), 1);
    let skipped = result.report.excluded_starter_patterns;
    assert_eq!(skipped.len(), 9);
    assert_eq!(
        skipped["patterns/search-option.php"],
        "unsupported search fields"
    );
    assert_eq!(
        skipped["patterns/search-child.php"],
        "unsupported HTML or block"
    );
    assert_eq!(
        skipped["patterns/search-marker.php"],
        "unsupported HTML or block"
    );
    assert_eq!(skipped["patterns/hidden.php"], "hidden pattern");
    assert_eq!(skipped["patterns/limited.php"], "restricted pattern");
    assert_eq!(skipped["patterns/callback.php"], "dynamic PHP or binding");
    assert_eq!(skipped["patterns/bound.php"], "dynamic PHP or binding");
    let spec: Value = serde_json::from_str(&result.package).unwrap();
    assert_eq!(
        spec["patterns"][0]["blocks"],
        json!([{"type":"heading","level":3,"text":"A & B"},{"type":"paragraph","text":"An observer's log"}])
    );
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
}
