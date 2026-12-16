mod common;
use common::Site;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use wordpress_rust::{
    theme_convert::{Options, analyze},
    themes::{self, Package},
};

fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("wp-content/themes/ipsum")
}
fn classic(root: &Path) {
    fs::create_dir(root).unwrap();
    fs::write(root.join("style.css"),"/*\nTheme Name: Plain Journal\nVersion: 2\nAuthor: Fixture author\nLicense: GPL-2.0-or-later\nText Domain: plain-journal\n*/\nbody { color:#234567; background-image:url('paper.png'); }").unwrap();
    image::RgbImage::new(3, 4)
        .save(root.join("paper.png"))
        .unwrap();
    fs::write(root.join("index.php"),"<?php get_header(); ?><main class=\"classic-wrap\"><?php if(have_posts()): while(have_posts()): the_post(); ?><section class=\"feature\"><?php the_content(); ?></section><?php endwhile; endif; ?></main><?php get_footer(); ?>").unwrap();
    fs::write(
        root.join("functions.php"),
        "<?php add_action('init', 'example'); ?>",
    )
    .unwrap();
    fs::write(
        root.join("client.js"),
        "/* not part of the converted package */",
    )
    .unwrap();
    fs::write(root.join("LICENSE"), "Example fixture license text").unwrap();
}
fn install(site: &Site, path: &Path) {
    let db = site.db();
    let package = Package::from_file(path).unwrap();
    package.install(&db, false).unwrap();
    themes::activate(&db, &package.slug).unwrap();
}
fn base(html: &str) -> &str {
    html.split("data-theme-module=\"")
        .nth(1)
        .unwrap()
        .split("/theme.js")
        .next()
        .unwrap()
}
#[tokio::test]
async fn pinned_default_block_theme_converts_without_php_and_serves_its_font() {
    assert!(
        include_str!("../wp-includes/default-constants.php")
            .contains("define( 'WP_DEFAULT_THEME', 'ipsum' )")
    );
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("output");
    let run = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
            .args(["theme", "convert"])
            .arg(shipped())
            .arg(&out)
            .args(flags)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    let result = run(&["--dry-run"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["source_theme"], "Ipsum");
    assert_eq!(report["source_kind"], "block");
    assert_eq!(
        report["block_template_parts"]["header"],
        "parts/header.html"
    );
    assert!(
        report["inline_template_parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "parts/search-bar.html")
    );
    assert_eq!(report["partial"], true);
    assert_eq!(report["installable"], true);
    assert!(report["templates"]["single"].is_string());
    assert!(
        report["php_hooks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str().unwrap().contains("wp_enqueue_scripts"))
    );
    assert!(!out.exists());
    assert!(!dir.path().join("var").exists());
    assert!(!run(&[]).status.success());
    assert!(!out.exists());
    let yes = run(&["--allow-partial"]);
    assert!(
        yes.status.success(),
        "{}",
        String::from_utf8_lossy(&yes.stderr)
    );
    assert!(out.join("wp-ipsum.ts").is_file());
    assert!(out.join("conversion-report.json").is_file());
    let notice = fs::read_to_string(out.join("NOTICE.txt")).unwrap();
    assert!(
        notice.contains("WordPress.org and contributors")
            && notice.contains("GNU General Public License")
    );
    assert!(!run(&["--allow-partial"]).status.success());
    let site = Site::new(false);
    install(&site, &out.join("wp-ipsum.wpr.json"));
    let front = site.visit("/").await.expect(200).text();
    assert!(
        front.contains("wpr-converted")
            && front.contains("site wp-ipsum")
            && front.contains("wpr-theme-header")
            && front.contains("wp-block-navigation")
            && front.contains("wp-block-search")
            && front.contains("Designed with WordPress")
            && front.matches("role=\"search\"").count() == 1
            && front.contains("Hello world!")
            && !front.contains("<?php")
    );
    for url in [
        "/sample-page/",
        "/hello-world/",
        "/?s=welcome",
        "/category/uncategorized/",
    ] {
        let body = site.visit(url).await.expect(200).text();
        assert!(body.contains("data-theme=\"wp-ipsum\"") && !body.contains("<?php"));
    }
    let css = site
        .visit(&format!("{}/style.css", base(&front)))
        .await
        .expect(200)
        .text();
    assert!(css.contains("--wp--preset--color--accent-1:#3355ff;") && css.contains("640px"));
    let font = report["converted_assets"]["assets/fonts/inter/inter-var-normal.woff2"]
        .as_str()
        .unwrap();
    assert!(css.contains(font));
    let bytes = site.visit(&format!("{}/{font}", base(&front))).await;
    assert_eq!(bytes.expect(200).headers["content-type"], "font/woff2");
    assert!(bytes.bytes.starts_with(b"wOF2"));
    let script = site
        .visit(&format!("{}/theme.js", base(&front)))
        .await
        .expect(200)
        .text();
    assert!(script.contains("export function mount") && !script.contains("<?php"));
}
#[test]
fn policy_file_maps_without_evaluating_php_or_executing_theme_code() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("privacy");
    classic(&source);
    fs::write(source.join("privacy-policy.php"),"<?php get_header(); ?><main class=\"terms\"><?php the_content(); ?></main><?php get_footer(); ?>").unwrap();
    let output = analyze(&source, &Options::default()).unwrap();
    let result: serde_json::Value = serde_json::from_str(&output.package).unwrap();
    assert!(
        result["templates"]["privacyPolicy"]
            .as_str()
            .unwrap()
            .contains("terms")
    );
    assert!(!output.package.contains("the_content()"));
    let root = tmp.path().join("policy-block");
    fs::create_dir_all(root.join("templates")).unwrap();
    fs::write(
        root.join("style.css"),
        "/*\nTheme Name: Policy template\nLicense: GPL-2.0-or-later\n*/",
    )
    .unwrap();
    fs::write(
        root.join("templates/index.html"),
        "<!-- wp:post-content /-->",
    )
    .unwrap();
    fs::write(root.join("templates/privacy-policy.html"),"<!-- wp:group --><div class=\"wp-block-group\"><!-- wp:post-content /--></div><!-- /wp:group -->").unwrap();
    let output = analyze(&root, &Options::default()).unwrap();
    let result: serde_json::Value = serde_json::from_str(&output.package).unwrap();
    assert!(
        result["templates"]["privacyPolicy"]
            .as_str()
            .unwrap()
            .contains("{{content}}")
    );
    Package::parse(&output.package).unwrap();
}

#[test]
fn classic_privacy_link_maps_to_a_site_local_slot_only() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("classic");
    classic(&src);
    fs::write(
        src.join("index.php"),
        "<?php get_header(); the_content(); the_privacy_policy_link(); get_footer(); ?>",
    )
    .unwrap();
    let output = analyze(&src, &Options::default()).unwrap();
    assert!(output.package.contains("{{privacyPolicyLink}}"));
    assert!(!output.package.contains("the_privacy_policy_link()"));
}

#[tokio::test]
async fn classic_static_structure_and_image_transfer_with_reported_hooks() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("classic");
    classic(&src);
    let original = fs::read(src.join("index.php")).unwrap();
    let result = analyze(
        &src,
        &Options {
            javascript: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(result.report.installable && result.report.partial);
    assert_eq!(result.report.source_kind, "classic");
    assert!(result.report.excluded_scripts.contains("client.js"));
    assert!(
        result
            .report
            .php_hooks
            .contains("functions.php: add_action(init)")
    );
    assert!(!result.package.contains("not part of the converted package"));
    let target = dir.path().join("native");
    assert!(result.write(&target, false).is_err());
    assert!(!target.exists());
    assert!(result.write(&src.join("output"), true).is_err());
    result.write(&target, true).unwrap();
    assert!(target.join("wp-plain-journal.js").is_file());
    assert!(result.notice.contains("Example fixture license text"));
    let site = Site::new(false);
    install(&site, &target.join("wp-plain-journal.wpr.json"));
    let html = site.visit("/").await.expect(200).text();
    assert!(
        html.contains("classic-wrap") && html.contains("Hello world!") && html.contains("feature")
    );
    let key = &result.report.converted_assets["paper.png"];
    let bytes = site.visit(&format!("{}/{key}", base(&html))).await;
    assert_eq!(
        bytes.expect(200).bytes,
        fs::read(src.join("paper.png")).unwrap()
    );
    assert_eq!(fs::read(src.join("index.php")).unwrap(), original);
}
#[tokio::test]
async fn missing_page_requires_a_recognized_region_and_preserves_the_local_status_and_search() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("plain");
    classic(&src);
    fs::write(src.join("404.php"), r#"<?php get_header(); ?><section class="empty-state"><h1>Old title</h1><?php get_search_form(); ?></section><?php get_footer(); ?>"#).unwrap();
    let built = analyze(&src, &Options::default()).unwrap();
    assert_eq!(built.report.templates["notFound"], "404.php");
    assert!(built.report.limitations.iter().any(|x| x.contains("404")));
    let site = Site::new(true);
    let p = Package::parse(&built.package).unwrap();
    p.install(&site.db(), false).unwrap();
    themes::activate(&site.db(), &p.slug).unwrap();
    let a = site.admin().await;
    site.api(&a, "POST", "settings", serde_json::json!({"language":"ja"}))
        .await
        .expect(200);
    let html = site.visit("/absent/").await.expect(404).text();
    assert!(html.contains("ページが見つかりません") && html.contains("empty-state"));
    assert_eq!(html.matches("role=\"search\"").count(), 1);
    assert!(!html.contains("Old title"));
    fs::write(
        src.join("404.php"),
        r#"<div class="lost"><h1>Heading</h1></div>"#,
    )
    .unwrap();
    let heading = analyze(&src, &Options::default()).unwrap();
    assert_eq!(heading.report.templates["notFound"], "404.php");
    assert!(heading.package.contains("lost"));
    for source in [
        "<section>Unknown</section>",
        "<?php get_search_form(); get_search_form(); ?>",
    ] {
        fs::write(src.join("404.php"), source).unwrap();
        let unknown = analyze(&src, &Options::default()).unwrap();
        assert!(unknown.report.excluded_templates.contains("404.php"));
        assert!(!unknown.report.templates.contains_key("notFound"));
        assert!(
            unknown
                .report
                .limitations
                .iter()
                .any(|x| x.contains("No single static 404"))
        );
    }
}

#[test]
fn unresolvable_templates_and_preexisting_destinations_are_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("theme");
    classic(&src);
    fs::write(src.join("index.php"), "<?php render_custom_front(); ?>").unwrap();
    let conversion = analyze(&src, &Options::default()).unwrap();
    assert!(!conversion.report.installable);
    assert!(!conversion.report.fatal.is_empty());
    let output = dir.path().join("out");
    assert!(conversion.write(&output, true).is_err());
    assert!(!output.exists());
    fs::write(src.join("index.php"), "<?php the_content(); ?>").unwrap();
    let conversion = analyze(&src, &Options::default()).unwrap();
    fs::create_dir(&output).unwrap();
    fs::write(output.join("keep.txt"), "unchanged").unwrap();
    assert!(conversion.write(&output, true).is_err());
    assert_eq!(
        fs::read_to_string(output.join("keep.txt")).unwrap(),
        "unchanged"
    );
}
#[cfg(unix)]
#[test]
fn reject_linked_sources_and_output_parents() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("theme");
    classic(&src);
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    let linked = dir.path().join("linked");
    symlink(&other, &linked).unwrap();
    let conversion = analyze(&src, &Options::default()).unwrap();
    assert!(conversion.write(&linked.join("out"), true).is_err());
    symlink(&other, src.join("alias")).unwrap();
    assert!(analyze(&src, &Options::default()).is_err());
}

