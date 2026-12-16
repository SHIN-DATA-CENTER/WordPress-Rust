mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::auth;
const ROUTE: &str = "/wp-block-editor/v1/url-details";
fn url(value: &str) -> String {
    let q = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("url", value)
        .finish();
    format!("/wp-json{ROUTE}?{q}")
}
async fn account(s: &Site, a: &Client, role: &str) -> Client {
    let pass = auth::random();
    s.api(
        a,
        "POST",
        "users",
        json!({"username":role,"email":format!("{role}@example.test"),
        "password":pass,"roles":[role]}),
    )
    .await
    .expect(201);
    s.login(role, &pass).await
}

#[tokio::test]
async fn url_details_is_discoverable_but_only_available_to_authors_and_contributors() {
    let s = Site::new(true);
    let a = s.admin().await;
    let client = account(&s, &a, "contributor").await;
    let reader = account(&s, &a, "subscriber").await;
    let article=s.api(&a,"POST","posts",json!({"status":"publish","title":"本の紹介",
        "excerpt":"<p>One <strong>short</strong> description.</p>","content":"Not part of this excerpt."}))
        .await.expect(201).json();
    let path = url(article["link"].as_str().unwrap());
    let data = s
        .request(&client, "GET", &path, &[], vec![])
        .await
        .expect(200)
        .json();
    assert_eq!(
        data,
        json!({"title":"本の紹介","icon":"","description":"One short description.","image":""})
    );
    assert_eq!(
        s.request(
            &client,
            "GET",
            &format!(
                "{}&_fields=title",
                url(&format!("{BASE}/?p={}", article["id"]))
            ),
            &[],
            vec![]
        )
        .await
        .expect(200)
        .json(),
        json!({"title":"本の紹介"})
    );
    let head = s.request(&client, "HEAD", &path, &[], vec![]).await;
    assert!(head.expect(200).bytes.is_empty());
    assert_eq!(head.headers["allow"], "GET");
    s.visit(&path).await.expect(401);
    assert_eq!(
        s.request(&reader, "GET", &path, &[], vec![])
            .await
            .expect(403)
            .json()["code"],
        "rest_cannot_view_url_details"
    );
    let options = s
        .request(&reader, "OPTIONS", &format!("/wp-json{ROUTE}"), &[], vec![])
        .await;
    let entry = options.expect(200).json();
    assert!(options.headers.get("allow").is_none());
    assert_eq!(entry["schema"]["title"], "url-details");
    assert_eq!(entry["endpoints"][0]["args"]["url"]["required"], true);
    for index in [
        "/wp-json/?context=help",
        "/wp-json/wp-block-editor/v1?context=help",
    ] {
        assert_eq!(
            entry,
            s.visit(index).await.expect(200).json()["routes"][ROUTE]
        );
    }
    for field in ["title", "description", "icon", "image"] {
        assert_eq!(entry["schema"]["properties"][field]["readonly"], true);
    }
    let pinned = std::fs::read_to_string(
        "wp-includes/rest-api/endpoints/class-wp-rest-url-details-controller.php",
    )
    .unwrap();
    assert!(pinned.contains("'rest_cannot_view_url_details'"));
    assert!(pinned.contains("'url-details'"));
}
#[tokio::test]
async fn preview_never_uses_an_admins_extra_read_access_and_never_fetches_external_links() {
    let s = Site::new(true);
    let a = s.admin().await;
    for mut payload in [
        json!({"status":"draft"}),
        json!({"status":"private"}),
        json!({"status":"publish","password":"test-only-guarded"}),
    ] {
        payload["title"] = json!("Not a card");
        let article = s.api(&a, "POST", "pages", payload).await.expect(201).json();
        let result = s
            .request(
                &a,
                "GET",
                &url(&format!("{BASE}/?page_id={}", article["id"])),
                &[],
                vec![],
            )
            .await;
        assert_eq!(result.expect(404).json()["code"], "rest_invalid_url");
        assert!(!result.text().contains("Not a card"));
    }
    let item = s
        .api(
            &a,
            "POST",
            "pages",
            json!({"status":"publish","title":"Top","slug":"top","content":"<p>Public text</p>"}),
        )
        .await
        .expect(201)
        .json();
    let path = url(item["link"].as_str().unwrap());
    let view = s
        .request(&a, "GET", &path, &[], vec![])
        .await
        .expect(200)
        .json();
    assert!(
        view["description"]
            .as_str()
            .unwrap()
            .contains("Public text")
    );
    for raw in [
        "https://outside.example.test/top/",
        "/top/",
        "http://127.0.0.1:8787/sites/other/top/",
        "http://127.0.0.1:8787/top/?preview=true",
        "http://127.0.0.1:8787/wp-admin/",
    ] {
        let reply = s.request(&a, "GET", &url(raw), &[], vec![]).await;
        assert_eq!(reply.expect(404).json()["code"], "rest_invalid_url");
        assert!(!reply.text().contains(raw));
    }
    s.request(&a, "GET", &format!("/wp-json{ROUTE}"), &[], vec![])
        .await
        .expect(400);
    s.api(
        &a,
        "POST",
        &format!("pages/{}", item["id"]),
        json!({"version":item["version"],"status":"private"}),
    )
    .await
    .expect(200);
    s.request(&a, "GET", &path, &[], vec![]).await.expect(404);
}
async fn upload(s: &Site, a: &Client, n: u32) -> Value {
    let mut bytes = std::io::Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(n, n)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let file = format!("attachment; filename=preview{n}.png");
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
#[tokio::test]
async fn local_images_and_icons_are_rechecked_for_every_request() {
    let s = Site::new(true);
    let a = s.admin().await;
    let icon = upload(&s, &a, 512).await;
    let cover = upload(&s, &a, 200).await;
    s.api(&a, "POST", "settings", json!({"site_icon":icon["id"]}))
        .await
        .expect(200);
    let item = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"status":"publish","title":"Cover","featured_media":cover["id"]}),
        )
        .await
        .expect(201)
        .json();
    let path = url(item["link"].as_str().unwrap());
    let view = s
        .request(&a, "GET", &path, &[], vec![])
        .await
        .expect(200)
        .json();
    assert_eq!(view["image"], cover["source_url"]);
    assert_eq!(view["icon"], icon["source_url"]);
    s.db()
        .execute(
            "UPDATE wp_posts SET post_status='private' WHERE post_type='attachment'",
            [],
        )
        .unwrap();
    let updated = s
        .request(&a, "GET", &path, &[], vec![])
        .await
        .expect(200)
        .json();
    assert_eq!(updated["image"], "");
    assert_eq!(updated["icon"], "");
}
