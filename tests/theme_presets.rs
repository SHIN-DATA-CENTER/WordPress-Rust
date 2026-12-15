mod common;
use common::Site;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use wordpress_rust::{
    theme_convert::{Options, analyze},
    themes::{self, Package},
};

fn shipped(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("wp-content/themes")
        .join(name)
}
fn css_url(html: &str) -> String {
    let base = html
        .split("data-theme-module=\"")
        .nth(1)
        .unwrap()
        .split("/theme.js")
        .next()
        .unwrap();
    format!("{base}/style.css")
}
#[tokio::test]
async fn block_theme_packages_emit_real_scoped_preset_rules_for_all_bundled_block_themes() {
    let mut site = Site::new(true);
    let a = site.admin().await;
    let p=site.api(&a,"POST","posts",json!({
        "title":"Colored sample","slug":"colored-sample","status":"publish",
        "content":"<!-- wp:paragraph {\"fontSize\":\"large\"} --><p class=\"has-large-font-size has-accent-1-color\">Style survived</p><!-- /wp:paragraph -->"
    })).await.expect(201).json();
    assert!(p["id"].is_number());
    let mut classes = 0;
    for name in [
        "ipsum",
        "twentytwentyfive",
        "twentytwentyfour",
        "twentytwentythree",
        "twentytwentytwo",
    ] {
        let folder = shipped(name);
        let original: Value =
            serde_json::from_slice(&fs::read(folder.join("theme.json")).unwrap()).unwrap();
        let built = analyze(&folder, &Options::default()).unwrap();
        assert!(built.report.installable, "{name}: {:?}", built.report.fatal);
        assert!(
            built
                .report
                .mapped_style_properties
                .contains("/styles/typography/fontFamily")
        );
        assert!(built.report.preset_classes.contains("has-large-font-size"));
        let palette = original["settings"]["color"]["palette"].as_array().unwrap();
        for token in palette {
            let key = token["slug"].as_str().unwrap();
            for suffix in ["color", "background-color", "border-color"] {
                assert!(
                    built
                        .report
                        .preset_classes
                        .contains(&format!("has-{key}-{suffix}")),
                    "{name}: {key}"
                );
            }
        }
        if original["settings"]["color"]["defaultPalette"] == false {
            assert!(!built.report.preset_classes.contains("has-vivid-red-color"));
        } else {
            assert!(built.report.preset_classes.contains("has-vivid-red-color"));
        }
        classes += built.report.preset_classes.len();
        let package = Package::parse(&built.package).unwrap();
        package.install(&site.db(), false).unwrap();
        themes::activate(&site.db(), &package.slug).unwrap();
        site.reset_server();
        let page = site.visit("/colored-sample/").await.expect(200).text();
        assert!(
            page.contains("has-large-font-size") && page.contains("Style survived"),
            "{name}"
        );
        let sheet = css_url(&page);
        let style = site.visit(&sheet).await.expect(200).text();
        assert!(style.contains(&format!("body.{} .has-large-font-size{{font-size:var(--wp--preset--font-size--large) !important}}",package.slug)));
        assert!(!style.contains("var:preset|"));
        if name == "ipsum" {
            assert!(style.contains(".has-gradient-1-gradient-background{background:var(--wp--preset--gradient--gradient-1) !important}"));
            assert!(style.contains(
                ".has-accent-1-color{color:var(--wp--preset--color--accent-1) !important}"
            ));
        }
        if name == "twentytwentyfive" {
            assert!(style.contains("font-family:var(--wp--preset--font-family--manrope)"));
            assert!(style.contains("font-size:var(--wp--preset--font-size--large);"));
            assert!(style.contains("h1{font-size:var(--wp--preset--font-size--xx-large);"));
            let font = &built.report.converted_assets["assets/fonts/manrope/Manrope-VariableFont_wght.woff2"];
            assert!(style.contains(font));
            let asset = sheet.replace("/style.css", &format!("/{font}"));
            assert_eq!(
                site.visit(&asset).await.expect(200).headers["content-type"],
                "font/woff2"
            );
        }
        println!(
            "{name}: {} preset classes, {} mapped style properties",
            built.report.preset_classes.len(),
            built.report.mapped_style_properties.len()
        );
    }
    assert!(classes > 120);
}

