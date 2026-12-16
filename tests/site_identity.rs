mod common;
use common::{BASE, Client, Site};
use image::GenericImageView;
use serde_json::{Value, json};
use std::{fs, io::Cursor};
use wordpress_rust::{db, mysql, theme_convert, themes};

async fn upload(s: &Site, a: &Client, width: u32, height: u32) -> Value {
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let file = format!(r#"attachment; filename="mark-{width}x{height}.png""#);
    s.request(
        a,
        "POST",
        "/wp-json/wp/v2/media",
        &[
            ("content-type", "image/png"),
            ("content-disposition", &file),
        ],
        bytes.into_inner(),
    )
    .await
    .expect(201)
    .json()
}
async fn media(s: &Site, id: &Value) -> Value {
    s.visit(&format!("/wp-json/wp/v2/media/{id}"))
        .await
        .expect(200)
        .json()
}

#[tokio::test]
async fn settings_generate_real_icon_sizes_once_and_clear_after_media_deletion() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let fallback = s.visit("/favicon.ico").await.expect(302).headers["location"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(fallback.ends_with("/wp-includes/images/w-logo-gray-white-bg.png"));
    let reply = s.visit(fallback.strip_prefix(BASE).unwrap()).await;
    assert_eq!(reply.expect(200).headers["content-type"], "image/png");
    image::load_from_memory(&reply.bytes).unwrap();
    let logo = upload(&s, &a, 320, 100).await;
    let icon = upload(&s, &a, 512, 512).await;
    let identity = json!({"site_icon":icon["id"],"site_logo":logo["id"]});
    s.api(&Client::default(), "POST", "settings", identity.clone())
        .await
        .expect(401);
    for _ in 0..2 {
        let saved = s
            .api(&a, "POST", "settings", identity.clone())
            .await
            .expect(200)
            .json();
        assert_eq!(saved["site_icon"], icon["id"]);
        assert_eq!(saved["site_logo"], logo["id"]);
        s.reset_server();
    }
    let index = s.visit("/wp-json/").await.expect(200).json();
    assert_eq!(index["site_logo"], logo["id"]);
    assert_eq!(index["site_icon_url"], icon["source_url"]);
    assert_eq!(index["site_icon"], icon["id"]);
    assert!(index.get("_embedded").is_none());
    let joined=s.visit("/wp-json/?_embed=wp:featuredmedia&_fields=_embedded.wp:featuredmedia.id,_embedded.wp:featuredmedia.source_url").await.expect(200).json();
    assert_eq!(
        joined,
        json!({"_embedded":{"wp:featuredmedia":[{"id":logo["id"],"source_url":logo["source_url"]},{"id":icon["id"],"source_url":icon["source_url"]}]}})
    );
    let compact = s
        .visit("/wp-json/?_embed=https://api.w.org/featuredmedia&_fields=_embedded")
        .await
        .expect(200)
        .json();
    for media in compact["_embedded"]["wp:featuredmedia"].as_array().unwrap() {
        assert!(media["title"].get("raw").is_none());
        assert!(media.get("version").is_none());
        assert!(media.get("post").is_none());
    }
    let none = s
        .visit("/wp-json/?_embed=author&_fields=_embedded")
        .await
        .expect(200)
        .json();
    assert_eq!(none, json!({}));
    let links = &index["_links"]["wp:featuredmedia"];
    for (index, field) in ["site_logo", "site_icon"].iter().enumerate() {
        assert_eq!(links[index]["type"], *field);
        assert_eq!(
            links[index]["href"],
            format!("{BASE}/wp-json/wp/v2/media/{}", identity[*field])
        );
    }
    let html = s.visit("/").await.expect(200).text();
    let admin = s
        .request(&a, "GET", "/wp-admin/options-general.php", &[], vec![])
        .await
        .expect(200)
        .text();
    for fragment in [
        r#"sizes="32x32""#,
        r#"sizes="192x192""#,
        r#"rel="apple-touch-icon""#,
        "msapplication-TileImage",
    ] {
        assert!(
            html.contains(fragment) && admin.contains(fragment),
            "missing {fragment}"
        );
    }
    assert!(html.contains(r#"alt="Testing &amp; Notes""#));
    assert!(html.contains(logo["source_url"].as_str().unwrap()));
    let fresh = media(&s, &icon["id"]).await;
    let sizes = &fresh["media_details"]["sizes"];
    for size in [32, 180, 192, 270] {
        let path = sizes[format!("site_icon-{size}")]["source_url"]
            .as_str()
            .unwrap();
        assert!(html.contains(path) && admin.contains(path));
        let r = s.visit(path.strip_prefix(BASE).unwrap()).await;
        assert_eq!(
            image::load_from_memory(&r.expect(200).bytes)
                .unwrap()
                .dimensions(),
            (size, size)
        );
    }
    let small = sizes["site_icon-32"]["source_url"].as_str().unwrap();
    assert_eq!(
        s.visit("/favicon.ico").await.expect(302).headers["location"],
        small
    );
    s.api(&a, "POST", "settings", identity).await.expect(200);
    assert_eq!(
        media(&s, &icon["id"]).await["media_details"]["sizes"],
        *sizes
    );
    for file in [icon, logo] {
        s.api(
            &a,
            "DELETE",
            &format!("media/{}?force=true", file["id"]),
            Value::Null,
        )
        .await
        .expect(200);
    }
    s.visit(small.strip_prefix(BASE).unwrap()).await.expect(404);
    let blank = s
        .visit("/wp-json/?_fields=site_icon,site_icon_url,site_logo")
        .await
        .expect(200)
        .json();
    assert_eq!(
        blank,
        json!({"site_icon":0,"site_icon_url":"","site_logo":0})
    );
    assert_eq!(
        s.visit("/favicon.ico").await.expect(302).headers["location"],
        fallback
    );
    assert!(!s.visit("/").await.text().contains("custom-logo"));
    for key in ["site_logo", "site_icon"] {
        assert_eq!(db::opt(&s.db(), key, "unset").unwrap(), "0");
    }
}

#[tokio::test]
async fn invalid_private_and_missing_media_cannot_brand_public_routes() {
    let s = Site::new(true);
    let a = s.admin().await;
    let wide = upload(&s, &a, 560, 512).await;
    let small = upload(&s, &a, 511, 511).await;
    let icon = upload(&s, &a, 512, 512).await;
    for bad in [
        small["id"].clone(),
        wide["id"].clone(),
        json!(99),
        json!(-9),
        json!("https://example.test/img.png"),
    ] {
        s.api(
            &a,
            "POST",
            "settings",
            json!({"description":"rejected","site_icon":bad}),
        )
        .await
        .expect(400);
    }
    assert_ne!(db::opt(&s.db(), "blogdescription", "").unwrap(), "rejected");
    s.api(
        &a,
        "POST",
        "settings",
        json!({"site_icon":icon["id"],"site_logo":50000}),
    )
    .await
    .expect(400);
    assert!(media(&s, &icon["id"]).await["media_details"]["sizes"]["site_icon-32"].is_null());
    let values = json!({"site_icon":icon["id"],"site_logo":icon["id"]});
    s.api(&a, "POST", "settings", values.clone())
        .await
        .expect(200);
    let icon_path = s.visit("/favicon.ico").await.expect(302).headers["location"]
        .to_str()
        .unwrap()
        .to_owned();
    s.db()
        .execute(
            "UPDATE wp_posts SET post_status='private' WHERE ID=?",
            [icon["id"].as_i64().unwrap()],
        )
        .unwrap();
    s.api(&a, "POST", "settings", values).await.expect(400);
    let index = s.visit("/wp-json/").await.expect(200).json();
    assert_eq!(index["site_icon_url"], "");
    assert_eq!(index["site_logo"], 0);
    assert!(index["_links"]["wp:featuredmedia"].is_null());
    let public = s.visit("/").await.expect(200).text();
    assert!(
        !public.contains("apple-touch-icon")
            && !public.contains(icon["source_url"].as_str().unwrap())
    );
    s.visit(icon_path.strip_prefix(BASE).unwrap())
        .await
        .expect(404);
    s.api(
        &a,
        "POST",
        "settings",
        json!({"site_logo":0,"site_icon":"0"}),
    )
    .await
    .expect(200);
}

#[tokio::test]
async fn content_block_template_part_and_theme_slot_share_the_public_logo() {
    let s = Site::new(true);
    let a = s.admin().await;
    let m = upload(&s, &a, 320, 100).await;
    s.api(
        &a,
        "POST",
        &format!("media/{}", m["id"]),
        json!({"alt_text":"A & B <mark>"}),
    )
    .await
    .expect(200);
    s.api(&a, "POST", "settings", json!({"site_logo":m["id"]}))
        .await
        .expect(200);
    let preview = s
        .api(
            &a,
            "POST",
            "block-renderer/core/site-logo",
            json!({"attributes":{"width":96,"isLink":false}}),
        )
        .await
        .expect(200)
        .json();
    let block = preview["rendered"].as_str().unwrap();
    for want in [
        r#"width="96""#,
        r#"height="30""#,
        "A &amp; B &lt;mark&gt;",
        "wp-block-site-logo",
    ] {
        assert!(block.contains(want), "missing {want}: {block}")
    }
    assert!(!block.contains("<a "));
    let post = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"status":"publish","title":"Logo","content":"<!-- wp:site-logo /-->"}),
        )
        .await
        .expect(201)
        .json();
    assert!(
        post["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("custom-logo-link")
    );
    let part = r#"<!-- wp:group --><header class="fixture"><!-- wp:site-logo {"isLink":false} /--></header><!-- /wp:group -->"#;
    s.api(
        &a,
        "POST",
        "template-parts",
        json!({"slug":"header","content":part}),
    )
    .await
    .expect(201);
    let doc = s.visit("/").await.expect(200).text();
    let area = doc
        .split_once(r#"<header class="fixture">"#)
        .unwrap()
        .1
        .split_once("</header>")
        .unwrap()
        .0;
    assert!(area.contains("custom-logo") && !area.contains("custom-logo-link"));
    let ts = include_str!("../themes/dist/fieldnotes.wpr.json")
        .replace("{{siteLink}}", "{{siteLogo}}{{siteLink}}");
    themes::Package::parse(&ts)
        .unwrap()
        .install(&s.db(), false)
        .unwrap();
    s.api(&a, "POST", "settings", json!({"theme":"fieldnotes"}))
        .await
        .expect(200);
    let html = s.visit("/").await.expect(200).text();
    assert!(html.contains("custom-logo-link") && html.contains("field-mast"));
    s.api(&a, "POST", "settings", json!({"site_logo":0}))
        .await
        .expect(200);
    assert!(!s.visit("/").await.text().contains("custom-logo"));
}

#[tokio::test]
async fn sql_identity_settings_are_opt_in_and_require_available_images() {
    let sql = format!(
        "{}\nINSERT INTO lab_options VALUES (501,'site_icon','6','yes'),(502,'site_logo','6','yes');",
        include_str!("fixtures/wordpress-7.2.sql")
    );
    for (media, settings) in [(true, true), (false, true), (true, false)] {
        let s = Site::new(true);
        let root = s.temp.path().join("uploads");
        fs::create_dir_all(root.join("2026/11")).unwrap();
        if media {
            image::RgbImage::new(512, 512)
                .save(root.join("2026/11/cover.png"))
                .unwrap();
        }
        let report = mysql::import(
            &s.db(),
            BASE,
            &sql,
            &mysql::Options {
                prefix: Some("lab_"),
                uploads: Some(&root),
                settings,
                ..Default::default()
            },
        )
        .unwrap();
        let index = s.visit("/wp-json/").await.expect(200).json();
        for key in ["site_logo", "site_icon"] {
            assert_eq!(
                report.applied_settings.iter().any(|k| k == key),
                media && settings
            );
            assert_eq!(
                report.unsupported_settings.iter().any(|k| k == key),
                !media && settings
            );
            assert_eq!(index[key], if media && settings { 6 } else { 0 });
        }
    }
}

#[test]
fn block_theme_and_classic_tag_convert_to_safe_slots() {
    for classic in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("identity");
        fs::create_dir(&src).unwrap();
        fs::write(
            src.join("style.css"),
            "/*\nTheme Name: Identity\nLicense: GPL-2.0-or-later\n*/",
        )
        .unwrap();
        if classic {
            fs::write(
                src.join("index.php"),
                "<?php the_custom_logo(); ?><main><?php the_content(); ?></main>",
            )
            .unwrap();
        } else {
            fs::create_dir(src.join("templates")).unwrap();
            fs::write(
                src.join("templates/index.html"),
                r#"<!-- wp:site-logo {"isLink":false} /--><!-- wp:post-content /-->"#,
            )
            .unwrap();
        }
        let result = theme_convert::analyze(&src, &Default::default()).unwrap();
        let expected = if classic {
            "{{siteLogo}}"
        } else {
            "{{siteLogoImage}}"
        };
        assert!(result.package.contains(expected), "{}", result.package);
        themes::Package::parse(&result.package).unwrap();
    }
}
