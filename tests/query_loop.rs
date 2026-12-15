mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::db;

fn markup(options: Value) -> String {
    format!(
        r#"<!-- wp:query {options} --><div class="wp-block-query">
<!-- wp:query-total /--><!-- wp:query-total {{"displayType":"range-display"}} /-->
<!-- wp:post-template --><!-- wp:post-title {{"isLink":true}} /--><!-- /wp:post-template -->
<!-- wp:query-no-results --><p>Empty loop</p><!-- /wp:query-no-results -->
<!-- wp:query-pagination {{"paginationArrow":"arrow","showLabel":false}} -->
<!-- wp:query-pagination-previous /--><!-- wp:query-pagination-numbers /-->
<!-- wp:query-pagination-next {{"label":"More & more"}} /--><!-- /wp:query-pagination -->
</div><!-- /wp:query -->"#
    )
}

fn rows(site: &Site, n: usize) {
    site.db().execute_batch(&format!(
        "WITH RECURSIVE series(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM series WHERE n<{n})
         INSERT INTO wp_posts(post_type,post_author,post_name,post_title,post_status,sticky,post_format)
         SELECT 'post',1,'item-'||n,'Item '||printf('%03d',n),'publish',n=2,CASE WHEN n=2 THEN 'image' ELSE 'standard' END FROM series;
         INSERT INTO wp_posts(post_type,post_author,post_name,post_title,post_status)
         VALUES('post',1,'unseen','Unpublished title','draft'),('post',1,'protected','Protected title','publish');
         INSERT INTO post_passwords(post_id,password_hash) VALUES(last_insert_rowid(),'not-a-credential');")).unwrap();
}

async fn page(site: &Site, admin: &Client, slug: &str, content: &str) -> Value {
    site.api(
        admin,
        "POST",
        "pages",
        json!({"title":slug,"slug":slug,"content":content,"status":"publish"}),
    )
    .await
    .expect(201)
    .json()
}
fn fragment(full: &str) -> &str {
    full.split_once("<div class=\"prose\">")
        .unwrap()
        .1
        .split_once("</article>")
        .unwrap()
        .0
}

#[tokio::test]
async fn independent_queries_keep_only_other_real_block_pages_and_never_expose_private_rows() {
    for source in [
        include_str!("../wp-includes/blocks/query-pagination-next.php"),
        include_str!("../wp-includes/blocks/query-pagination-previous.php"),
        include_str!("../wp-includes/blocks/post-template.php"),
    ] {
        assert!(source.contains("'query-' . $block->context['queryId'] . '-page' : 'query-page'"));
    }
    let site = Site::new(true);
    let admin = site.admin().await;
    rows(&site, 7);
    let first = markup(
        json!({"queryId":7,"query":{"postType":"post","perPage":2,"orderBy":"id","order":"asc","inherit":false,"status":"any"}}),
    );
    let second = markup(
        json!({"queryId":12,"query":{"postType":"post","perPage":1,"orderBy":"id","order":"asc","inherit":false}}),
    );
    let source = format!("{first}<p>split-point</p>{second}");
    assert_eq!(
        page(&site, &admin, "journal", &source).await["content"]["raw"],
        source
    );
    let page=site.visit("/journal/?query-7-page=2&query-12-page=3&query-22-page=5&private=omit-me&token=omit-me").await.expect(200).text();
    let (left, right) = fragment(&page).split_once("<p>split-point</p>").unwrap();
    for want in [
        "7 results found",
        "Displaying 3 – 4 of 7",
        "Item 003",
        "Item 004",
        r#"aria-current="page""#,
        r#"aria-label="Pagination""#,
        r#"aria-label="More &amp; more""#,
        "→",
        "←",
        "query-12-page=3&amp;query-7-page=1",
        "query-12-page=3&amp;query-7-page=3",
    ] {
        assert!(left.contains(want), "missing {want}: {left}");
    }
    assert!(right.contains("Displaying 3 of 7"));
    assert!(right.contains("query-7-page=2&amp;query-12-page=4"));
    assert!(!left.contains("Item 001") && !right.contains("Item 004"));
    for bad in [
        "query-22-page",
        "omit-me",
        "Unpublished title",
        "Protected title",
        "Empty loop",
    ] {
        assert!(!fragment(&page).contains(bad), "unexpected {bad}");
    }
    // REST representations always use the first loop page.
    let value = site
        .visit("/wp-json/wp/v2/pages/10?query-7-page=2")
        .await
        .expect(200)
        .json();
    assert!(
        value["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("Displaying 1 – 2 of 7")
    );
    for name in [
        "query-total",
        "query-pagination",
        "query-pagination-next",
        "query-pagination-previous",
        "query-pagination-numbers",
    ] {
        let data = site
            .api(
                &admin,
                "GET",
                &format!("block-types/core/{name}"),
                Value::Null,
            )
            .await
            .expect(200)
            .json();
        assert_eq!(data["is_dynamic"], true);
    }
}

#[tokio::test]
async fn offsets_page_caps_numeric_permalinks_and_localized_controls() {
    let site = Site::new(true);
    let admin = site.admin().await;
    rows(&site, 9);
    let source =
        markup(json!({"query":{"orderBy":"id","order":"asc","perPage":2,"offset":1,"pages":2}}));
    let item = page(&site, &admin, "index", &source).await;
    let id = item["id"].as_i64().unwrap();
    let db = site.db();
    db::set(&db, "permalink_structure", "").unwrap();
    let url = format!("/?page_id={id}");
    let page = site.visit(&url).await.expect(200).text();
    let html = fragment(&page);
    assert!(html.contains("Item 002") && html.contains("Item 003") && !html.contains("Item 001"));
    assert!(html.contains(&format!("{BASE}/?page_id={id}&amp;query-page=2")));
    assert!(!html.contains("query-pagination-previous"));
    db::set(&db, "WPLANG", "ja").unwrap();
    let page = site
        .visit(&format!("{url}&query-page=2"))
        .await
        .expect(200)
        .text();
    let html = fragment(&page);
    assert!(html.contains("Item 004") && html.contains("Item 005"));
    assert!(
        html.contains("全9件中 4 – 5件を表示")
            && html.contains("前のページ")
            && html.contains("ページ送り")
    );
    assert!(!html.contains("query-pagination-next"));
    let outside = site
        .visit(&format!("{url}&query-page=3"))
        .await
        .expect(200)
        .text();
    assert!(fragment(&outside).contains("Empty loop"));
    assert!(!fragment(&outside).contains("Item 006") && !fragment(&outside).contains("<nav"));
    for invalid in ["0", "-1", "123abc", "18446744073709551615"] {
        let page = site
            .visit(&format!("{url}&query-page={invalid}"))
            .await
            .expect(200)
            .text();
        assert!(fragment(&page).contains("Item 002"));
    }
}

#[tokio::test]
async fn controls_stay_bounded_and_query_filters_are_enforced() {
    let site = Site::new(true);
    let admin = site.admin().await;
    rows(&site, 215);
    let all = markup(json!({"queryId":0,"query":{"perPage":1,"orderBy":"id","order":"asc"}}));
    page(&site, &admin, "archive", &all).await;
    let page_html = site
        .visit("/archive/?query-0-page=106")
        .await
        .expect(200)
        .text();
    let html = fragment(&page_html);
    assert!(html.contains("Item 106") && html.contains("query-0-page=215"));
    assert_eq!(html.matches("page-numbers dots").count(), 2);
    assert!(html.matches("query-0-page=").count() <= 6);
    let selected = markup(json!({"query":{"sticky":"only","author":"1,3","format":["image"]}}));
    page(&site, &admin, "picked", &selected).await;
    let page_html = site.visit("/picked/").await.expect(200).text();
    let html = fragment(&page_html);
    assert!(
        html.contains("1 result found") && html.contains("Item 002") && !html.contains("Item 003")
    );
    assert!(!html.contains("query-pagination"));
    let empty = markup(json!({"query":{"sticky":"exclude","format":["image"]}}));
    page(&site, &admin, "empty", &empty).await;
    let empty_html = site.visit("/empty/").await.expect(200).text();
    assert!(fragment(&empty_html).contains("Empty loop"));
    assert!(!fragment(&empty_html).contains("wp-block-post-template"));
}

#[tokio::test]
async fn query_supports_new_taxonomy_shape_parent_filters_and_excluding_the_current_page() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let category = site
        .api(&admin, "POST", "categories", json!({"name":"Team"}))
        .await
        .expect(201)
        .json();
    for (title, cat) in [
        ("Include me", category["id"].clone()),
        ("Skip me", json!(1)),
    ] {
        site.api(
            &admin,
            "POST",
            "posts",
            json!({"title":title,"status":"publish","categories":[cat]}),
        )
        .await
        .expect(201);
    }
    let first = markup(
        json!({"query":{"taxQuery":{"include":{"category":[category["id"]]},"exclude":{"category":[1]}}}}),
    );
    page(&site, &admin, "directory", &first).await;
    let body = site.visit("/directory/").await.expect(200).text();
    assert!(fragment(&body).contains("Include me") && !fragment(&body).contains("Skip me"));
    let source = markup(json!({"query":{"postType":"page","parents":[0],"excludeCurrent":true}}));
    page(&site, &admin, "tree", &source).await;
    site.api(
        &admin,
        "POST",
        "pages",
        json!({"title":"Deep child","status":"publish","parent":3}),
    )
    .await
    .expect(201);
    let tree = site.visit("/tree/").await.expect(200).text();
    let html = fragment(&tree);
    assert!(html.contains("directory") && !html.contains("Deep child") && !html.contains(">tree<"));
    let inherited = markup(json!({"query":{"inherit":true}}));
    page(&site, &admin, "singular", &inherited).await;
    let current = site.visit("/singular/").await.expect(200).text();
    assert!(
        fragment(&current).contains(">singular</a>")
            && fragment(&current).contains("1 result found")
    );
}

#[tokio::test]
async fn synced_pattern_loops_can_page_without_forwarding_unrelated_keys() {
    let site = Site::new(true);
    let admin = site.admin().await;
    rows(&site, 5);
    let pattern=site.api(&admin,"POST","blocks",json!({"status":"publish","title":"Loop","content":markup(json!({"queryId":51,"query":{"perPage":1,"orderBy":"id","order":"asc"}}))})).await.expect(201).json();
    page(
        &site,
        &admin,
        "pattern",
        &format!(r#"<!-- wp:block {{"ref":{}}} /-->"#, pattern["id"]),
    )
    .await;
    let html = site
        .visit("/pattern/?query-51-page=3&query-23-page=4")
        .await
        .expect(200)
        .text();
    let body = fragment(&html);
    assert!(
        body.contains("Item 003") && body.contains("query-51-page=4"),
        "{body}"
    );
    assert!(!body.contains("query-23-page"));
}

#[tokio::test]
async fn migration_remaps_nested_terms_and_multiple_authors_before_querying() {
    let site = Site::new(true);
    let source = markup(
        json!({"queryId":4,"query":{"perPage":5,"author":"91,92","taxQuery":{"include":{"category":[77]},"exclude":{"post_tag":[78]}}}}),
    );
    let xml = format!(
        r#"<rss xmlns:wp="http://wordpress.org/export/1.2/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
<wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>https://upstream.example.test</wp:base_blog_url>
<wp:author><wp:author_id>91</wp:author_id><wp:author_login>writer</wp:author_login></wp:author>
<wp:author><wp:author_id>92</wp:author_id><wp:author_login>auditor</wp:author_login></wp:author>
<wp:category><wp:term_id>77</wp:term_id><wp:category_nicename>journal</wp:category_nicename><wp:cat_name>Journal</wp:cat_name></wp:category>
<wp:tag><wp:term_id>78</wp:term_id><wp:tag_slug>excluded</wp:tag_slug><wp:tag_name>Excluded</wp:tag_name></wp:tag>
<item><title>Eligible</title><dc:creator>writer</dc:creator><wp:post_id>90</wp:post_id><wp:post_type>post</wp:post_type><wp:status>publish</wp:status><wp:post_name>eligible</wp:post_name><category domain="category" nicename="journal">Journal</category></item>
<item><title>Omitted</title><dc:creator>auditor</dc:creator><wp:post_id>93</wp:post_id><wp:post_type>post</wp:post_type><wp:status>publish</wp:status><wp:post_name>omitted</wp:post_name><category domain="category" nicename="journal">Journal</category><category domain="post_tag" nicename="excluded">Excluded</category></item>
<item><title>Index</title><dc:creator>writer</dc:creator><wp:post_id>200</wp:post_id><wp:post_type>page</wp:post_type><wp:status>publish</wp:status><wp:post_name>index</wp:post_name><content:encoded><![CDATA[{source}]]></content:encoded></item>
</channel></rss>"#
    );
    let db = site.db();
    let report = wordpress_rust::wxr::import(&db, BASE, &xml, None, false).unwrap();
    assert_eq!(report.remapped_block_ids, 4);
    assert_eq!(report.missing_block_ids, 0);
    let content = wordpress_rust::posts::get(&db, "page", 200)
        .unwrap()
        .content;
    for expected in [
        r#""author":"2,3""#,
        r#""category":[2]"#,
        r#""post_tag":[3]"#,
    ] {
        assert!(content.contains(expected), "missing {expected}: {content}");
    }
    let html = site.visit("/index/").await.expect(200).text();
    let body = fragment(&html);
    assert!(
        body.contains("Eligible") && !body.contains("Omitted"),
        "{body}"
    );
}
