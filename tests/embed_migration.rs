mod common;
use common::{BASE, Site};
use wordpress_rust::{mysql, posts, wxr};

const OLD: &str = "https://archive.example.test/library";

fn quote(url: &str, body: &str) -> String {
    format!(
        r#"<!-- wp:embed {{"url":"{url}","providerNameSlug":"wordpress","metadata":{{"name":"{url}"}}}} -->
<figure class="wp-block-embed is-type-rich is-provider-wordpress wp-block-embed-wordpress"><div class="wp-block-embed__wrapper">
{body}
</div><figcaption>This caption mentions {url}</figcaption></figure>
<!-- /wp:embed -->"#
    )
}

#[tokio::test]
async fn an_imported_card_resolves_the_remapped_page_and_protects_code_samples() {
    let original = Site::new(false);
    let moved = Site::new(false);
    let old = format!("{OLD}/chapters/");
    let valid = quote(&old, &old);
    let different = quote(&old, "https://other.example.test/different/");
    let source = format!(
        r#"{valid}
[embed width="420"]{OLD}/?page_id=2[/embed]
{different}
<pre>{valid}</pre>
<code>[embed]{old}[/embed]</code>
[[embed]{old}[/embed]]
<span title="[embed]{old}[/embed]">Sample</span>
<p>{old}</p>
<!-- wp:acme/embed {{"url":"{old}"}} /-->"#
    );
    let db = original.db();
    db.execute(
        "UPDATE wp_posts SET post_name='reading-room',post_content=? WHERE ID=1",
        [&source],
    )
    .unwrap();
    db.execute(
        "UPDATE wp_posts SET post_name='chapters',post_title='New chapters' WHERE ID=2",
        [],
    )
    .unwrap();
    let file = wxr::export(&db, OLD).unwrap();
    let copy = moved.db();
    let before = wxr::import(&copy, BASE, &file, None, true).unwrap();
    assert_eq!(before.content_urls_rewritten, 4);
    assert!(posts::by_slug(&copy, "reading-room").is_err());
    let report = wxr::import(&copy, BASE, &file, None, false).unwrap();
    assert_eq!(report.content_urls_rewritten, before.content_urls_rewritten);
    let story = posts::by_slug(&copy, "reading-room").unwrap();
    let target = posts::by_slug(&copy, "chapters").unwrap();
    assert_ne!(target.id, 2);
    let now = format!("{BASE}/?page_id={}", target.id);
    let html = &story.content;
    assert!(html.contains(&format!(r#""url":"{now}""#)));
    assert!(html.contains(&format!("\n{now}\n</div>")));
    assert!(html.contains(&format!(r#"[embed width="420"]{now}[/embed]"#)));
    for unchanged in [
        format!("<pre>{valid}</pre>"),
        format!("<code>[embed]{old}[/embed]</code>"),
        format!("[[embed]{old}[/embed]]"),
        format!(r#"<span title="[embed]{old}[/embed]">Sample</span>"#),
        format!("<p>{old}</p>"),
        format!(r#"<!-- wp:acme/embed {{"url":"{old}"}} /-->"#),
        format!(r#""metadata":{{"name":"{old}"}}"#),
        format!("This caption mentions {old}"),
        "https://other.example.test/different/".into(),
    ] {
        assert!(html.contains(&unchanged), "missing: {unchanged}");
    }
    let actual = moved.visit("/reading-room/").await.expect(200).text();
    assert!(actual.contains("wp-embedded-content") && actual.contains("New chapters"));
    assert!(actual.contains(&format!(r#"href="{BASE}/chapters/""#)));
    let replay = wxr::import(&copy, BASE, &file, None, false).unwrap();
    assert_eq!(replay.content_urls_rewritten, 0);
    assert_eq!(
        posts::by_slug(&copy, "reading-room").unwrap().content,
        *html
    );
    assert_eq!(posts::by_slug(&db, "reading-room").unwrap().content, source);
}

#[tokio::test]
async fn sql_pretty_embed_urls_require_reviewed_source_permalink_reconstruction() {
    let old = format!("{OLD}/chapters/");
    let source = quote(&old, &old);
    let sql = format!(
        r#"
INSERT INTO wp_options VALUES (1,'home','{OLD}','yes'),(2,'permalink_structure','/%postname%/','yes');
INSERT INTO wp_users(ID,user_login,user_nicename,display_name) VALUES(11,'owner','writer','Writer');
INSERT INTO wp_posts(ID,post_author,post_type,post_status,post_password,post_parent,post_name,post_date,post_date_gmt,post_title,post_content,post_excerpt,guid) VALUES
(1,11,'post','publish','',0,'reading-room','2025-01-01 03:04:05','2025-01-01 03:04:05','Story','{source}','','{OLD}/?p=1'),
(2,11,'page','publish','',0,'chapters','2025-01-01 03:04:05','2025-01-01 03:04:05','Chapter list','First','','{OLD}/?page_id=2');
"#
    );
    for enabled in [false, true] {
        let s = Site::new(false);
        let db = s.db();
        let opts = mysql::Options {
            source_permalinks: enabled,
            ..Default::default()
        };
        let result = mysql::import(&db, BASE, &sql, &opts).unwrap();
        let article = posts::by_slug(&db, "reading-room").unwrap();
        assert_eq!(
            result.content.content_urls_rewritten,
            if enabled { 2 } else { 0 }
        );
        if !enabled {
            assert_eq!(article.content, source);
        }
        let page = s.visit("/reading-room/").await.expect(200).text();
        assert_eq!(page.contains("wp-embedded-content"), enabled);
    }
}