#[tokio::test]
async fn every_pinned_theme_yields_an_activatable_review_copy_without_source_execution() {
    let catalog = shipped().parent().unwrap().to_owned();
    let mut dirs = fs::read_dir(catalog)
        .unwrap()
        .map(|v| v.unwrap().path())
        .filter(|p| p.is_dir() && p.join("style.css").is_file())
        .collect::<Vec<_>>();
    dirs.sort();
    assert_eq!(dirs.len(), 16);
    let mut s = Site::new(false);
    let mut classic = 0;
    let mut recovered = 0;
    let mut layouts = 0;
    let mut reference_count = 0;
    for path in dirs {
        let result = analyze(&path, &Options::default()).unwrap();
        let report = &result.report;
        assert!(
            report.partial && report.installable,
            "{}: {:?}",
            report.slug,
            report.fatal
        );
        assert!(report.templates.contains_key("index"));
        layouts += report.templates.len();
        println!(
            "view-map {}: {} layouts, {} classic references: {:?}",
            report.slug,
            report.templates.len(),
            report.resolved_template_parts.len(),
            report.templates.keys().collect::<Vec<_>>()
        );
        if report.templates.contains_key("home") {
            assert_eq!(report.templates["home"], "templates/home.html");
        }
        if report.source_kind == "classic" {
            classic += 1;
            assert!(
                !report.resolved_template_parts.is_empty(),
                "{}",
                report.slug
            );
            reference_count += report.resolved_template_parts.len();
            if report.recovered_style_rules > 0 {
                recovered += 1;
            }
        } else {
            assert_eq!(report.block_template_parts["header"], "parts/header.html");
            assert_eq!(
                report
                    .block_template_parts
                    .get("footer")
                    .map(String::as_str),
                Some("parts/footer.html"),
                "{}: {:?}",
                report.slug,
                report.limitations
            );
            if report.slug == "wp-twentytwentytwo" {
                assert!(
                    report
                        .legacy_array_patterns
                        .contains("inc/patterns/footer-default.php")
                );
            }
        }
        let package = Package::parse(&result.package).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&result.package).unwrap()["hierarchy"],
            "wordpress"
        );
        {
            let db = s.db();
            package.install(&db, false).unwrap();
            themes::activate(&db, &package.slug).unwrap();
        }
        s.reset_server();
        let html = s.visit("/").await.expect(200).text();
        let marker = format!("data-theme=\"{}\"", package.slug);
        assert!(
            html.contains(&marker)
                && html.contains("wpr-converted")
                && html.contains("Hello world!"),
            "{}",
            package.slug
        );
        for (url, label) in [
            ("/hello-world/", "Hello world!"),
            ("/sample-page/", "Sample Page"),
            ("/?s=welcome", "Hello world!"),
            ("/category/uncategorized/", "Hello world!"),
            ("/author/admin/", "Hello world!"),
        ] {
            let body = s.visit(url).await.expect(200).text();
            assert!(
                body.contains(&marker) && body.contains(label) && !body.contains("<?php"),
                "{} {url}",
                package.slug
            );
        }
        let missing = s.visit("/missing-fixture-page/").await.expect(404).text();
        assert!(
            report.templates.contains_key("notFound"),
            "{}: {:?}",
            report.slug,
            report.limitations
        );
        assert!(missing.contains("data-view=\"notFound\""));
        if report.slug == "wp-twentytwentytwo" {
            assert!(
                report
                    .legacy_array_patterns
                    .contains("inc/patterns/hidden-404.php")
            );
        }
        assert!(
            missing.contains(&marker)
                && missing.contains("Page not found")
                && !missing.contains("<?php"),
            "{}",
            report.slug
        );
        let prefix = base(&html);
        let js = s
            .visit(&format!("{prefix}/theme.js"))
            .await
            .expect(200)
            .text();
        assert_eq!(
            js,
            "export function mount(ctx) {\n    ctx.root.dataset.convertedTheme = ctx.theme;\n}\n"
        );
        let css = s
            .visit(&format!("{prefix}/style.css"))
            .await
            .expect(200)
            .text();
        assert!(css.contains("WordPress-Rust conversion:"));
        if report.recovered_style_rules > 0 {
            assert!(css.contains(".wpr-converted"));
        }
    }
    assert_eq!(classic, 11);
    assert!(layouts >= 113);
    assert!(recovered >= 8);
    println!(
        "Converted 16 pinned themes; {layouts} layouts, {reference_count} classic part references, {recovered} classic style projections."
    );
}

