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