fn fixture(root: &Path, theme: Value) {
    fs::create_dir(root.join("templates")).unwrap();
    fs::write(root.join("style.css"),"/*\nTheme Name: Preset Example\nAuthor: Local fixture\nText Domain: preset-example\nVersion: 1\nLicense: GPL-2.0-or-later\n*/").unwrap();
    fs::write(
        root.join("templates/index.html"),
        "<main><!-- wp:post-content /--></main>",
    )
    .unwrap();
    fs::write(root.join("theme.json"), theme.to_string()).unwrap();
}

#[test]
fn only_approved_presets_and_element_properties_compile_in_js_and_ts_modes() {
    let temp = tempfile::tempdir().unwrap();
    fixture(
        temp.path(),
        json!({"version":3,"settings":{
        "color":{"defaultPalette":false,"defaultGradients":false,"palette":[
            {"slug":"leaf","color":"#123abc"},{"slug":"not.allowed","color":"#efefef"},
            {"slug":"remote","color":"url(https://example.test/icon.png)"}],
            "gradients":[{"slug":"wash","gradient":"linear-gradient(to right, #123abc 0%, #fefefe 100%)"},
                         {"slug":"skipped","gradient":"linear-gradient(to right, var(--wp--preset--color--undefined), #fff)"}]},
        "typography":{"defaultFontSizes":false,"fontSizes":[{"slug":"title","size":"clamp(1.5rem, 3vw, 2rem)"}],
            "fontFamilies":[{"slug":"serif","fontFamily":"\"Example Serif\", serif"}]},
        "spacing":{"spacingSizes":[{"slug":"40","size":"min(2rem, 4vw)"}]},
        "layout":{"contentSize":"720px","wideSize":"1200px"}},
        "styles":{"color":{"text":"var:preset|color|leaf","background":"var:preset|color|unknown"},
            "typography":{"fontFamily":"var:preset|font-family|serif","fontSize":"var:preset|font-size|title",
                          "lineHeight":1.5,"fontWeight":"400"},
            "elements":{"link":{"color":{"text":"var(--wp--preset--color--leaf)"}},"h3":{"typography":{"fontSize":"var:preset|color|leaf"}}}}}),
    );
    for javascript in [true, false] {
        let result = analyze(
            temp.path(),
            &Options {
                javascript,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.report.installable, "{:?}", result.report.fatal);
        assert_eq!(result.report.ignored_style_presets, 3);
        assert_eq!(result.report.preset_classes.len(), 6);
        assert!(
            result
                .report
                .unresolved_style_properties
                .contains("/styles/color/background")
        );
        assert!(
            result
                .report
                .unresolved_style_properties
                .contains("/styles/elements/h3/typography/fontSize")
        );
        let manifest: Value = serde_json::from_str(&result.package).unwrap();
        let style = manifest["style"].as_str().unwrap();
        assert!(style.contains("--wp--preset--spacing--40:min(2rem, 4vw);"));
        assert!(style.contains("--ink:var(--wp--preset--color--leaf);"));
        assert!(style.contains("a:not(.button){color:var(--wp--preset--color--leaf);"));
        assert!(style.contains("line-height:1.5;"));
        assert!(
            !style.contains("example.test")
                && !style.contains("skipped")
                && !style.contains(".has-vivid-red-color")
        );
        assert!(result.source.contains("has-title-font-size"));
        assert_eq!(result.source.contains("satisfies WprTheme"), !javascript);
    }
}

#[test]
fn bounded_preset_budget_is_explicit_and_never_creates_invalid_packages() {
    let dir = tempfile::tempdir().unwrap();
    let palette = (0..180)
        .map(|i| json!({"slug":format!("sample-{i}"),"color":"#123"}))
        .collect::<Vec<_>>();
    fixture(
        dir.path(),
        json!({"version":3,"settings":{"color":{"defaultPalette":false,"defaultGradients":false,"palette":palette},
                      "typography":{"defaultFontSizes":false}}}),
    );
    let result = analyze(dir.path(), &Options::default()).unwrap();
    assert_eq!(result.report.ignored_style_presets, 68);
    assert_eq!(result.report.preset_classes.len(), 112 * 3);
    assert!(result.report.partial && result.report.installable);
    Package::parse(&result.package).unwrap();
}
