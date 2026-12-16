//! The public query is the sole source of pagination context. In-content
//! Query Loops keep their own, independent pagination and request keys.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::path::Path;
use wordpress_rust::{
    db,
    theme_convert::{Options, analyze},
    themes::{self, Package},
};

async fn populate(s: &Site, a: &Client, count: usize) {
    for i in 0..=count {
        let status = if i == count { "draft" } else { "publish" };
        s.api(
            a,
            "POST",
            "posts",
            json!({"title":format!("Atlas {i}"),"status":status,"content":"Published body"}),
        )
        .await
        .expect(201);
    }
}
async fn save(s: &Site, a: &Client, key: &str, markup: &str) {
    s.api(
        a,
        "POST",
        &format!("templates/paper//{key}"),
        json!({"content":markup,"version":0}),
    )
    .await
    .expect(200);
}
fn nav(page: &str) -> &str {
    let (_, start) = page
        .split_once("<nav class=\"wp-block-query-pagination\"")
        .unwrap();
    assert!(!page.contains("<nav class=\"pagination\""));
    start.split_once("</nav>").unwrap().0
}

#[tokio::test]
async fn typed_search_pagination_is_exactly_once_and_uses_only_site_query_and_visible_totals() {
    let s = Site::new(true);
    let a = s.admin().await;
    populate(&s, &a, 13).await;
    db::set(&s.db(), "posts_per_page", "2").unwrap();
    save(
        &s,
        &a,
        "search",
        r#"<main>{{searchTitle}}{{queryRange}}{{content}}{{queryPagination:chevron-icons}}</main>"#,
    )
    .await;
    let page = s
        .visit("/?post_type=post&s=Atlas&paged=4&status=draft&unused=no")
        .await
        .expect(200)
        .text();
    assert!(page.contains("Displaying 7 – 8 of 13"));
    assert_eq!(
        page.matches("<nav class=\"wp-block-query-pagination\"")
            .count(),
        1
    );
    let controls = nav(&page);
    for (num, row) in [(1, "Page 1"), (3, "Page 3"), (5, "Page 5"), (7, "Page 7")] {
        assert!(controls.contains(&format!(
            "aria-label=\"{row}\" href=\"/?paged={num}&amp;post_type=post&amp;s=Atlas\""
        )));
    }
    assert!(!controls.contains("unused") && !controls.contains("draft"));
    assert_eq!(controls.matches("page-numbers dots").count(), 2);
    assert!(controls.contains("aria-current=\"page\" class=\"page-numbers current\">4"));
    assert!(
        controls.contains("aria-label=\"Previous Page\"")
            && controls.contains("aria-label=\"Next Page\"")
    );
    assert!(controls.contains("«") && controls.contains("»") && !controls.contains(">Next Page<"));
    let last = s.visit("/?s=Atlas&paged=7").await.expect(200).text();
    assert!(last.contains("Displaying 13 of 13"));
    assert!(!nav(&last).contains("query-pagination-next"));
    s.visit("/?s=Atlas&paged=8").await.expect(404);
    let empty = s.visit("/?s=NotPresent").await.expect(200).text();
    assert!(empty.contains("Displaying 0 of 0"));
    assert!(!empty.contains("<nav class=\"wp-block-query-pagination\""));
}

