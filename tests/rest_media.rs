mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::io::Cursor;

const UPLOAD: &str = "/wp-json/wp/v2/media";
async fn image(s: &Site, a: &Client, slug: &str, w: u32, h: u32) -> Value {
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(w, h)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    s.request(
        a,
        "POST",
        &format!("{UPLOAD}?title=Test&slug={slug}&alt_text=Blue"),
        &[
            ("content-type", "image/png"),
            ("content-disposition", "attachment; filename=sample.png"),
        ],
        bytes.into_inner(),
    )
    .await
    .expect(201)
    .json()
}
async fn pdf(s: &Site, a: &Client) -> Value {
    s.request(
        a,
        "POST",
        UPLOAD,
        &[
            ("content-type", "application/pdf"),
            ("content-disposition", "attachment; filename=spec.pdf"),
        ],
        b"%PDF-1.4\n% Synthetic document for disposition tests\n%%EOF\n".to_vec(),
    )
    .await
    .expect(201)
    .json()
}
async fn read(s: &Site, a: &Client, route: &str) -> Value {
    s.api(a, "GET", route, Value::Null).await.expect(200).json()
}
async fn files(s: &Site, item: &Value) -> Vec<(String, Vec<u8>)> {
    let mut paths = Vec::new();
    for size in item["media_details"]["sizes"].as_object().unwrap().values() {
        let url = size["source_url"].as_str().unwrap();
        let path = url.strip_prefix(BASE).unwrap();
        paths.push((
            url.to_owned(),
            s.visit(path).await.expect(200).bytes.clone(),
        ));
    }
    paths
}

