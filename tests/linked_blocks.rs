mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::fs;
use wordpress_rust::wxr;
const GROUP: &str = include_str!("fixtures/playlist.html");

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

#[tokio::test]
async fn original_playlist_rebinds_local_ids_and_urls_survives_restart_and_honors_visibility() {
    let mut site = Site::new(false);
    let folder = site.temp.path().join("files");
    fs::create_dir(&folder).unwrap();
    let mut input = String::from(
        r#"<rss xmlns:wp="http://wordpress.org/export/1.2/" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel><wp:base_blog_url>https://original.example.test</wp:base_blog_url><wp:wxr_version>1.2</wp:wxr_version>"#,
    );
    for (id, name) in [(1, "first"), (2, "second")] {
        fs::write(folder.join(format!("{name}.wav")), wave()).unwrap();
        input.push_str(&format!(r#"<item><title>{name}</title>
           <wp:post_id>{id}</wp:post_id><wp:post_type>attachment</wp:post_type><wp:post_name>{name}</wp:post_name>
           <wp:status>inherit</wp:status><wp:attachment_url>https://original.example.test/uploads/{name}.wav</wp:attachment_url>
           <wp:postmeta><wp:meta_key>_wp_attached_file</wp:meta_key><wp:meta_value>{name}.wav</wp:meta_value></wp:postmeta></item>"#));
    }
    input.push_str(&format!(r#"<item><title>Recordings</title><wp:post_id>41</wp:post_id>
       <wp:post_type>post</wp:post_type><wp:post_name>recordings</wp:post_name><wp:status>publish</wp:status>
       <content:encoded><![CDATA[{GROUP}]]></content:encoded></item></channel></rss>"#));
    fs::write(site.temp.path().join("playlist.xml"), &input).unwrap();
    let report = wxr::import(&site.db(), BASE, &input, Some(&folder), false).unwrap();
    assert_eq!(report.other_files_created, 2);
    assert_eq!(report.media_urls_rewritten, 2);
    assert_eq!(report.remapped_block_ids, 2);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", site.temp.path())
        .env("WP_ORIGIN", BASE)
        .env("WP_SITE", "")
        .current_dir(site.temp.path())
        .args(["audit-import", "wxr", "playlist.xml", "--uploads", "files"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let comparison: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(comparison["checks"]["checked_originals"], 2);
    assert_eq!(comparison["checks"]["differences"]["changed_originals"], 0);
    let (first, name): (i64, String) = site
        .db()
        .query_row(
            "SELECT ID,filename FROM media JOIN wp_posts ON attachment=ID WHERE post_name='first'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_ne!(first, 1);
    let url = format!("/wp-content/uploads/{name}");
    let file = site
        .request(
            &Client::default(),
            "GET",
            &url,
            &[("range", "bytes=0-3")],
            vec![],
        )
        .await;
    assert_eq!(file.expect(206).bytes, b"RIFF");
    site.reset_server();
    let html = site.visit("/recordings/").await.expect(200).text();
    for part in [
        "/assets/public-playlist.js",
        "wp-block-playlist wpr-playlist",
        "First &amp; One",
        "Local Artist",
        "Second Artist",
        "Original recordings",
        "<ul class=\"wp-block-playlist__tracklist\"",
        &url,
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert_eq!(html.matches("<audio ").count(), 2);
    assert!(!html.contains("original.example.test"));
    let script = site.visit("/assets/public-playlist.js").await;
    assert!(script.expect(200).text().contains("next.play()"));
    let user = site.admin().await;
    let response = site
        .api(&user, "GET", "posts/41?context=edit", Value::Null)
        .await
        .expect(200)
        .json();
    let raw = response["content"]["raw"].as_str().unwrap();
    assert!(raw.contains(&url) && !raw.contains("original.example.test"));
    // Model a reviewed import that is no longer public. Do not use a REST
    // write here: ordinary attachment edits accept inherit only.
    site.db()
        .execute(
            "UPDATE wp_posts SET post_status='private' WHERE ID=?",
            [first],
        )
        .unwrap();
    let rendered = site.visit("/recordings/").await.expect(200).text();
    assert!(!rendered.contains(&url) && !rendered.contains("Local Artist"));
    assert!(rendered.contains("Second Artist"));
    assert_eq!(rendered.matches("<audio ").count(), 1);
    site.visit(&url).await.expect(404);
    let retry = wxr::import(&site.db(), BASE, &input, Some(&folder), false).unwrap();
    assert_eq!(retry.skipped_existing, 3);
}

#[tokio::test]
async fn link_labels_survive_and_unavailable_media_remains_in_source_only() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let social = r#"<!-- wp:social-links {"openInNewTab":true} -->
<ul class="wp-block-social-links"><!-- wp:social-link {"url":"https://example.test/code","service":"github"} /-->
<!-- wp:social-link {"url":"https://example.test/channel","label":"Visit & enjoy"} /--><!-- wp:social-link {"service":"discord"} /--></ul>
<!-- /wp:social-links -->"#;
    let raw = format!("{social}\n{GROUP}");
    let post = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Links","status":"publish","content":raw}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(post["content"]["raw"], raw);
    let html = site.visit("/links/").await.expect(200).text();
    assert!(html.contains("wp-block-social-links wpr-social") && html.contains("GitHub"));
    assert!(
        html.contains("Visit &amp; enjoy")
            && html.contains("target=\"_blank\"")
            && html.contains("noopener")
    );
    assert!(
        !html.contains("Discord")
            && !html.contains("original.example.test")
            && !html.contains("public-playlist.js")
    );
    let rendered = site
        .api(
            &admin,
            "POST",
            "block-renderer/core/social-link",
            json!({"attributes":{"url":"https://example.test/s","service":"youtube"}}),
        )
        .await
        .expect(200)
        .json();
    assert!(rendered["rendered"].as_str().unwrap().contains("YouTube"));
}
