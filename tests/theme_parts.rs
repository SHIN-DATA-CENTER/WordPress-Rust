mod common;
use common::Site;
use serde_json::{Value, json};
use std::{fs, path::Path};
use wordpress_rust::{
    db,
    theme_convert::{Options, analyze},
    themes::{self, Package},
};

const INDEX: &str = r#"<!-- wp:template-part {"slug":"header"} /--><main id="content"><!-- wp:post-content /--></main><!-- wp:template-part {"slug":"footer"} /-->"#;
const HEADER: &str = r#"<!-- wp:group {"layout":{"type":"flex"}} --><div class="original-row"><p>North shore</p><!-- wp:site-title /--><!-- wp:navigation /--></div><!-- /wp:group -->"#;
const FOOTER: &str =
    r#"<small>Field notes</small><!-- wp:site-title {"isLink":false} /--><!-- wp:search /-->"#;
fn write(root: &Path, file: &str, body: &str) {
    let target = root.join(file);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(target, body).unwrap();
}
fn source(root: &Path, legacy: bool) {
    write(
        root,
        "style.css",
        "/*\nTheme Name: Lighthouse\nText Domain: lighthouse\nLicense: GPL-2.0-or-later\n*/",
    );
    let (views, parts) = if legacy {
        ("block-templates", "block-template-parts")
    } else {
        ("templates", "parts")
    };
    write(root, &format!("{views}/index.html"), INDEX);
    write(root, &format!("{parts}/header.html"), HEADER);
    write(root, &format!("{parts}/footer.html"), FOOTER);
}