#[tokio::test]
async fn recovery_only_backfills_missing_derivatives_once_and_preserves_every_other_byte() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let guest = Client::default();
    let original = image(&s, &a, "coast", 1100, 310).await;
    let id = original["id"].as_i64().unwrap();
    let version = original["version"].as_i64().unwrap();
    assert_eq!(original["missing_image_sizes"], json!([]));
    let original_files = files(&s, &original).await;
    assert_eq!(original_files.len(), 5);
    let path = format!("media/{id}");
    let action = format!("{path}/post-process");
    let editor = format!("{path}?context=edit");
    let db = s.db();
    // Simulate an interrupted image import; these records belong only to
    // this disposable test installation and not an external media directory.
    assert_eq!(
        db.execute(
            "DELETE FROM media_sizes WHERE attachment=? AND size IN ('thumbnail','medium_large')",
            [id]
        )
        .unwrap(),
        2
    );
    let before = read(&s, &a, &editor).await;
    assert_eq!(
        before["missing_image_sizes"],
        json!(["thumbnail", "medium_large"])
    );
    assert!(
        read(&s, &guest, &path)
            .await
            .get("missing_image_sizes")
            .is_none()
    );
    let body = json!({"action":"create-image-subsizes","version":version});
    s.api(&guest, "POST", &action, body.clone())
        .await
        .expect(401);
    s.api(&a, "POST", &action, json!({"action":"not-supported"}))
        .await
        .expect(400);
    s.api(
        &a,
        "POST",
        &action,
        json!({"action":"create-image-subsizes","version":version+1}),
    )
    .await
    .expect(409);
    assert_eq!(read(&s, &a, &editor).await, before);
    let repaired = s
        .api(&a, "POST", &action, body.clone())
        .await
        .expect(200)
        .json();
    assert_eq!(repaired["version"], version + 1);
    assert_eq!(repaired["missing_image_sizes"], json!([]));
    assert_eq!(repaired["media_details"], original["media_details"]);
    assert_eq!(repaired["alt_text"], "Blue");
    s.api(&a, "POST", &action, body).await.expect(409);
    let again = s
        .api(
            &a,
            "POST",
            &format!("{action}?action=create-image-subsizes"),
            json!({}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(again, repaired);
    s.reset_server();
    assert!(files(&s, &read(&s, &guest, &path).await).await == original_files);
    s.api(
        &a,
        "DELETE",
        &format!("{path}?force=true&version={version}"),
        Value::Null,
    )
    .await
    .expect(409);
    assert_eq!(read(&s, &a, &editor).await, repaired);
}

#[tokio::test]
async fn image_post_process_rolls_back_without_replacing_existing_sizes() {
    let s = Site::new(true);
    let a = s.admin().await;
    let image = image(&s, &a, "bay", 501, 325).await;
    let id = image["id"].as_i64().unwrap();
    let db = s.db();
    db.execute("DELETE FROM media_sizes WHERE attachment=?", [id])
        .unwrap();
    db.execute_batch("CREATE TRIGGER simulate_storage_failure BEFORE INSERT ON media_sizes WHEN NEW.size='medium' BEGIN SELECT RAISE(ABORT,'quota'); END;").unwrap();
    let route = format!("media/{id}/post-process");
    let body = json!({"action":"create-image-subsizes"});
    let response = s.api(&a, "POST", &route, body.clone()).await;
    assert!((400..=599).contains(&response.status));
    let current = read(&s, &a, &format!("media/{id}?context=edit")).await;
    assert_eq!(current["version"], image["version"]);
    assert_eq!(
        current["missing_image_sizes"],
        json!(["thumbnail", "medium"])
    );
    db.execute_batch("DROP TRIGGER simulate_storage_failure")
        .unwrap();
    let ok = s.api(&a, "POST", &route, body).await.expect(200).json();
    assert_eq!(ok["media_details"], image["media_details"]);
}

#[tokio::test]
async fn attachment_index_filters_and_permissions_use_native_file_policy() {
    let s = Site::new(true);
    let a = s.admin().await;
    let g = Client::default();
    let pic = image(&s, &a, "subzero", 80, 20).await;
    let doc = pdf(&s, &a).await;
    let pic_id = pic["id"].as_i64().unwrap();
    let doc_id = doc["id"].as_i64().unwrap();
    let root = s
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    let opts = s.api(&g, "OPTIONS", "media", Value::Null).await;
    assert_eq!(opts.headers["allow"], "GET");
    assert_eq!(opts.json(), root["routes"]["/wp/v2/media"]);
    assert!(opts.json()["endpoints"][1].get("allow_batch").is_none());
    let arg = &opts.json()["endpoints"][0]["args"];
    assert_eq!(arg["media_type"]["type"], "array");
    assert_eq!(arg["status"]["default"], "inherit");
    assert_eq!(
        opts.json()["schema"]["properties"]["missing_image_sizes"]["context"],
        json!(["edit"])
    );
    for operation in ["edit", "post-process"] {
        let path = format!("media/{pic_id}/{operation}");
        let allowed = s.api(&a, "OPTIONS", &path, Value::Null).await;
        assert_eq!(allowed.headers["allow"], "POST");
        assert_eq!(allowed.json()["methods"], json!(["POST"]));
        assert!(
            s.api(&g, "OPTIONS", &path, Value::Null)
                .await
                .headers
                .get("allow")
                .is_none()
        );
        assert!(
            s.api(
                &a,
                "OPTIONS",
                &format!("media/{doc_id}/{operation}"),
                Value::Null
            )
            .await
            .headers
            .get("allow")
            .is_none()
        );
        s.api(&a, "GET", &path, Value::Null).await.expect(404);
    }
    let body = json!({"action":"create-image-subsizes"});
    s.api(
        &a,
        "POST",
        &format!("media/{doc_id}/post-process"),
        body.clone(),
    )
    .await
    .expect(400);
    let untouched = s
        .api(&a, "POST", &format!("media/{pic_id}/post-process"), body)
        .await
        .expect(200)
        .json();
    assert_eq!(untouched["version"], pic["version"]);
    assert_eq!(untouched["missing_image_sizes"], json!([]));
    for q in [
        "media_type=image,application",
        "mime_type=image%2Fpng,application%2Fpdf",
        "media_type=audio,image&mime_type=application%2Fpdf",
        "media_type%5B%5D=application&media_type%5B%5D=image",
    ] {
        let rows = read(
            &s,
            &g,
            &format!("media?{q}&orderby=id&order=asc&_fields=id"),
        )
        .await;
        assert_eq!(rows, json!([{"id":pic_id},{"id":doc_id}]), "{q}");
    }
    let filename = pic["media_details"]["file"].as_str().unwrap();
    assert_eq!(
        read(&s, &g, &format!("media?search={filename}&_fields=id")).await,
        json!([{"id":pic_id}])
    );
    assert_eq!(
        read(
            &s,
            &g,
            &format!("media?search={filename}&search_columns=post_title")
        )
        .await,
        json!([])
    );
    assert_eq!(read(&s, &g, "media?media_type=audio").await, json!([]));
    for q in [
        "media_type=other",
        "mime_type=unsupported",
        "media_type=image&mime_type=unknown",
    ] {
        s.api(&g, "GET", &format!("media?{q}"), Value::Null)
            .await
            .expect(400);
    }
}
