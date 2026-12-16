mod common;
use common::{BASE, Site};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use std::{fs, io::Cursor, path::Path, process::Command};
use wordpress_rust::{
    theme_convert::{Options, analyze},
    themes::{self, Package},
};

const LIST: &str = "block-patterns/patterns";
const FIXTURE: &str = r#"<!-- wp:group --><div>
<!-- wp:heading --><h2>Across the water</h2><!-- /wp:heading -->
<!-- wp:image {"sizeSlug":"full","linkDestination":"none"} -->
<figure class="wp-block-image size-full"><img src="<?php echo esc_url( get_parent_theme_file_uri( 'assets/images/lake.png' ) ); ?>" alt="<?php esc_attr_e( 'North & south.', 'press' ); ?>" style="aspect-ratio:1;object-fit:cover"/></figure>
<!-- /wp:image -->
<!-- wp:image --><figure><img src="<?php echo esc_url( get_template_directory_uri() ); ?>/assets/images/bird.png" alt="<?php echo esc_attr_x( 'White gull.', 'Alt text for the gull', 'press' ); ?>" /></figure><!-- /wp:image -->
<!-- wp:image --><figure><img src="<?php echo esc_url( get_template_directory_uri() ); ?>/assets/images/lake.png" alt="After sunset." /></figure><!-- /wp:image -->
</div><!-- /wp:group -->"#;
fn png(colour: u8) -> Vec<u8> {
    let mut buf = Cursor::new(vec![]);
    let img = RgbImage::from_pixel(33, 15, Rgb([12, 15, colour]));
    DynamicImage::ImageRgb8(img)
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    buf.into_inner()
}
fn pattern(root: &Path, name: &str, body: &str) {
    fs::write(
        root.join(format!("patterns/{name}.php")),
        format!("<?php\n/**\n * Title: View\n * Slug: press/{name}\n */\n?>\n{body}"),
    )
    .unwrap()
}
fn source() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    for dir in ["patterns", "templates", "assets/images"] {
        fs::create_dir_all(root.join(dir)).unwrap()
    }
    fs::write(
        root.join("style.css"),
        "/*\nTheme Name: Press\nText Domain: press\nLicense: GPL-2.0-or-later\n*/",
    )
    .unwrap();
    fs::write(
        root.join("templates/index.html"),
        "<!-- wp:post-content /-->",
    )
    .unwrap();
    fs::write(root.join("assets/images/lake.png"), png(1)).unwrap();
    fs::write(root.join("assets/images/bird.png"), png(2)).unwrap();
    pattern(root, "panorama", FIXTURE);
    folder
}
fn opts() -> Options {
    Options {
        requested_slug: Some("press".into()),
        starter_patterns: true,
        starter_images: true,
        ..Default::default()
    }
}
fn install(site: &Site, path: &Path) {
    let converted = analyze(path, &opts()).unwrap();
    assert_eq!(
        converted.report.starter_images.len(),
        2,
        "{:?}",
        converted.report.excluded_starter_patterns
    );
    let theme = Package::parse(&converted.package).unwrap();
    let review = theme.review().unwrap();
    assert!(review["patterns"][0]["content"].is_null());
    assert_eq!(review["patterns"][0]["images"][0]["alt"], "North & south.");
    theme.install(&site.db(), false).unwrap();
    themes::activate(&site.db(), &theme.slug).unwrap();
}
fn run(site: &Site, path: &Path, flags: &[&str], ok: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", site.temp.path())
        .env("WP_ORIGIN", BASE)
        .env_remove("WP_SITE")
        .args(["theme", "images", "press"])
        .arg(path)
        .args(flags)
        .output()
        .unwrap();
    assert_eq!(
        result.status.success(),
        ok,
        "{:?}",
        String::from_utf8_lossy(&result.stderr)
    );
    if ok {
        serde_json::from_slice(&result.stdout).unwrap()
    } else {
        Value::Null
    }
}
fn count(site: &Site) -> i64 {
    site.db()
        .query_row(
            "SELECT COUNT(*) FROM wp_posts WHERE post_type='attachment'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}
fn content(site: &Site, body: &str) {
    assert_eq!(site.db().execute("UPDATE wp_posts SET post_content=? WHERE post_name='hello-world' AND post_type='post'",[body]).unwrap(),1)
}

#[tokio::test]
async fn reviewed_images_are_atomic_shared_public_media_with_per_occurrence_alt() {
    let src = source();
    let root = src.path();
    let mut site = Site::new(false);
    let admin = site.admin().await;
    let named = r#"<!-- wp:pattern {"slug":"press/panorama"} /-->"#;
    content(&site, named);
    install(&site, root);
    site.reset_server();
    assert_eq!(count(&site), 0);
    assert_eq!(
        site.api(&admin, "GET", LIST, Value::Null)
            .await
            .expect(200)
            .json()
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert!(
        !site
            .visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("Across the water")
    );
    let plan = run(&site, root, &["--author", "1", "--dry-run"], true);
    let sha = plan["plan_sha256"].as_str().unwrap();
    assert_eq!(plan["new_attachments"], 2);
    assert_eq!(plan["applied"], false);
    assert_eq!(plan["visibility"], "public");
    assert!(plan.get("created_ids").is_none());
    assert_eq!(count(&site), 0);
    run(
        &site,
        root,
        &["--author", "1", "--apply", "not-reviewed"],
        false,
    );
    let apply = ["--author", "1", "--apply", sha];
    fs::write(root.join("assets/images/lake.png"), png(55)).unwrap();
    run(&site, root, &apply, false);
    assert_eq!(count(&site), 0);
    fs::write(root.join("assets/images/lake.png"), png(1)).unwrap();
    let live = run(&site, root, &apply, true);
    assert_eq!(live["created_ids"].as_array().unwrap().len(), 2);
    assert_eq!(count(&site), 2);
    run(&site, root, &apply, false);
    let reuse = run(&site, root, &["--author", "1"], true);
    assert_eq!(reuse["new_attachments"], 0);
    run(
        &site,
        root,
        &[
            "--author",
            "1",
            "--apply",
            reuse["plan_sha256"].as_str().unwrap(),
        ],
        true,
    );
    assert_eq!(count(&site), 2);

    let entries = site
        .api(&admin, "GET", LIST, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(entries[6]["name"], "press/panorama");
    assert_eq!(entries[6]["categories"], json!(["gallery"]));
    let copy = entries[6]["content"].as_str().unwrap();
    assert_eq!(copy.matches("<!-- wp:image ").count(), 3);
    assert!(
        copy.contains("North &amp; south.")
            && copy.contains("After sunset.")
            && copy.contains("White gull.")
    );
    assert!(!copy.contains("assets/images/") && !copy.contains("<?"));
    let id = live["created_ids"][0].as_i64().unwrap();
    let url: String = site
        .db()
        .query_row("SELECT guid FROM wp_posts WHERE ID=?", [id], |r| r.get(0))
        .unwrap();
    let path = url.strip_prefix(BASE).unwrap();
    site.visit(path).await.expect(200);
    assert!(
        site.visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains(path)
    );
    themes::activate(&site.db(), "paper").unwrap();
    assert!(
        !site
            .visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains(path)
    );
    content(&site, copy);
    assert!(
        site.visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains(path)
    );
    content(&site, named);
    themes::activate(&site.db(), "press").unwrap();
    site.db()
        .execute("UPDATE wp_posts SET post_status='private' WHERE ID=?", [id])
        .unwrap();
    assert_eq!(
        site.api(&admin, "GET", LIST, Value::Null)
            .await
            .expect(200)
            .json()
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert!(
        !site
            .visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains("Across the water")
    );
    run(&site, root, &["--author", "1"], false);
    site.db()
        .execute("DELETE FROM wp_posts WHERE ID=?", [id])
        .unwrap();
    run(&site, root, &["--author", "1"], false);
    assert_eq!(count(&site), 1);
}
#[test]
fn regular_local_files_and_plain_figures_are_explicitly_opted_in() {
    let src = source();
    let root = src.path();
    let default = analyze(
        root,
        &Options {
            starter_patterns: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(default.report.starter_images.is_empty() && default.report.starter_patterns.is_empty());
    assert!(
        analyze(
            root,
            &Options {
                starter_patterns: false,
                ..opts()
            }
        )
        .is_err()
    );
    for (label, body) in [
        (
            "remote",
            FIXTURE.replace(
                "<?php echo esc_url( get_template_directory_uri() ); ?>",
                "https://example.invalid",
            ),
        ),
        (
            "outside",
            FIXTURE.replace("assets/images/lake.png", "assets/images/../lake.png"),
        ),
        ("linked", FIXTURE.replace("<img ", "<a><img ")),
        (
            "binding",
            FIXTURE.replace(
                "<!-- wp:image -->",
                r#"<!-- wp:image {"metadata":{"bindings":{"url":{}}}} -->"#,
            ),
        ),
        (
            "caption",
            FIXTURE.replace("</figure>", "<figcaption>More</figcaption></figure>"),
        ),
        ("missing", FIXTURE.replace("bird.png", "unknown.png")),
    ] {
        pattern(root, label, &body)
    }
    let converted = analyze(root, &opts()).unwrap();
    assert_eq!(converted.report.starter_patterns.len(), 1);
    assert_eq!(converted.report.excluded_starter_patterns.len(), 6);
    let mut raw: Value = serde_json::from_str(&converted.package).unwrap();
    for invalid in [
        "../photo.png",
        "assets/images/COM1.png",
        "assets/images/one.svg",
        "https://example.invalid/x.webp",
        "assets/images/a/b.png",
        "assets/images/empty.png?one",
    ] {
        raw["patterns"][0]["blocks"][1]["file"] = json!(invalid);
        assert!(Package::parse(&raw.to_string()).is_err(), "{invalid}");
    }
}
#[test]
fn a_late_decode_failure_rolls_back_the_batch() {
    let src = source();
    let root = src.path();
    fs::write(root.join("assets/images/lake.png"), &png(1)[..13]).unwrap();
    let site = Site::new(false);
    install(&site, root);
    run(&site, root, &["--author", "99999"], false);
    run(&site, root, &["--author", "1", "--dry-run"], false);
    assert_eq!(count(&site), 0);
    let receipts: i64 = site
        .db()
        .query_row(
            "SELECT COUNT(*) FROM wp_options WHERE option_name LIKE 'wpr_starter_image:%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(receipts, 0);
}
#[tokio::test]
async fn bundled_ipsum_about_row_uses_the_local_webp_after_site_approval() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("wp-content/themes/ipsum");
    let result = analyze(&root, &opts()).unwrap();
    // Limit this local smoke to one real bundled starter rather than importing
    // an entire collection of full-size originals in every integration run.
    let mut package: Value = serde_json::from_str(&result.package).unwrap();
    package["patterns"]
        .as_array_mut()
        .unwrap()
        .retain(|p| p["slug"] == "about-row");
    assert_eq!(package["patterns"].as_array().unwrap().len(), 1);
    let mut site = Site::new(false);
    let admin = site.admin().await;
    let theme = Package::parse(&package.to_string()).unwrap();
    theme.install(&site.db(), false).unwrap();
    themes::activate(&site.db(), "press").unwrap();
    site.reset_server();
    let review = run(&site, &root, &["--author", "1"], true);
    assert_eq!(
        review["images"][0]["file"],
        "assets/images/ipsum-portrait-editorial.webp"
    );
    assert_eq!(review["images"][0]["mime"], "image/webp");
    assert_eq!(count(&site), 0);
    let approved = run(
        &site,
        &root,
        &[
            "--author",
            "1",
            "--apply",
            review["plan_sha256"].as_str().unwrap(),
        ],
        true,
    );
    assert_eq!(approved["new_attachments"], 1);
    let entries = site
        .api(&admin, "GET", LIST, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(entries[6]["name"], "press/about-row");
    let copy = entries[6]["content"].as_str().unwrap();
    assert!(copy.contains("Portrait of the author.") && copy.contains("<!-- wp:image "));
    let path: String = site
        .db()
        .query_row(
            "SELECT filename FROM media WHERE attachment=?",
            [approved["created_ids"][0].as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    let url = format!("/wp-content/uploads/{path}");
    content(&site, r#"<!-- wp:pattern {"slug":"press/about-row"} /-->"#);
    assert!(
        site.visit("/hello-world/")
            .await
            .expect(200)
            .text()
            .contains(&url)
    );
    let payload = site.visit(&url).await;
    payload.expect(200);
    assert_eq!(
        image::guess_format(&payload.bytes).unwrap(),
        ImageFormat::WebP
    );
}

#[cfg(unix)]
#[test]
fn source_replaced_with_a_link_is_not_a_valid_image_directory() {
    let src = source();
    let site = Site::new(false);
    install(&site, src.path());
    let file = src.path().join("assets/images/lake.png");
    let actual = src.path().join("original.png");
    fs::rename(&file, &actual).unwrap();
    std::os::unix::fs::symlink(actual, file).unwrap();
    run(&site, src.path(), &["--author", "1"], false);
    assert_eq!(count(&site), 0);
}