#[tokio::test]
async fn shared_parts_survive_restart_editor_customization_and_reset() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("lighthouse");
    source(&root, false);
    let conv = analyze(
        &root,
        &Options {
            dry_run: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(conv.report.installable && conv.report.dry_run);
    assert_eq!(
        conv.report.block_template_parts["header"],
        "parts/header.html"
    );
    assert_eq!(
        conv.report.block_template_parts["footer"],
        "parts/footer.html"
    );
    assert_eq!(
        fs::read_to_string(root.join("parts/header.html")).unwrap(),
        HEADER
    );
    let pkg = Package::parse(&conv.package).unwrap();
    let mut site = Site::new(false);
    {
        let db = site.db();
        db::set(&db, "WPLANG", "ja").unwrap();
        pkg.install(&db, false).unwrap();
        themes::activate(&db, &pkg.slug).unwrap();
    }
    site.reset_server();
    let page = site.visit("/").await.expect(200).text();
    for piece in [
        "North shore",
        "wpr-part-flex original-row",
        "wp-block-navigation",
        "Sample Page",
        "Field notes",
        "記事を検索",
        r#"action="/" role="search""#,
        "Hello world!",
    ] {
        assert!(page.contains(piece), "missing: {piece}");
    }
    assert_eq!(page.matches("role=\"search\"").count(), 1);
    assert_eq!(page.matches("class=\"wordmark\"").count(), 1);
    assert!(!page.contains("{{"));
    assert!(
        site.visit("/?s=world")
            .await
            .expect(200)
            .text()
            .contains("Hello world!")
    );

    let admin = site.admin().await;
    let part = format!("template-parts/{}//header", pkg.slug);
    let base = site
        .api(&admin, "GET", &part, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(base["source"], "theme");
    assert!(
        base["content"]["raw"]
            .as_str()
            .unwrap()
            .contains("North shore")
    );
    let override_html = r#"<header>Storm watch<!-- wp:search /--></header>"#;
    let custom = site
        .api(
            &admin,
            "POST",
            &part,
            json!({"content":override_html,"version":0}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(custom["source"], "custom");
    let page = site.visit("/").await.expect(200).text();
    assert!(
        page.contains("Storm watch")
            && !page.contains("North shore")
            && page.contains("Field notes")
    );
    assert_eq!(page.matches("role=\"search\"").count(), 2);
    site.api(
        &admin,
        "DELETE",
        &format!("{part}?force=true&version=1"),
        Value::Null,
    )
    .await
    .expect(200);
    site.reset_server();
    let page = site.visit("/").await.expect(200).text();
    assert!(page.contains("North shore") && !page.contains("Storm watch"));
}

#[test]
fn legacy_and_modern_folders_resolve_per_layer_and_by_logical_slug() {
    for legacy in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("lighthouse");
        source(&root, legacy);
        let child = tmp.path().join("island");
        write(
            &child,
            "style.css",
            "/*\nTheme Name: Island\nTemplate: lighthouse\nLicense: GPL-2.0-or-later\n*/",
        );
        let (parts, parent_views, parent_parts) = if legacy {
            ("parts", "block-templates", "block-template-parts")
        } else {
            ("block-template-parts", "templates", "parts")
        };
        let replacement = format!("{parts}/header.html");
        write(
            &child,
            &replacement,
            "<p>Watch house</p><!-- wp:site-title /-->",
        );
        let report = analyze(
            &child,
            &Options {
                parent: Some(root),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(report.report.installable);
        assert_eq!(
            report.report.templates["index"],
            format!("{parent_views}/index.html")
        );
        assert_eq!(report.report.block_template_parts["header"], replacement);
        assert!(report.report.child_overrides.contains(&replacement));
        assert!(
            report
                .report
                .inherited_templates
                .contains(&format!("{parent_parts}/footer.html"))
        );
        assert!(
            !report
                .report
                .inherited_templates
                .contains(&format!("{parent_parts}/header.html"))
        );
        assert!(
            report.package.contains("Watch house")
                && report.package.contains("Field notes")
                && !report.package.contains("North shore")
        );
    }
    let tmp = tempfile::tempdir().unwrap();
    source(tmp.path(), false);
    fs::create_dir(tmp.path().join("block-template-parts")).unwrap();
    // Even one deprecated folder switches both lookups, as in WP_Theme.
    assert!(analyze(tmp.path(), &Options::default()).is_err());
}

#[test]
fn missing_or_recursive_parts_use_reviewed_fallback_without_stealing_content() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    source(root, false);
    write(
        root,
        "parts/header.html",
        r#"<!-- wp:template-part {"slug":"header"} /-->"#,
    );
    write(root, "parts/footer.html", "<!-- wp:query /-->");
    write(
        root,
        "parts/aside.html",
        r#"<!-- wp:template-part {"slug":"aside"} /-->"#,
    );
    write(
        root,
        "templates/index.html",
        &format!(
            r#"<!-- wp:template-part {{"slug":"aside"}} /--><!-- wp:template-part {{"slug":"header-mini"}} /-->{INDEX}"#
        ),
    );
    let result = analyze(root, &Options::default()).unwrap();
    assert!(result.report.partial && result.report.installable);
    assert!(result.report.block_template_parts.is_empty());
    for name in ["header", "footer", "aside", "header-mini"] {
        assert!(
            result
                .report
                .unresolved_template_parts
                .contains(&format!("template-part:{name}"))
        );
    }
    let parsed: Value = serde_json::from_str(&result.package).unwrap();
    assert!(parsed.get("parts").is_none());
    assert_eq!(
        parsed["templates"]["index"]
            .as_str()
            .unwrap()
            .matches("{{content}}")
            .count(),
        1
    );
    assert!(result.write(&root.join("out"), false).is_err());
}

#[test]
fn only_safe_leaf_parts_are_accepted_and_old_packages_remain_compatible() {
    let tmp = tempfile::tempdir().unwrap();
    source(tmp.path(), false);
    let conv = analyze(tmp.path(), &Options::default()).unwrap();
    let mut raw: Value = serde_json::from_str(&conv.package).unwrap();
    for bad in [
        "",
        "<p> </p>",
        "{{content}}",
        "{{header}}",
        "{{footer}}",
        "<main>body</main>",
        "<form action='/'>submit</form>",
        "<div id='{{searchForm}}'>X</div>",
    ] {
        raw["parts"] = json!({"header":bad});
        assert!(Package::parse(&raw.to_string()).is_err(), "{bad}");
    }
    raw["parts"] = json!({"sidebar":"<p>extra</p>"});
    assert!(Package::parse(&raw.to_string()).is_err());
    raw.as_object_mut().unwrap().remove("parts");
    assert!(Package::parse(&raw.to_string()).is_ok());
}

#[test]
fn named_template_parts_and_classic_get_search_form_are_static() {
    let tmp = tempfile::tempdir().unwrap();
    source(tmp.path(), false);
    write(
        tmp.path(),
        "templates/single.html",
        r#"<!-- wp:template-part {"slug":"header-field"} /--><!-- wp:post-content /-->"#,
    );
    write(
        tmp.path(),
        "parts/header-field.html",
        "<p>Field day</p><!-- wp:search /--><!-- wp:loginout /-->",
    );
    let conv = analyze(tmp.path(), &Options::default()).unwrap();
    assert!(
        conv.report
            .inline_template_parts
            .contains("parts/header-field.html")
    );
    let body: Value = serde_json::from_str(&conv.package).unwrap();
    let layout = body["templates"]["single"].as_str().unwrap();
    assert!(
        layout.contains("{{loginOut}}")
            && layout.contains("Field day")
            && layout.contains("{{searchForm}}")
            && !layout.contains("{{header}}")
    );
    let classic = tmp.path().join("journal");
    write(
        &classic,
        "style.css",
        "/*\nTheme Name: Journal\nLicense: GPL-2.0-or-later\n*/",
    );
    write(
        &classic,
        "index.php",
        "<?php get_search_form(); the_content(); ?>",
    );
    write(&classic, "searchform.php", "<?php echo 'not executed'; ?>");
    let conv = analyze(&classic, &Options::default()).unwrap();
    assert!(conv.report.installable && conv.report.partial);
    assert!(conv.package.contains("{{searchForm}}") && !conv.package.contains("not executed"));
}

#[test]
fn only_literal_legacy_pattern_content_is_recovered_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    source(root, false);
    write(
        root,
        "parts/header.html",
        r#"<!-- wp:pattern {"slug":"lighthouse/rail"} /-->"#,
    );
    let file = "inc/patterns/rail.php";
    write(
        root,
        file,
        r#"<?php
        /** Header documentation */
        return array(
            'title' => __( 'Heading', 'lighthouse' ),
            'categories' => array('header'),
            'content' => '<!-- wp:paragraph --><p>Static rail</p><!-- /wp:paragraph -->',
        );"#,
    );
    let conv = analyze(root, &Options::default()).unwrap();
    assert!(conv.package.contains("Static rail"));
    assert!(conv.report.legacy_array_patterns.contains(file));
    for unsupported in [
        "<?php return array('content' => '<!-- wp:paragraph --><p>' . get_title() . '</p><!-- /wp:paragraph -->');",
        "<?php return array('content' => dynamically_computed());",
        "<?php return array('content' => '<!-- wp:paragraph --><p>not a full theme</p><!-- /wp:paragraph -->'); extra_call();",
    ] {
        write(root, file, unsupported);
        let result = analyze(root, &Options::default()).unwrap();
        assert!(!result.package.contains("not a full theme"));
        assert!(!result.report.block_template_parts.contains_key("header"));
        assert!(
            result
                .report
                .unresolved_template_parts
                .contains("template-part:header")
        );
        assert!(result.report.dynamic_php.contains(file));
        assert!(result.report.legacy_array_patterns.is_empty());
    }
}
