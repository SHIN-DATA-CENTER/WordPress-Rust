mod common;
use common::{BASE, Client, Site};
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::Cursor};
use wordpress_rust::{db, mysql};

fn jpeg(w: u32, h: u32, orientation: u8) -> Vec<u8> {
    // Four greys and a tiny, synthetic little-endian TIFF IFD containing only
    // Orientation. No camera files or site data are used by these tests.
    let pic = RgbImage::from_fn(w, h, |x, y| {
        let tone = [24, 80, 160, 226][usize::from(x >= w / 2) + 2 * usize::from(y >= h / 2)];
        Rgb([tone; 3])
    });
    let mut buf = Cursor::new(Vec::new());
    pic.write_to(&mut buf, ImageFormat::Jpeg).unwrap();
    let mut result = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34];
    result.extend_from_slice(b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0");
    result.extend_from_slice(&[orientation, 0, 0, 0, 0, 0, 0, 0]);
    result.extend_from_slice(&buf.into_inner()[2..]);
    result
}

async fn upload(s: &Site, a: &Client, w: u32, h: u32, orientation: u8) -> Value {
    s.request(
        a,
        "POST",
        "/wp-json/wp/v2/media",
        &[
            ("content-type", "image/jpeg"),
            ("content-disposition", "attachment; filename=sample.jpg"),
        ],
        jpeg(w, h, orientation),
    )
    .await
    .expect(201)
    .json()
}
async fn pixels(s: &Site, size: &Value) -> RgbImage {
    let path = size["source_url"]
        .as_str()
        .unwrap()
        .strip_prefix(BASE)
        .unwrap();
    let response = s.visit(path).await;
    let bytes = &response.expect(200).bytes;
    assert!(!bytes.windows(6).any(|x| x == b"Exif\0\0"));
    let img = image::load_from_memory(bytes).unwrap().into_rgb8();
    assert_eq!(json!(img.width()), size["width"]);
    assert_eq!(json!(img.height()), size["height"]);
    img
}

#[tokio::test]
async fn every_jpeg_orientation_is_normalized_before_full_and_thumbnail_storage() {
    let s = Site::new(true);
    let a = s.admin().await;
    let expected = [
        [24, 80, 160, 226],
        [80, 24, 226, 160],
        [226, 160, 80, 24],
        [160, 226, 24, 80],
        [24, 160, 80, 226],
        [160, 24, 226, 80],
        [226, 80, 160, 24],
        [80, 226, 24, 160],
    ];
    for orientation in 1..=8u8 {
        let data = upload(&s, &a, 240, 160, orientation).await;
        let info = &data["media_details"];
        let dims = if orientation >= 5 {
            (160, 240)
        } else {
            (240, 160)
        };
        assert_eq!(info["width"], dims.0);
        assert_eq!(info["height"], dims.1);
        for (size, bounds) in [("full", dims), ("thumbnail", (150, 150))] {
            let pixel = pixels(&s, &info["sizes"][size]).await;
            assert_eq!(pixel.dimensions(), bounds);
            for ((x, y), tone) in [
                (8, 8),
                (bounds.0 - 8, 8),
                (8, bounds.1 - 8),
                (bounds.0 - 8, bounds.1 - 8),
            ]
            .into_iter()
            .zip(expected[usize::from(orientation) - 1])
            {
                assert!(
                    pixel.get_pixel(x, y)[0].abs_diff(tone) < 8,
                    "{orientation} {size} {x}/{y}"
                );
            }
        }
    }
}