#[tokio::test]
async fn source_blocks_preserve_control_order_arrow_choice_language_and_pretty_paths() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    populate(&s, &a, 3).await;
    save(
        &s,
        &a,
        "index",
        r#"<!-- wp:query-total /--><!-- wp:query /-->
<!-- wp:query-pagination {"paginationArrow":"arrow"} -->
<!-- wp:query-pagination-previous /-->
<!-- wp:query-pagination-next /-->
<!-- /wp:query-pagination -->"#,
    )
    .await;
    db::set(&s.db(), "posts_per_page", "1").unwrap();
    s.reset_server();
    let first = s.visit("/").await.expect(200).text();
    assert!(first.contains("3 results found"));
    assert!(first.contains("<header class=\"intro\"><h1>Latest stories</h1></header>"));
    assert!(!nav(&first).contains("query-pagination-previous"));
    assert!(nav(&first).contains("Next Page") && nav(&first).contains("→"));
    assert!(!nav(&first).contains("page-numbers"));
    let single = s.visit("/?p=1").await.expect(200).text();
    assert!(
        !single.contains("wp-block-query-total") && !single.contains("wp-block-query-pagination")
    );
    db::set(&s.db(), "WPLANG", "ja").unwrap();
    let middle = s
        .visit("/category/uncategorized/?paged=2")
        .await
        .expect(200)
        .text();
    assert!(middle.contains("3件の結果"));
    let pager = nav(&middle);
    assert!(
        pager.contains("ページ送り")
            && pager.contains("次のページ")
            && pager.contains("前のページ")
    );
    assert!(
        pager.contains("/category/uncategorized/?paged=1")
            && pager.contains("/category/uncategorized/?paged=3")
    );
    save(
        &s,
        &a,
        "search",
        r#"<!-- wp:query-total {"displayType":"range-display"} /--><!-- wp:query /-->
<!-- wp:query-pagination --><!-- wp:query-pagination-numbers /--><!-- /wp:query-pagination -->"#,
    )
    .await;
    let results = s.visit("/?s=Atlas&paged=2").await.expect(200).text();
    assert!(results.contains("全3件中 2件を表示"));
    assert!(
        nav(&results).contains("page-numbers current")
            && !nav(&results).contains("query-pagination-next")
    );
}

#[tokio::test]
async fn bundled_archives_keep_the_two_distinct_inherited_query_pager_shapes() {
    let s = Site::new(true);
    populate(&s, &s.admin().await, 2).await;
    db::set(&s.db(), "posts_per_page", "1").unwrap();
    for (theme, slot, numbers) in [
        ("twentytwentytwo", "{{queryPagination:arrow}}", true),
        ("twentytwentythree", "{{queryButtons:arrow}}", false),
    ] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("wp-content/themes")
            .join(theme);
        let output = analyze(&root, &Options::default()).unwrap();
        let json: Value = serde_json::from_str(&output.package).unwrap();
        let archive = json["templates"]["archive"].as_str().unwrap();
        assert!(archive.contains(slot), "{archive}");
        let package = Package::parse(&output.package).unwrap();
        package.install(&s.db(), false).unwrap();
        themes::activate(&s.db(), &package.slug).unwrap();
        let page = s.visit("/?s=Atlas").await.expect(200).text();
        assert!(nav(&page).contains("wp-block-query-pagination-next"));
        assert_eq!(nav(&page).contains("page-numbers"), numbers, "{theme}");
    }
}

#[tokio::test]
async fn invalid_pager_shapes_and_repeated_totals_never_change_the_active_template() {
    let s = Site::new(true);
    let a = s.admin().await;
    for source in [
        "{{queryTotal}}{{content}}{{queryRange}}",
        "{{queryNumbers}}{{content}}{{queryButtons:arrow}}",
        "{{content}}{{queryPagination:}}",
        "{{content}}{{queryPagination:random}}",
        "{{content}}{{queryNumbers:arrow}}",
        r#"<!-- wp:query-total {"displayType":"unknown"} /--><!-- wp:query /-->"#,
        r#"<!-- wp:query /--><!-- wp:query-pagination --><!-- wp:query-pagination-next /--><!-- /wp:query-pagination -->"#,
        r#"<!-- wp:query /--><!-- wp:query-pagination --><!-- wp:query-pagination-previous {"label":"Back"} /--><!-- wp:query-pagination-next /--><!-- /wp:query-pagination -->"#,
    ] {
        s.api(
            &a,
            "POST",
            "templates/paper//archive",
            json!({"content":source,"version":0}),
        )
        .await
        .expect(400);
    }
    for part in ["{{queryTotal}}", "{{queryPagination}}"] {
        s.api(
            &a,
            "POST",
            "template-parts/paper//footer",
            json!({"version":0,"content":part}),
        )
        .await
        .expect(400);
    }
    assert_eq!(
        s.api(&a, "GET", "templates/paper//archive", Value::Null)
            .await
            .expect(200)
            .json()["version"],
        0
    );
}
