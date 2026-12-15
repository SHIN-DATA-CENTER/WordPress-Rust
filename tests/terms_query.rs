mod common;
use common::{BASE, Site};
use serde_json::{Value, json};
use wordpress_rust::{terms, wxr};

const FIELDS: &str = r#"<!-- wp:term-name {"level":3,"isLink":true} /--><!-- wp:term-count {"bracketType":"square"} /--><!-- wp:term-description /-->"#;
fn template(query: Value, body: &str) -> String {
    format!(
        r#"<!-- wp:terms-query {{"termQuery":{query}}} --><div class="wp-block-terms-query"><!-- wp:term-template -->{body}<!-- /wp:term-template --></div><!-- /wp:terms-query -->"#
    )
}
fn seeded() -> Site {
    let s = Site::new(true);
    let db = s.db();
    for (id, tax, name, slug, desc, parent) in [
        (2, "category", "Travel", "travel", "Parent", 0),
        (3, "category", "East", "east", "Child", 2),
        (
            4,
            "category",
            "Unused",
            "unused",
            "Only draft associations",
            0,
        ),
        (5, "category", "Forest", "forest", "Trees", 0),
        (6, "post_tag", "Blue & sky", "blue", "Sea <sky>", 0),
        (7, "post_tag", "North", "north", "", 0),
    ] {
        assert_eq!(
            terms::insert(&db, tax, name, slug, desc, parent).unwrap(),
            id
        );
    }
    db.execute_batch("INSERT INTO wp_posts(post_type,post_author,post_name,post_status,post_title) VALUES
        ('post',1,'first','publish','First article'),('post',1,'second','publish','Second article'),
        ('post',1,'draft','draft','Draft article'),('page',1,'index-of-terms','publish','Index of terms');").unwrap();
    terms::assign(&db, 1, "category", &[3, 5]).unwrap();
    terms::assign(&db, 2, "category", &[3]).unwrap();
    terms::assign(&db, 3, "category", &[4]).unwrap();
    terms::assign(&db, 1, "post_tag", &[6]).unwrap();
    terms::assign(&db, 2, "post_tag", &[7]).unwrap();
    s
}
async fn page(s: &Site, markup: &str) -> String {
    s.db()
        .execute(
            "UPDATE wp_posts SET post_content=? WHERE post_name='index-of-terms'",
            [markup],
        )
        .unwrap();
    s.visit("/index-of-terms/").await.expect(200).text()
}

#[tokio::test]
async fn term_cards_keep_hierarchy_and_the_explicit_order_and_quote_taxonomy_data() {
    let s = seeded();
    let top = page(&s, &template(json!({}), FIELDS)).await;
    assert!(top.contains("wp-block-term-template"));
    assert!(top.contains("href=\"/category/travel/\"") && top.contains("Forest"));
    assert!(!top.contains(">East</a>") && !top.contains("Unused"));
    let nested = page(
        &s,
        &template(
            json!({"showNested":true,"orderBy":"count","order":"DESC","perPage":2}),
            FIELDS,
        ),
    )
    .await;
    assert!(nested.contains("href=\"/category/travel/east/\""));
    assert!(nested.find(">East</a>").unwrap() < nested.find(">Forest</a>").unwrap());
    assert!(nested.contains("wp-block-term-count\">[2]"));
    assert!(!nested.contains("Parent"));
    let selected = page(
        &s,
        &template(
            json!({"include":[5,3,5,4],"hideEmpty":false,"order":"desc"}),
            FIELDS,
        ),
    )
    .await;
    assert!(selected.find(">Forest</a>").unwrap() < selected.find(">East</a>").unwrap());
    assert_eq!(selected.matches(">Forest</a>").count(), 1);
    assert!(selected.contains("Only draft associations"));
    let tags = page(
        &s,
        &template(json!({"taxonomy":"post_tag","include":[6]}), FIELDS),
    )
    .await;
    assert!(tags.contains("<h3 class=\"wp-block-term-name\">"));
    assert!(tags.contains("Blue &amp; sky") && tags.contains("Sea &lt;sky&gt;"));
    assert!(tags.contains("href=\"/tag/blue/\""));
    assert!(!tags.contains("wp-block-term-description\"></div>"));
}

#[tokio::test]
async fn contexts_do_not_leak_and_bad_or_missing_term_selections_never_expand() {
    let s = seeded();
    let fields = r#"<!-- wp:term-name /--><!-- wp:term-count {"bracketType":"angle"} /--><!-- wp:post-title /-->"#;
    let first = template(json!({"include":[5]}), fields);
    let second = template(json!({"taxonomy":"post_tag","include":["7"]}), fields);
    let html = page(&s, &format!("{FIELDS}{first}{second}{FIELDS}")).await;
    assert_eq!(html.matches("class=\"wp-block-term-name\"").count(), 2);
    assert_eq!(html.matches("&lt;1&gt;").count(), 2);
    assert_eq!(html.matches("wp-block-term-template").count(), 2);
    assert!(
        html.contains(">Forest</p>")
            && html.contains(">North</p>")
            && html.matches("Index of terms").count() >= 3
    );
    for invalid in [
        json!({"taxonomy":"unknown"}),
        json!({"include":[0]}),
        json!({"include":"bad"}),
        json!({"include":[999999]}),
        json!({"include":[6]}),
        json!({"orderBy":"unknown"}),
    ] {
        let html = page(&s, &template(invalid, FIELDS)).await;
        assert!(!html.contains("wp-block-term-template"));
    }
    let inside = template(json!({"include":[5]}), &format!("{second}{fields}"));
    let nested = page(&s, &inside).await;
    assert!(!nested.contains(">North</p>") && nested.contains(">Forest</p>"));
}

#[tokio::test]
async fn imported_term_lists_bind_only_the_translated_ids_or_remain_empty() {
    let s = seeded();
    let good = template(json!({"include":[3,5]}), FIELDS);
    let missing = template(json!({"include":[40404]}), FIELDS);
    let source = format!("{good}{missing}");
    page(&s, &source).await;
    let xml = wxr::export(&s.db(), BASE).unwrap();
    let d = Site::new(true);
    for i in 1..=6 {
        terms::insert(
            &d.db(),
            "category",
            &format!("Occupied {i}"),
            &format!("occupied-{i}"),
            "",
            0,
        )
        .unwrap();
    }
    wxr::import(&d.db(), BASE, &xml, None, false).unwrap();
    let html = d.visit("/index-of-terms/").await.expect(200).text();
    assert!(
        html.contains(">East</a>") && html.contains(">Forest</a>") && !html.contains("Occupied")
    );
    assert_eq!(html.matches("wp-block-term-template").count(), 1);
    let raw: String = d
        .db()
        .query_row(
            "SELECT post_content FROM wp_posts WHERE post_name='index-of-terms'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(raw.contains("\"include\":[0]") && !raw.contains("\"include\":[3,5]"));
    wxr::import(&d.db(), BASE, &xml, None, false).unwrap();
    assert_eq!(d.visit("/index-of-terms/").await.expect(200).text(), html);
}