#[test]
fn named_classic_parts_keep_structural_classes_and_ignore_alternatives() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("split");
    classic(&root);
    fs::create_dir(root.join("parts")).unwrap();
    fs::write(
        root.join("index.php"),
        r#"<?php get_header(); ?><main class="journal"><section class="listing">
        <?php if(have_posts()): while(have_posts()): the_post();
          get_template_part('parts/entry', 'story'); endwhile; else: ?>
          <section>Only shown on an empty site.</section><?php endif; ?>
        </section></main><?php get_footer();"#,
    )
    .unwrap();
    fs::write(root.join("parts/entry.php"), "<?php unused_fallback();").unwrap();
    fs::write(root.join("parts/entry-story.php"),r#"<div class="featured"><?php get_template_part('parts/text', get_post_format()); ?></div>"#).unwrap();
    fs::write(
        root.join("parts/text.php"),
        r#"<?php /* This is a comment. */ the_excerpt();"#,
    )
    .unwrap();
    fs::write(
        root.join("style.css"),
        r#"/*
Theme Name: Journal by Example
License: GPL-2.0-or-later
Author: Example
*/
body, button { color: #223344; font-family: "Example Sans", sans-serif; }
a { text-decoration:underline; background-image:url("https://example.test/ignored.png"); }
@media (max-width: 400px) { body { color: #ff0000; } }
.icon::before { content:"\2022"; }"#,
    )
    .unwrap();
    let result = analyze(&root, &Options::default()).unwrap();
    let item: &serde_json::Value = &serde_json::from_str(&result.package).unwrap();
    let layout = item["templates"]["index"].as_str().unwrap();
    assert!(result.report.installable && result.report.partial);
    assert_eq!(result.report.resolved_template_parts.len(), 2);
    assert!(
        result
            .report
            .resolved_template_parts
            .contains("index.php -> parts/entry-story.php")
    );
    assert!(
        result
            .report
            .resolved_template_parts
            .contains("parts/entry-story.php -> parts/text.php")
    );
    assert!(
        layout.contains("journal") && layout.contains("featured") && layout.contains("listing")
    );
    assert!(!layout.contains("Only shown"));
    assert_eq!(layout.matches("{{content}}").count(), 1);
    assert!(layout.contains("{{header}}") && layout.contains("{{footer}}"));
    assert_eq!(result.report.recovered_style_rules, 2);
    let css = item["style"].as_str().unwrap();
    assert!(
        css.contains("color:#223344;")
            && css.contains("font-family:\"Example Sans\", sans-serif;")
            && css.contains("text-decoration:underline;")
    );
    assert!(!css.contains("ignored.png") && !css.contains("#ff0000"));
    assert!(result.notice.contains("Journal by Example"));
}

#[test]
fn unresolved_or_recursive_classic_parts_never_manufacture_a_body() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("theme");
    classic(&root);
    fs::write(root.join("part.php"), "<?php get_template_part('index');").unwrap();
    for input in [
        "<?php get_template_part('part');",
        "<?php get_template_part('missing');",
        "<?php get_template_part($name);",
        "<?php $text='the_content()'; /* the_excerpt(); */",
        "<?php // the_content()\n get_header(); get_footer();",
        "<?php $theme->the_content();",
        "<?php get_header(); echo 'unclosed",
    ] {
        fs::write(root.join("index.php"), input).unwrap();
        let result = analyze(&root, &Options::default()).unwrap();
        assert!(!result.report.installable, "{input}");
        assert!(!result.report.fatal.is_empty());
        assert!(result.write(&dir.path().join("destination"), true).is_err());
    }
}

fn child(root: &Path, parent: &str) {
    fs::create_dir(root).unwrap();
    fs::write(root.join("style.css"),format!("/*\nTheme Name: Shoreline\nText Domain: shoreline\nLicense: GPL-2.0-or-later\nAuthor: Child Author\nTemplate: {parent}\n*/\n.child-single {{color:#314159;}}")).unwrap();
    fs::write(root.join("NOTICE.txt"), "Child notice retained").unwrap();
    fs::write(
        root.join("functions.php"),
        "<?php add_filter('the_title', 'child_prefix');",
    )
    .unwrap();
}

#[tokio::test]
async fn child_inherits_the_default_theme_and_bakes_selected_style_choices_into_a_package() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shoreline");
    child(&root, "ipsum");
    fs::create_dir(root.join("templates")).unwrap();
    fs::write(root.join("templates/single.html"),r#"<!-- wp:template-part {"slug":"header"} /--><section class="child-single"><!-- wp:post-content /--></section><!-- wp:template-part {"slug":"footer"} /-->"#).unwrap();
    fs::write(
        root.join("theme.json"),
        r#"{"version":3,"settings":{"layout":{"contentSize":"49rem"}}}"#,
    )
    .unwrap();
    let output = dir.path().join("converted");
    let source = shipped();
    let before = [
        fs::read(source.join("templates/single.html")).unwrap(),
        fs::read(root.join("templates/single.html")).unwrap(),
    ];
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
            .args(["theme", "convert"])
            .arg(&root)
            .arg(&output)
            .arg("--parent")
            .arg(&source)
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    let result = run(&["--dry-run"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let info: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(info["source_theme"], "Shoreline");
    assert_eq!(info["parent_theme"]["name"], "Ipsum");
    let includes =
        |field: &str, key: &str| info[field].as_array().unwrap().iter().any(|v| v == key);
    assert!(includes("child_overrides", "templates/single.html"));
    assert!(includes("inherited_templates", "templates/index.html"));
    assert!(includes(
        "php_hooks",
        "functions.php: add_filter(the_title)"
    ));
    assert!(includes("dynamic_php", "parent:functions.php"));
    assert!(includes("available_variations", "colors/01-blue-hour"));
    assert!(includes("available_variations", "typography/archivo"));
    assert!(!includes("available_variations", "blocks/display"));
    assert!(!output.exists());
    for name in [
        "../other",
        "blocks/display",
        "missing",
        "colors/01-blue-hour.json",
    ] {
        assert!(
            !run(&["--allow-partial", "--variation", name])
                .status
                .success()
        );
        assert!(!output.exists());
    }
    let result = run(&[
        "--slug",
        "shoreline-blue",
        "--allow-partial",
        "--variation",
        "colors/01-blue-hour",
        "--variation",
        "typography/archivo",
    ]);
    assert!(
        result.status.success(),
        "{} {}",
        String::from_utf8_lossy(&result.stderr),
        String::from_utf8_lossy(&result.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        report["selected_variations"],
        serde_json::json!(["colors/01-blue-hour", "typography/archivo"])
    );
    let notice = fs::read_to_string(output.join("NOTICE.txt")).unwrap();
    assert!(
        notice.contains("Child notice retained")
            && notice.contains("Inherited from parent Ipsum")
            && notice.contains("WordPress.org and contributors")
    );
    assert!(output.join("shoreline-blue.ts").is_file());
    let mut site = Site::new(false);
    install(&site, &output.join("shoreline-blue.wpr.json"));
    site.reset_server();
    let index = site.visit("/").await.expect(200).text();
    assert!(index.contains("Hello world!") && index.contains("site shoreline-blue"));
    let article = site.visit("/hello-world/").await.expect(200).text();
    assert!(
        article.contains("child-single")
            && !article.contains("<?php")
            && !article.contains("child_prefix")
    );
    let css = site
        .visit(&format!("{}/style.css", base(&index)))
        .await
        .expect(200)
        .text();
    for token in [
        "--wp--preset--color--base:#ecf7fe;",
        "--wp--style--global--content-size:49rem;",
        "--wp--preset--font-family--archivo:",
        "#314159",
    ] {
        assert!(css.contains(token), "{token}");
    }
    let font = report["converted_assets"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(src, _)| src.starts_with("parent:") && src.ends_with(".woff2"))
        .unwrap()
        .1
        .as_str()
        .unwrap();
    assert!(css.contains(font));
    assert!(
        site.visit(&format!("{}/{font}", base(&index)))
            .await
            .expect(200)
            .bytes
            .starts_with(b"wOF2")
    );
    assert_eq!(
        before,
        [
            fs::read(source.join("templates/single.html")).unwrap(),
            fs::read(root.join("templates/single.html")).unwrap()
        ]
    );
}

#[tokio::test]
async fn classic_parent_and_child_keep_colliding_assets_separate_and_prefer_child_parts() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("journal");
    let root = dir.path().join("shoreline");
    classic(&parent);
    child(&root, "journal");
    fs::create_dir(parent.join("parts")).unwrap();
    fs::create_dir(root.join("parts")).unwrap();
    fs::write(parent.join("index.php"),r#"<?php get_header(); ?><main class="inherited-classic"><?php get_template_part('parts/story'); ?></main><?php get_footer(); ?>"#).unwrap();
    fs::write(
        parent.join("parts/story.php"),
        r#"<section class="parent-entry"><?php the_content(); ?></section>"#,
    )
    .unwrap();
    fs::write(
        root.join("parts/story.php"),
        r#"<section class="child-entry"><?php the_excerpt(); ?></section>"#,
    )
    .unwrap();
    let css = fs::read_to_string(root.join("style.css")).unwrap();
    fs::write(
        root.join("style.css"),
        format!("{css}\n@import url(\"../journal/style.css\");\n.child-entry{{background-image:url('paper.png')}}"),
    )
    .unwrap();
    image::RgbImage::new(4, 5)
        .save(root.join("paper.png"))
        .unwrap();
    let opts = Options {
        parent: Some(parent.clone()),
        javascript: true,
        ..Default::default()
    };
    let result = analyze(&root, &opts).unwrap();
    assert!(result.report.installable && result.report.partial);
    assert_eq!(result.report.parent_style_imports, 1);
    assert!(result.report.inherited_templates.contains("index.php"));
    assert!(result.report.child_overrides.contains("parts/story.php"));
    assert!(
        result
            .report
            .php_hooks
            .contains("parent:functions.php: add_action(init)")
    );
    assert!(
        result
            .report
            .php_hooks
            .contains("functions.php: add_filter(the_title)")
    );
    assert!(
        result.notice.contains("Child notice retained")
            && result.notice.contains("Example fixture license text")
    );
    for input in [&parent, &root] {
        let out = input.join("inside");
        assert!(result.write(&out, true).is_err() && !out.exists());
    }
    let out = dir.path().join("review");
    assert!(result.write(&out, false).is_err() && !out.exists());
    result.write(&out, true).unwrap();
    assert!(out.join("wp-shoreline.js").is_file());
    let site = Site::new(false);
    install(&site, &out.join("wp-shoreline.wpr.json"));
    let page = site.visit("/").await.expect(200).text();
    assert!(
        page.contains("inherited-classic")
            && page.contains("child-entry")
            && !page.contains("parent-entry")
    );
    assert_ne!(
        result.report.converted_assets["paper.png"],
        result.report.converted_assets["parent:paper.png"]
    );
    let css = site
        .visit(&format!("{}/style.css", base(&page)))
        .await
        .expect(200)
        .text();
    for (prefix, dir) in [("", &root), ("parent:", &parent)] {
        let key = &result.report.converted_assets[&format!("{prefix}paper.png")];
        assert!(css.contains(key));
        assert_eq!(
            site.visit(&format!("{}/{key}", base(&page)))
                .await
                .expect(200)
                .bytes,
            fs::read(dir.join("paper.png")).unwrap()
        );
    }
}

#[test]
fn inherited_conversion_requires_one_explicit_matching_non_nested_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shoreline");
    child(&root, "journal");
    let parent = dir.path().join("journal");
    classic(&parent);
    assert!(analyze(&root, &Options::default()).is_err());
    let selected = |p: &Path| Options {
        parent: Some(p.to_owned()),
        ..Default::default()
    };
    assert!(analyze(&root, &selected(&shipped())).is_err());
    assert!(analyze(&parent, &selected(&root)).is_err());
    assert!(analyze(&root, &selected(&root)).is_err());
    let nested = root.join("journal");
    classic(&nested);
    assert!(analyze(&root, &selected(&nested)).is_err());
    let css = fs::read_to_string(parent.join("style.css")).unwrap();
    fs::write(
        parent.join("style.css"),
        css.replace("Version: 2", "Template: another"),
    )
    .unwrap();
    assert!(analyze(&root, &selected(&parent)).is_err());
    assert!(
        analyze(
            &shipped(),
            &Options {
                variations: vec!["colors/01-blue-hour".into(), "colors/01-blue-hour".into()],
                ..Default::default()
            }
        )
        .is_err()
    );
}
