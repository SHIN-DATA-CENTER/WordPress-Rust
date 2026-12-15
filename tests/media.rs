mod common;
use common::*;
use serde_json::{Value, json};
use std::io::Cursor;
fn wave() -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&52u32.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&[128; 16]);
    out
}
const UPLOAD: &str = "/wp-json/wp/v2/media";
#[tokio::test]
async fn multipart_ingest_metadata_and_image_cleanup() {
    let s = Site::new(true);
    let a = s.admin().await;
    let mut data = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(160, 220)
        .write_to(&mut data, image::ImageFormat::Png)
        .unwrap();
    let boundary = "WPR-Native-7-2";
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let mut bytes = vec![];
    for (key, v) in [
        ("caption", "Caption"),
        ("description", "Description"),
        ("title", "本の表紙"),
        ("alt_text", "Red cover"),
    ] {
        bytes.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{v}\r\n"
            )
            .as_bytes(),
        );
    }
    bytes.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"表紙.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes());
    bytes.extend_from_slice(data.get_ref());
    bytes.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let headers = [("content-type", content_type.as_str())];
    s.request(&Client::default(), "POST", UPLOAD, &headers, bytes.clone())
        .await
        .expect(401);
    let r = s.request(&a, "POST", UPLOAD, &headers, bytes).await;
    let p = r.expect(201).json();
    assert_eq!(p["title"]["raw"], "本の表紙");
    assert_eq!(p["caption"]["raw"], "Caption");
    assert_eq!(p["description"]["raw"], "Description");
    assert_eq!(p["alt_text"], "Red cover");
    assert_eq!(p["media_details"]["sizes"]["thumbnail"]["width"], 150);
    assert_eq!(r.headers["x-wp-upload-attachment-id"], p["id"].to_string());
    assert_eq!(
        r.headers["location"],
        format!("{BASE}/wp-json/wp/v2/media/{}", p["id"])
    );
    let url = url::Url::parse(p["source_url"].as_str().unwrap()).unwrap();
    let img = s.visit(url.path()).await;
    assert_eq!(img.expect(200).headers["content-type"], "image/png");
    s.api(
        &a,
        "DELETE",
        &format!("media/{}?force=true", p["id"]),
        Value::Null,
    )
    .await
    .expect(200);
    s.visit(url.path()).await.expect(404);
}
#[tokio::test]
async fn playback_uses_single_ranges_and_mime_filters() {
    let s = Site::new(true);
    let a = s.admin().await;
    let headers = [
        ("content-type", "audio/wav"),
        ("content-disposition", "attachment; filename=sample.wav"),
    ];
    let raw = wave();
    let file = s
        .request(&a, "POST", UPLOAD, &headers, raw.clone())
        .await
        .expect(201)
        .json();
    assert_eq!(file["media_type"], "file");
    assert_eq!(file["mime_type"], "audio/wav");
    assert_eq!(file["media_details"]["filesize"], 60);
    let path = file["source_url"]
        .as_str()
        .unwrap()
        .strip_prefix(BASE)
        .unwrap();
    let anon = Client::default();
    let body = s.visit(path).await;
    assert_eq!(body.expect(200).bytes, raw);
    assert_eq!(body.headers["accept-ranges"], "bytes");
    for (range, start, end) in [
        ("bytes=0-3", 0, 3),
        ("bytes=-8", 52, 59),
        ("bytes=44-", 44, 59),
        ("bytes=40-1000", 40, 59),
    ] {
        let part = s
            .request(&anon, "GET", path, &[("range", range)], vec![])
            .await;
        assert_eq!(
            part.expect(206).headers["content-range"],
            format!("bytes {start}-{end}/60")
        );
        assert_eq!(part.bytes, raw[start..=end]);
    }
    let bad = s
        .request(&anon, "GET", path, &[("range", "bytes=100-105")], vec![])
        .await;
    assert_eq!(bad.expect(416).headers["content-range"], "bytes */60");
    let head = s.request(&anon, "HEAD", path, &[], vec![]).await;
    assert!(head.expect(200).bytes.is_empty());
    assert_eq!(head.headers["content-length"], "60");
    let view = s
        .visit(&format!("/?attachment_id={}", file["id"]))
        .await
        .expect(200)
        .text();
    assert!(view.contains("<audio controls") && view.contains(path));
    let audio = s
        .api(&anon, "GET", "media?media_type=audio", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(audio[0]["id"], file["id"]);
    let images = s
        .api(&anon, "GET", "media?media_type=image", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(images, json!([]));
    s.api(
        &a,
        "POST",
        "posts",
        json!({"title":"A file is not a featured image","featured_media":file["id"]}),
    )
    .await
    .expect(400);
}
#[tokio::test]
async fn pdf_is_download_only_and_mismatched_file_types_are_rejected() {
    let s = Site::new(true);
    let a = s.admin().await;
    let pdf = b"%PDF-1.4\n% Synthetic document for disposition tests\n%%EOF\n".to_vec();
    let headers = [
        ("content-type", "application/pdf"),
        ("content-disposition", "attachment; filename=notes.pdf"),
    ];
    s.request(&a, "POST", UPLOAD, &headers, wave())
        .await
        .expect(400);
    let p = s
        .request(&a, "POST", UPLOAD, &headers, pdf.clone())
        .await
        .expect(201)
        .json();
    let path = p["source_url"]
        .as_str()
        .unwrap()
        .strip_prefix(BASE)
        .unwrap();
    let r = s.visit(path).await;
    assert_eq!(r.expect(200).bytes, pdf);
    assert!(
        r.headers["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert!(
        r.headers["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    assert_eq!(r.headers["x-content-type-options"], "nosniff");
}
#[tokio::test]
async fn image_modifiers_create_a_fresh_attachment_and_leave_the_original_intact() {
    let s = Site::new(true);
    let a = s.admin().await;
    let mut data = Cursor::new(vec![]);
    let image =
        image::RgbImage::from_fn(400, 200, |x, y| image::Rgb([(x % 256) as u8, y as u8, 4]));
    image.write_to(&mut data, image::ImageFormat::Png).unwrap();
    let headers = [
        ("content-type", "image/png"),
        ("content-disposition", "attachment; filename=frame.png"),
    ];
    let original = s
        .request(
            &a,
            "POST",
            "/wp-json/wp/v2/media?alt_text=Lake",
            &headers,
            data.into_inner(),
        )
        .await
        .expect(201)
        .json();
    let source = original["source_url"].as_str().unwrap();
    let original_url = source.strip_prefix(BASE).unwrap();
    let before = s.visit(original_url).await.expect(200).bytes.clone();
    let route = format!("media/{}/edit", original["id"]);
    let edit = json!({"src":source,"modifiers":[{"type":"rotate","args":{"angle":90}},{"type":"crop","args":{"left":25,"top":0,"width":50,"height":75}},{"type":"flip","args":{"flip":{"horizontal":true}}}]});
    s.api(&Client::default(), "POST", &route, edit.clone())
        .await
        .expect(401);
    let copy = s.api(&a, "POST", &route, edit).await.expect(201).json();
    assert_ne!(copy["id"], original["id"]);
    assert_ne!(copy["source_url"], source);
    assert_eq!(copy["media_details"]["width"], 100);
    assert_eq!(copy["media_details"]["height"], 300);
    assert_eq!(copy["alt_text"], "Lake");
    assert_eq!(copy["media_details"]["sizes"]["thumbnail"]["height"], 150);
    let bytes = s
        .visit(
            copy["source_url"]
                .as_str()
                .unwrap()
                .strip_prefix(BASE)
                .unwrap(),
        )
        .await
        .expect(200)
        .bytes
        .clone();
    let result = image::load_from_memory(&bytes).unwrap().into_rgb8();
    assert_eq!(result.get_pixel(0, 0), image.get_pixel(0, 50));
    assert_eq!(s.visit(original_url).await.expect(200).bytes, before);
    s.api(&a, "POST", &route, json!({"src":source,"rotation":42}))
        .await
        .expect(400);
    s.api(
        &a,
        "POST",
        &route,
        json!({"src":source,"x":50,"y":0,"width":90,"height":100}),
    )
    .await
    .expect(400);
    let files = s
        .api(&a, "GET", "media", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(files.as_array().unwrap().len(), 2);
}
#[tokio::test]
async fn classic_gallery_and_local_audio_shortcodes_render_without_altering_raw_markup() {
    let s = Site::new(true);
    let a = s.admin().await;
    let mut data = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(200, 200)
        .write_to(&mut data, image::ImageFormat::Png)
        .unwrap();
    let image = s
        .request(
            &a,
            "POST",
            "/wp-json/wp/v2/media?caption=Orbit&alt_text=Planets",
            &[
                ("content-type", "image/png"),
                ("content-disposition", "attachment; filename=cover.png"),
            ],
            data.into_inner(),
        )
        .await
        .expect(201)
        .json();
    let audio = s
        .request(
            &a,
            "POST",
            UPLOAD,
            &[
                ("content-type", "audio/wav"),
                ("content-disposition", "attachment; filename=tone.wav"),
            ],
            wave(),
        )
        .await
        .expect(201)
        .json();
    let original = format!(
        r#"[gallery ids="{}" size="thumbnail" link="file"]
[caption width="250"]A caption[/caption]
[audio src="{}"][/audio]
[playlist ids="{}"]
<pre>[gallery ids="{}"]</pre> [[gallery]] [custom-tag]"#,
        image["id"],
        audio["source_url"].as_str().unwrap(),
        audio["id"],
        image["id"]
    );
    let result = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"status":"publish","title":"Album","content":original}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(result["content"]["raw"], original);
    let page = s.visit("/album/").await.expect(200).text();
    for expected in [
        "gallery-columns-3",
        "Planets",
        "Orbit",
        "wp-caption",
        "wp-playlist",
        "<audio",
        "150x150",
        "[gallery]",
        "[custom-tag]",
    ] {
        assert!(page.contains(expected), "missing {expected}: {page}");
    }
    assert_eq!(page.matches("<audio").count(), 2);
    assert_eq!(page.matches("class=\"gallery-item\"").count(), 1);
    assert!(page.contains("<pre>[gallery"));
}
