mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use wordpress_rust::{db, terms};

const COUNT: &str = r#"<!-- wp:post-time-to-read {"displayMode":"words"} /-->"#;
const TIME: &str =
    r#"<!-- wp:post-time-to-read {"averageReadingSpeed":2,"displayAsRange":false} /-->"#;
const RANGE: &str = r#"<!-- wp:post-time-to-read {"averageReadingSpeed":2} /-->"#;
const CRUMBS: &str = r#"<!-- wp:breadcrumbs /-->"#;
fn save(s: &Site, id: i64, source: &str) {
    assert_eq!(
        s.db()
            .execute(
                "UPDATE wp_posts SET post_content=? WHERE ID=?",
                rusqlite::params![source, id]
            )
            .unwrap(),
        1
    );
}
fn nav(html: &str) -> &str {
    html.split_once("<nav class=\"wp-block-breadcrumbs\"")
        .unwrap()
        .1
        .split_once("</nav>")
        .unwrap()
        .0
}

#[tokio::test]
async fn local_estimates_use_the_raw_story_unicode_rules_and_the_requested_mode() {
    let s = Site::new(false);
    let source = format!(
        r#"{COUNT}{TIME}{RANGE}<!-- a hidden sentence --><p>one&nbsp;two—three <em>four</em> five--six 123 &amp; !!!!</p>"#
    );
    save(&s, 1, &source);
    let html = s.visit("/hello-world/").await.expect(200).text();
    assert!(
        html.contains(">6 words</div>")
            && html.contains(">3 minutes</div>")
            && html.contains(">2–4 minutes</div>")
    );
    let a = s.admin().await;
    let rendered=s.api(&a,"POST","block-renderer/core/post-time-to-read",
        json!({"post_id":1,"attributes":{"averageReadingSpeed":0,"textAlign":"right","displayAsRange":false}})).await.expect(200).json();
    assert!(
        rendered["rendered"]
            .as_str()
            .unwrap()
            .contains("has-text-align-right\">1 minute")
    );
    save(
        &s,
        1,
        &format!("{COUNT}<!-- wp:post-time-to-read /--><p>tiny</p>"),
    );
    let html = s.visit("/hello-world/").await.expect(200).text();
    assert!(html.contains(">1 word</div>") && html.contains(">1–2 minutes</div>"));
    db::set(&s.db(), "WPLANG", "ja").unwrap();
    save(&s, 1, &format!("{COUNT}{TIME}<p>日本 語　🍞&amp;！</p>"));
    let html = s.visit("/hello-world/").await.expect(200).text();
    assert!(html.contains(">6文字</div>") && html.contains(">3分</div>"));
}

#[tokio::test]
async fn query_cards_count_complete_published_text_not_the_teaser_and_do_not_report_protected_rows()
{
    let s = Site::new(false);
    let db = s.db();
    save(&s, 1, &"test ".repeat(1020));
    db.execute_batch("INSERT INTO wp_posts(ID,post_author,post_type,post_status,post_name,post_title,post_content)
        VALUES(3,1,'post','publish','protected','Protected','private exclusive contents'),
              (4,1,'post','draft','hidden','Hidden','draft story');
        INSERT INTO post_passwords(post_id,password_hash) VALUES(3,'placeholder');").unwrap();
    save(
        &s,
        2,
        &format!(
            r#"<!-- wp:query {{"query":{{"postType":"post"}}}} --><!-- wp:post-template -->{COUNT}{TIME}<!-- /wp:post-template --><!-- /wp:query -->"#
        ),
    );
    let html = s.visit("/sample-page/").await.expect(200).text();
    assert_eq!(html.matches("wp-block-post-time-to-read").count(), 2);
    assert!(html.contains(">1,020 words</div>") && html.contains(">510 minutes</div>"));
}

#[tokio::test]
async fn singular_page_trails_follow_public_ancestry_and_front_page_visibility() {
    let s = Site::new(false);
    let db = s.db();
    db.execute_batch("INSERT INTO wp_posts(ID,post_author,post_type,post_status,post_name,post_title,post_parent)
        VALUES(3,1,'page','publish','about','About & us',2),
              (4,1,'page','publish','people','People',3);").unwrap();
    save(&s, 4, r#"<!-- wp:breadcrumbs {"separator":" → "} /-->"#);
    let html = s
        .visit("/sample-page/about/people/")
        .await
        .expect(200)
        .text();
    let path = nav(&html);
    let labels = [
        ">Home</a>",
        ">Sample Page</a>",
        ">About &amp; us</a>",
        "aria-current=\"page\">People",
    ];
    assert!(
        labels
            .windows(2)
            .all(|w| path.find(w[0]).unwrap() < path.find(w[1]).unwrap())
    );
    assert!(
        path.contains(&format!("href=\"{BASE}/sample-page/about/\""))
            && path.matches('→').count() == 3
    );
    save(
        &s,
        4,
        r#"<!-- wp:breadcrumbs {"showCurrentItem":false,"showHomeItem":false,"separator":"<b>"} /-->"#,
    );
    let hidden = s
        .visit("/sample-page/about/people/")
        .await
        .expect(200)
        .text();
    assert!(
        !nav(&hidden).contains(">Home")
            && !nav(&hidden).contains("People")
            && nav(&hidden).contains("&lt;b&gt;")
    );
    db.execute("UPDATE wp_posts SET post_status='draft' WHERE ID=3", [])
        .unwrap();
    let anon = s.visit("/?page_id=4").await.expect(200).text();
    assert!(!anon.contains("wp-block-breadcrumbs"));
    db::set(&db, "show_on_front", "page").unwrap();
    db::set(&db, "page_on_front", "2").unwrap();
    save(&s, 2, CRUMBS);
    assert!(
        !s.visit("/")
            .await
            .expect(200)
            .text()
            .contains("wp-block-breadcrumbs")
    );
    save(&s, 2, r#"<!-- wp:breadcrumbs {"showOnHomePage":true} /-->"#);
    assert!(nav(&s.visit("/").await.expect(200).text()).contains("aria-current=\"page\">Home"));
}

#[tokio::test]
async fn posts_include_the_blog_page_and_first_category_trail_with_its_local_archive_base() {
    let s = Site::new(false);
    let db = s.db();
    let parent = terms::insert(&db, "category", "News", "news", "", 0).unwrap();
    let leaf = terms::insert(&db, "category", "UK", "uk", "", parent).unwrap();
    terms::assign(&db, 1, "category", &[leaf]).unwrap();
    db::set(&db, "category_base", "sections").unwrap();
    db::set(&db, "show_on_front", "page").unwrap();
    db::set(&db, "page_for_posts", "2").unwrap();
    db::set(&db, "WPLANG", "ja").unwrap();
    save(&s, 1, CRUMBS);
    let data = s
        .api(&common::Client::default(), "GET", "posts/1", Value::Null)
        .await
        .expect(200)
        .json();
    let path = nav(data["content"]["rendered"].as_str().unwrap());
    assert!(
        path.contains("パンくずリスト")
            && path.contains("ホーム")
            && path.contains(">Sample Page</a>")
    );
    assert!(path.find(">News</a>").unwrap() < path.find(">UK</a>").unwrap());
    assert!(
        path.contains(&format!("{BASE}/sections/news/uk/"))
            && path.contains(">Hello world!</span>")
    );
    assert_eq!(path.matches("aria-current=\"page\"").count(), 1);
}
