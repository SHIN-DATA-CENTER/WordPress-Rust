mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::io::Cursor;

async fn preview(site: &Site, user: &Client, name: &str, id: &Value, attributes: Value) -> String {
    site.api(
        user,
        "POST",
        &format!("block-renderer/core/{name}"),
        json!({"post_id":id,"attributes":attributes}),
    )
    .await
    .expect(200)
    .json()["rendered"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn query_cards_render_the_right_context_and_keep_authored_source_intact() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let post = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"First & last","slug":"first","status":"publish",
        "content":"<p>Body text only</p>","excerpt":"North <em>ridge</em> &amp; south"}),
        )
        .await
        .expect(201)
        .json();
    site.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Withheld","status":"draft","content":"Hidden draft body"}),
    )
    .await
    .expect(201);
    let source = r#"<!-- wp:query-title {"type":"post-type","level":3,"showPrefix":false} /-->
<!-- wp:query {"query":{"postType":"post","perPage":3,"inherit":false}} -->
<!-- wp:query-title {"type":"post-type","textAlign":"left"} /-->
<!-- wp:post-template -->
<!-- wp:post-title {"isLink":true,"linkTarget":"_blank","level":0,"textAlign":"center"} /-->
<!-- wp:post-excerpt {"excerptLength":2,"moreText":"Keep going","showMoreOnNewLine":false} /-->
<!-- wp:post-terms {"term":"category","prefix":"Under: ","suffix":"."} /-->
<!-- wp:read-more {"content":"Explore","linkTarget":"_blank"} /-->
<!-- /wp:post-template -->
<!-- /wp:query -->
<!-- wp:query-title {"type":"search"} /-->"#;
    let page = site
        .api(
            &admin,
            "POST",
            "pages",
            json!({"title":"Listing","slug":"listing","status":"publish","content":source}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(page["content"]["raw"], source);
    let public = site.visit("/listing/").await.expect(200).text();
    let response = site
        .api(
            &Client::default(),
            "GET",
            &format!("pages/{}", page["id"]),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    for html in [
        public.as_str(),
        response["content"]["rendered"].as_str().unwrap(),
    ] {
        for piece in [
            r#"<h3 class="wp-block-query-title">Page</h3>"#,
            "wp-block-query-title has-text-align-left",
            "Post Type: “Post”",
            "wp-block-post-title has-text-align-center",
            r#"target="_blank""#,
            "First &amp; last",
            "North ridge…",
            "Keep going",
            "wp-block-post-excerpt__more-link",
            "wp-block-post-terms__prefix",
            "Under: ",
            "Uncategorized",
            "wp-block-post-terms__suffix",
            "wp-block-read-more",
            "Explore: First &amp; last",
            &format!("{BASE}/first/"),
        ] {
            assert!(html.contains(piece), "missing {piece}: {html}");
        }
        for piece in [
            "wp-block-post-excerpt__more-text",
            "Body text only",
            "Withheld",
            "Hidden draft body",
            "Search results",
        ] {
            assert!(!html.contains(piece), "unexpected {piece}: {html}");
        }
    }
    let text = preview(
        &site,
        &admin,
        "post-excerpt",
        &post["id"],
        json!({"excerptLength":4,"moreText":"Details"}),
    )
    .await;
    assert!(
        text.contains("North ridge &amp; south</p>")
            && text.contains("wp-block-post-excerpt__more-text"),
        "{text}"
    );
    let none = preview(
        &site,
        &admin,
        "post-terms",
        &post["id"],
        json!({"term":"post_tag","prefix":"Unused:"}),
    )
    .await;
    assert_eq!(none, "");
    let missing = preview(
        &site,
        &admin,
        "query-title",
        &page["id"],
        json!({"type":"archive"}),
    )
    .await;
    assert_eq!(missing, "");
}

#[tokio::test]
async fn excerpt_uses_full_public_body_and_character_aware_trimming_without_markup_or_shortcode_replay()
 {
    let site = Site::new(true);
    let admin = site.admin().await;
    let body = format!(
        "{}<p>昨日も晴れた。</p><!--more--><p>End marker</p>",
        " ".repeat(5200)
    );
    let first = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Sky","status":"publish","content":body}),
        )
        .await
        .expect(201)
        .json();
    wordpress_rust::db::set(&site.db(), "WPLANG", "ja").unwrap();
    let source = r#"<!-- wp:query {"query":{"postType":"post"}} --><!-- wp:post-template -->
<!-- wp:post-excerpt {"excerptLength":3,"moreText":"[gallery]","showMoreOnNewLine":true} /-->
<!-- wp:post-excerpt {"excerptLength":7} /-->
<!-- wp:read-more {"linkTarget":"other"} /-->
<!-- /wp:post-template --><!-- /wp:query -->"#;
    let page = site
        .api(
            &admin,
            "POST",
            "pages",
            json!({"title":"Daily","slug":"daily","status":"publish","content":source}),
        )
        .await
        .expect(201)
        .json();
    let html = page["content"]["rendered"].as_str().unwrap();
    for required in ["昨日も…", "昨日も晴れた。", "[gallery]", "続きを読む"] {
        assert!(html.contains(required), "missing {required}: {html}");
    }
    assert!(!html.contains("End marker") && !html.contains("target="));
    let preview = preview(
        &site,
        &admin,
        "post-excerpt",
        &first["id"],
        json!({"excerptLength":3,"moreText":"<em>plain</em>"}),
    )
    .await;
    assert!(
        preview.contains("昨日も…") && preview.contains("&lt;em&gt;plain&lt;/em&gt;"),
        "{preview}"
    );
}

async fn upload(site: &Site, user: &Client) -> Value {
    let mut data = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(720, 480)
        .write_to(&mut data, image::ImageFormat::Png)
        .unwrap();
    let photo = site
        .request(
            user,
            "POST",
            "/wp-json/wp/v2/media",
            &[
                ("content-type", "image/png"),
                ("content-disposition", "attachment; filename=trail.png"),
            ],
            data.into_inner(),
        )
        .await
        .expect(201)
        .json();
    site.api(
        user,
        "POST",
        &format!("media/{}", photo["id"]),
        json!({"version":photo["version"],"alt_text":"Cloud & sky"}),
    )
    .await
    .expect(200)
    .json()
}

#[tokio::test]
async fn featured_variants_and_first_local_image_are_rechecked_on_every_request() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let image = upload(&site, &admin).await;
    let small = image["media_details"]["sizes"]["thumbnail"]["file"]
        .as_str()
        .unwrap();
    let markup = format!(
        r#"<!-- wp:post-featured-image {{"sizeSlug":"thumbnail","isLink":true,"linkTarget":"_blank","useFirstImageFromPost":true}} /-->
<!-- wp:group --><div class="wp-block-group"><!-- wp:image {{"id":{}}} /--></div><!-- /wp:group -->"#,
        image["id"]
    );
    let post = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"North","slug":"north","status":"publish","content":markup}),
        )
        .await
        .expect(201)
        .json();
    let post_id = &post["id"];
    let html = site.visit("/north/").await.expect(200).text();
    for required in [
        small,
        "Cloud &amp; sky",
        r#"width="150""#,
        r#"height="150""#,
        r#"target="_blank""#,
        r#"aria-label="North""#,
        "wp-block-post-featured-image",
    ] {
        assert!(html.contains(required), "missing {required}: {html}");
    }
    assert_eq!(
        preview(&site, &admin, "post-featured-image", post_id, json!({})).await,
        ""
    );
    site.api(
        &admin,
        "POST",
        &format!("posts/{post_id}"),
        json!({"version":post["version"],"featured_media":image["id"]}),
    )
    .await
    .expect(200);
    let from_feature = preview(
        &site,
        &admin,
        "post-featured-image",
        post_id,
        json!({"sizeSlug":"nonexistent"}),
    )
    .await;
    assert!(
        from_feature.contains(r#"width="720""#) && !from_feature.contains(small),
        "{from_feature}"
    );
    site.reset_server();
    assert!(
        site.visit("/north/")
            .await
            .expect(200)
            .text()
            .contains(small)
    );
    site.db()
        .execute(
            "UPDATE wp_posts SET post_status='private' WHERE ID=?",
            [image["id"].as_i64().unwrap()],
        )
        .unwrap();
    let public = site.visit("/north/").await.expect(200).text();
    assert!(
        !public.contains(small)
            && !public.contains("Cloud &amp; sky")
            && !public.contains("wp-block-post-featured-image")
    );
    assert_eq!(
        preview(
            &site,
            &admin,
            "post-featured-image",
            post_id,
            json!({"useFirstImageFromPost":true,"sizeSlug":"thumbnail"})
        )
        .await,
        ""
    );
}
