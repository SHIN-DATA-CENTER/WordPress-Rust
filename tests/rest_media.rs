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
async fn exact_media_search_uses_whole_filenames_only_for_default_columns() {
    let s = Site::new(true);
    let a = s.admin().await;
    let file = image(&s, &a, "coast", 32, 32).await;
    let guest = Client::default();
    let filename = file["media_details"]["file"].as_str().unwrap();
    let q = "media?search_semantics=exact&_fields=id&search=";
    for (term, expected) in [
        (filename.to_owned(), json!([{"id":file["id"]}])),
        ("png".to_owned(), json!([])),
        (format!("{filename}&search_columns=post_title"), json!([])),
        (
            "test&search_columns=post_title".to_owned(),
            json!([{"id":file["id"]}]),
        ),
    ] {
        assert_eq!(
            read(&s, &guest, &format!("{q}{term}")).await,
            expected,
            "{term}"
        );
    }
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

#[tokio::test]
async fn picker_find_and_insert_across_the_first_hundred_public_images() {
    let s = Site::new(true);
    let a = s.admin().await;
    let original = image(&s, &a, "old-library-photo", 360, 240).await;
    let id = original["id"].as_i64().unwrap();
    let newer = image(&s, &a, "new-library-photo", 24, 24).await;
    let other = newer["id"].as_i64().unwrap();
    let fields =
        "id,status,media_type,title,source_url,alt_text,media_details.sizes.thumbnail.source_url";
    let post = s
        .api(
            &a,
            "POST",
            "posts",
            json!({
                "title":"Keep the photo","featured_media":id,"status":"publish"
            }),
        )
        .await
        .expect(201)
        .json();
    let post_route = format!("posts/{}", post["id"]);
    // All writes use the attachment endpoint, including the images that push
    // the feature off the initial screen. Do not seed incomplete DB rows.
    for i in 0..99 {
        image(&s, &a, &format!("unrelated-{i}"), 4, 4).await;
    }
    let filters = format!("status=inherit&media_type=image&_fields={fields}");
    let first = s
        .api(
            &a,
            "GET",
            &format!("media?per_page=100&{filters}"),
            Value::Null,
        )
        .await;
    assert_eq!(first.expect(200).headers["x-wp-total"], "101");
    assert_eq!(first.headers["x-wp-totalpages"], "2");
    assert!(
        !first
            .json()
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == id)
    );
    let second = read(&s, &a, &format!("media?per_page=12&page=9&{filters}")).await;
    assert!(second.as_array().unwrap().iter().any(|r| r["id"] == id));
    let matched = read(
        &s,
        &a,
        &format!("media?per_page=12&search=old-library-photo&{filters}"),
    )
    .await;
    assert_eq!(matched.as_array().unwrap().len(), 1);
    assert_eq!(matched[0]["status"], "inherit");
    assert_eq!(matched[0]["media_type"], "image");
    assert_eq!(matched[0]["alt_text"], "Blue");
    assert!(
        matched[0]["media_details"]["sizes"]["thumbnail"]["source_url"]
            .as_str()
            .unwrap()
            .contains("/wp-content/uploads/")
    );
    let original_url = original["source_url"].as_str().unwrap();
    assert_eq!(matched[0]["source_url"], original_url);
    let fetch = format!("media?per_page=2&include={id},{other}&{filters}");
    let two = read(&s, &a, &fetch).await;
    assert_eq!(two.as_array().unwrap().len(), 2);
    let edited = s
        .api(
            &a,
            "POST",
            &post_route,
            json!({
                "title":"Still attached","version":post["version"]
            }),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(edited["featured_media"], id);
    let markup = |item: &Value| {
        format!(
            "<!-- wp:image {{\"id\":{},\"sizeSlug\":\"full\",\"linkDestination\":\"none\"}} -->\n<figure class=\"wp-block-image size-full\"><img src=\"{}\" alt=\"Blue\" class=\"wp-image-{}\"/></figure>\n<!-- /wp:image -->",
            item["id"],
            item["source_url"].as_str().unwrap(),
            item["id"]
        )
    };
    let gallery = format!(
        "<!-- wp:gallery {{\"linkTo\":\"none\",\"sizeSlug\":\"full\"}} -->\n<figure class=\"wp-block-gallery has-nested-images columns-default is-cropped\">{}\n\n{}</figure>\n<!-- /wp:gallery -->",
        markup(&original),
        markup(&newer)
    );
    let changed = s
        .api(
            &a,
            "POST",
            &post_route,
            json!({
                "version":edited["version"],"featured_media":other,"content":gallery
            }),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(changed["featured_media"], other);
    let html = changed["content"]["rendered"].as_str().unwrap();
    assert!(html.contains("wp-block-gallery") && html.contains("alt=\"Blue\""));
    assert!(
        html.find(original_url).unwrap()
            < html.find(newer["source_url"].as_str().unwrap()).unwrap()
    );
    assert_eq!(
        read(&s, &a, &format!("{post_route}?context=edit")).await["content"]["raw"],
        gallery
    );
    // Simulate another editor removing one selected asset in this disposable site.
    s.api(
        &a,
        "DELETE",
        &format!("media/{id}?force=true&version={}", original["version"]),
        Value::Null,
    )
    .await
    .expect(200);
    let remaining = read(&s, &a, &fetch).await;
    assert_eq!(remaining.as_array().unwrap().len(), 1);
    assert_eq!(remaining[0]["id"], other);
    s.visit(original_url.strip_prefix(BASE).unwrap())
        .await
        .expect(404);
}