#[tokio::test]
async fn size_options_disable_fit_or_crop_and_preserve_already_generated_files() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let before = s
        .api(&a, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(before["thumbnail_size_w"], 150);
    assert_eq!(before["thumbnail_crop"], true);
    assert_eq!(before["medium_large_size_h"], 0);
    let schema = s
        .api(&a, "OPTIONS", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(
        schema["schema"]["properties"]["medium_size_w"]["maximum"],
        2048
    );
    for bad in [
        json!({"thumbnail_size_w":55,"medium_size_h":-1}),
        json!({"large_size_h":2049}),
        json!({"medium_size_w":"NaN"}),
        json!({"thumbnail_crop":"sometimes"}),
    ] {
        s.api(&a, "POST", "settings", bad).await.expect(400);
    }
    assert_eq!(
        s.api(&a, "GET", "settings", Value::Null)
            .await
            .expect(200)
            .json(),
        before
    );
    let options = json!({"thumbnail_size_w":120,"thumbnail_size_h":"80","thumbnail_crop":false,
        "medium_size_w":0,"medium_size_h":0,"medium_large_size_w":0,"medium_large_size_h":240});
    s.api(&Client::default(), "POST", "settings", options.clone())
        .await
        .expect(401);
    s.api(&a, "POST", "settings", options).await.expect(200);
    s.reset_server();
    let image = upload(&s, &a, 800, 400, 6).await;
    let sizes = &image["media_details"]["sizes"];
    assert_eq!(pixels(&s, &sizes["full"]).await.dimensions(), (400, 800));
    assert_eq!(pixels(&s, &sizes["thumbnail"]).await.dimensions(), (40, 80));
    assert_eq!(
        pixels(&s, &sizes["medium_large"]).await.dimensions(),
        (120, 240)
    );
    assert!(sizes.get("medium").is_none());
    let route = format!("media/{}", image["id"]);
    s.api(
        &a,
        "POST",
        "settings",
        json!({"thumbnail_crop":true,"medium_size_w":120,"medium_size_h":240}),
    )
    .await
    .expect(200);
    let updated = s
        .api(&a, "GET", &format!("{route}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(updated["missing_image_sizes"], json!(["medium"]));
    let repair = s
        .api(
            &a,
            "POST",
            &format!("{route}/post-process"),
            json!({"action":"create-image-subsizes","version":image["version"]}),
        )
        .await
        .expect(200)
        .json();
    let repaired = &repair["media_details"]["sizes"];
    assert_eq!(repair["missing_image_sizes"], json!([]));
    for key in ["full", "thumbnail", "medium_large"] {
        assert_eq!(repaired[key], sizes[key])
    }
    assert_eq!(
        pixels(&s, &repaired["medium"]).await.dimensions(),
        (120, 240)
    );
    let urls = repaired
        .as_object()
        .unwrap()
        .values()
        .map(|v| v["source_url"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(urls.len(), 4);
    let copy = s
        .api(
            &a,
            "POST",
            &format!("{route}/edit"),
            json!({"src":image["source_url"],"rotation":90}),
        )
        .await
        .expect(201)
        .json();
    let edited = &copy["media_details"]["sizes"];
    assert_eq!(pixels(&s, &edited["full"]).await.dimensions(), (800, 400));
    assert_eq!(
        pixels(&s, &edited["thumbnail"]).await.dimensions(),
        (120, 80)
    );
}

#[tokio::test]
async fn landscape_and_portrait_follow_width_only_medium_large_and_high_density_limits() {
    let s = Site::new(true);
    let a = s.admin().await;
    let landscape = upload(&s, &a, 2200, 80, 1).await;
    let portrait = upload(&s, &a, 2200, 80, 6).await;
    let wide = &landscape["media_details"]["sizes"];
    let tall = &portrait["media_details"]["sizes"];
    assert_eq!(wide["thumbnail"]["width"], 150);
    assert_eq!(wide["thumbnail"]["height"], 80);
    assert_eq!(wide["medium_large"]["width"], 768);
    assert!(tall.get("medium_large").is_none());
    for target in [1536, 2048] {
        let key = format!("{target}x{target}");
        assert_eq!(wide[&key]["width"], target);
        assert_eq!(tall[&key]["height"], target);
    }
    assert_eq!(landscape["missing_image_sizes"], json!([]));
    assert_eq!(portrait["missing_image_sizes"], json!([]));
}

#[test]
fn mysql_settings_apply_before_imported_files_and_roll_back_on_dry_run() {
    let s = Site::new(true);
    let files = s.temp.path().join("uploads");
    std::fs::create_dir_all(files.join("2026/11")).unwrap();
    RgbImage::new(600, 400)
        .save(files.join("2026/11/cover.png"))
        .unwrap();
    let mut sql = include_str!("fixtures/wordpress-7.2.sql").to_owned();
    sql.push_str("\nINSERT INTO lab_options(option_name,option_value) VALUES ('thumbnail_size_w','90'),('thumbnail_size_h','80'),('thumbnail_crop','0'),('medium_size_w','0'),('medium_size_h','0'),('large_size_h','99999');");
    let conn = s.db();
    let before = db::opt(&conn, "thumbnail_size_w", "unset").unwrap();
    for dry_run in [true, false] {
        let report = mysql::import(
            &conn,
            BASE,
            &sql,
            &mysql::Options {
                prefix: Some("lab_"),
                settings: true,
                uploads: Some(&files),
                dry_run,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            report
                .unsupported_settings
                .iter()
                .any(|s| s == "large_size_h")
        );
        assert!(
            report
                .applied_settings
                .iter()
                .any(|s| s == "thumbnail_crop")
        );
        if dry_run {
            assert_eq!(db::opt(&conn, "thumbnail_size_w", "unset").unwrap(), before);
            assert_eq!(
                conn.query_row("SELECT count(*) FROM media_sizes", [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
    }
    assert_eq!(db::opt(&conn, "thumbnail_size_w", "").unwrap(), "90");
    let size: (i64, i64) = conn
        .query_row(
            "SELECT width,height FROM media_sizes WHERE size='thumbnail'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(size, (90, 60));
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM media_sizes WHERE size='medium'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}
