//! PHP-free reference: WP_REST_Posts_Controller and WP_Query's first-page
//! sticky pass are pinned in wp-includes. Real routers, synthetic rows only.
mod common;
use common::{Client, Reply, Site};
use serde_json::{Value, json};
use wordpress_rust::db;

const API: &str = "/wp-json/wp/v2/posts?per_page=2&_fields=id";
fn setup() -> Site {
    let site = Site::new(true);
    let db = site.db();
    db::set(&db, "posts_per_page", "2").unwrap();
    db.execute_batch("
        WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<8)
        INSERT INTO wp_posts(ID, post_type, post_author, post_date, post_name, post_title, post_status, sticky, post_content)
        SELECT n,'post',1,printf('2025-11-%02d 10:00:00',n),'pin-'||n,'Story #'||n,
         CASE n WHEN 7 THEN 'draft' WHEN 8 THEN 'private' ELSE 'publish' END,
         n IN (1,3,5,7,8),'Body #'||n FROM ids;
        INSERT INTO wp_posts(ID,post_type,post_author,post_name,post_title,post_status)
        VALUES(9,'page',1,'bulletins','Bulletins','publish'),(10,'page',1,'welcome','Welcome','publish');
    ").unwrap();
    site
}
fn ids(reply: &Reply) -> Vec<i64> {
    reply
        .expect(200)
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let id = item["id"].as_i64().unwrap();
            assert_eq!(*item, json!({"id":id}));
            id
        })
        .collect()
}
fn listed(body: &str) -> Vec<u8> {
    body.split("Story #")
        .skip(1)
        .map(|s| s.as_bytes()[0] - b'0')
        .collect()
}
#[tokio::test]
async fn discovery_boolean_and_first_page_promotions_keep_the_original_rest_pagination() {
    let site = setup();
    let guest = Client::default();
    let controller =
        include_str!("../wp-includes/rest-api/endpoints/class-wp-rest-posts-controller.php");
    assert!(
        controller.contains("$query_params['ignore_sticky']")
            && controller.contains("unset( $args['ignore_sticky_posts'] )")
    );
    let query = include_str!("../wp-includes/class-wp-query.php");
    assert!(query.contains("if ( $this->is_home && $page <= 1"));
    let option = site
        .api(&guest, "OPTIONS", "posts", Value::Null)
        .await
        .expect(200)
        .json();
    let args = &option["endpoints"][0]["args"];
    assert_eq!(
        args["ignore_sticky"],
        json!({"type":"boolean","default":true,"required":false})
    );
    assert!(
        option["endpoints"][1]["args"]
            .get("ignore_sticky")
            .is_none()
    );
    let index = site
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    assert_eq!(
        index["routes"]["/wp/v2/posts"]["endpoints"][0]["args"],
        *args
    );
    for base in ["pages", "media", "blocks", "navigation"] {
        assert!(
            index["routes"][format!("/wp/v2/{base}")]["endpoints"][0]["args"]
                .get("ignore_sticky")
                .is_none()
        );
    }
    for suffix in ["", "&ignore_sticky=true", "&ignore_sticky=1"] {
        assert_eq!(ids(&site.visit(&format!("{API}{suffix}")).await), [6, 5]);
    }
    let path = format!("{API}&ignore_sticky=false");
    let first = site.visit(&path).await;
    assert_eq!(ids(&first), [5, 3, 1, 6]);
    assert_eq!(first.headers["x-wp-total"], "6");
    assert_eq!(first.headers["x-wp-totalpages"], "3");
    let link = first.headers["link"].to_str().unwrap();
    assert!(
        link.contains("ignore_sticky=false") && link.contains("page=2"),
        "{link}"
    );
    let head = site.request(&guest, "HEAD", &path, &[], vec![]).await;
    assert!(head.expect(200).bytes.is_empty());
    for h in ["x-wp-total", "x-wp-totalpages", "link"] {
        assert_eq!(first.headers[h], head.headers[h]);
    }
    for (suffix, expected) in [
        ("&page=2", &[4, 3][..]),
        ("&page=3", &[2, 1]),
        ("&offset=1", &[5, 4]),
        ("&exclude=3,1", &[5, 6]),
        ("&include=1,6", &[6, 1]),
        ("&sticky=true", &[5, 3]),
        ("&sticky=false", &[6, 4]),
        ("&search=Story", &[6, 5]),
        ("&slug=pin-6", &[6]),
        ("&author=1", &[6, 5]),
        ("&orderby=id&order=asc", &[1, 5, 3, 2]),
    ] {
        assert_eq!(
            ids(&site.visit(&format!("{path}{suffix}")).await),
            expected,
            "{suffix}"
        );
    }
    site.visit(&format!("{API}&ignore_sticky=guess"))
        .await
        .expect(400);
    site.visit(&format!("{path}&status=private"))
        .await
        .expect(401);
    let admin = site.admin().await;
    assert_eq!(
        ids(&site
            .request(
                &admin,
                "GET",
                &format!("{path}&status=draft&context=edit"),
                &[],
                vec![]
            )
            .await),
        [7]
    );
}
#[tokio::test]
async fn both_home_variants_show_off_page_stickies_once_then_retain_natural_page_order() {
    let mut site = setup();
    assert_eq!(
        listed(&site.visit("/").await.expect(200).text()),
        [5, 3, 1, 6]
    );
    for url in ["/?paged=2", "/page/2/"] {
        assert_eq!(listed(&site.visit(url).await.expect(200).text()), [4, 3]);
    }
    assert_eq!(
        listed(&site.visit("/?paged=3").await.expect(200).text()),
        [2, 1]
    );
    let db = site.db();
    for (k, v) in [
        ("show_on_front", "page"),
        ("page_on_front", "10"),
        ("page_for_posts", "9"),
    ] {
        db::set(&db, k, v).unwrap();
    }
    site.reset_server();
    assert!(listed(&site.visit("/").await.expect(200).text()).is_empty());
    for url in ["/bulletins/", "/?page_id=9"] {
        assert_eq!(
            listed(&site.visit(url).await.expect(200).text()),
            [5, 3, 1, 6]
        );
    }
    let actor = site.admin().await;
    site.api(
        &actor,
        "POST",
        "posts/1",
        json!({"sticky":false,"version":1}),
    )
    .await
    .expect(200);
    site.reset_server();
    assert_eq!(
        listed(&site.visit("/bulletins/").await.expect(200).text()),
        [5, 3, 6]
    );
    assert_eq!(
        ids(&site.visit(&format!("{API}&ignore_sticky=0")).await),
        [5, 3, 6]
    );
}
#[tokio::test]
async fn a_query_loop_obeys_explicit_sticky_modes_exclusions_and_protected_posts() {
    let site = setup();
    let controller = include_str!("../wp-includes/blocks.php");
    assert!(controller.contains("function build_query_vars_from_query_block("));
    let db = site.db();
    // A protected sticky must not be added by the second pass on a public
    // Query Loop. A private or draft one is not in its candidate list either.
    db.execute(
        "INSERT INTO post_passwords(post_id,password_hash) VALUES(1,'placeholder')",
        [],
    )
    .unwrap();
    let content = |options: Value| {
        format!(
            r#"<!-- wp:query {{"query":{options}}} --><!-- wp:post-template --><!-- wp:post-title /--><!-- /wp:post-template --><!-- /wp:query -->"#
        )
    };
    for (policy, expect) in [
        (json!({"perPage":2,"sticky":""}), &[5, 3, 6][..]),
        (json!({"perPage":2}), &[5, 3, 6]),
        (json!({"perPage":2,"sticky":"ignore"}), &[6, 5]),
        (json!({"perPage":2,"sticky":"only"}), &[5, 3]),
        (json!({"perPage":2,"sticky":"exclude"}), &[6, 4]),
        (json!({"perPage":2,"exclude":[3]}), &[5, 6]),
        (json!({"perPage":2,"offset":2}), &[4, 3]),
    ] {
        db.execute(
            "UPDATE wp_posts SET post_content=? WHERE ID=10",
            [content(policy.clone())],
        )
        .unwrap();
        let html = site.visit("/welcome/").await.expect(200).text();
        assert_eq!(listed(&html), expect, "{policy}: {html}");
    }
    db.execute(
        "UPDATE wp_posts SET post_content=? WHERE ID=10",
        [content(json!({"perPage":2}))],
    )
    .unwrap();
    assert_eq!(
        listed(
            &site
                .visit("/welcome/?query-page=2")
                .await
                .expect(200)
                .text()
        ),
        [4, 3]
    );
}
#[tokio::test]
async fn promotion_has_a_response_ceiling_even_with_many_old_stickies() {
    let site = Site::new(true);
    site.db()
        .execute_batch(
            "WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<105)
        INSERT INTO wp_posts(ID,post_type,post_author,post_name,post_title,post_status,sticky)
        SELECT n,'post',1,'slug-'||n,'Record '||n,'publish',n<105 FROM ids;",
        )
        .unwrap();
    let first = site.visit(&format!("{API}&ignore_sticky=false")).await;
    let rows = ids(&first);
    assert_eq!(rows.len(), 100);
    assert_eq!(rows[0], 104);
    assert_eq!(rows[99], 105);
    assert_eq!(first.headers["x-wp-total"], "105");
    assert_eq!(first.headers["x-wp-totalpages"], "53");
}

#[tokio::test]
async fn an_existing_native_taxonomy_keeps_its_argument_and_filter() {
    use wordpress_rust::extensions;
    let mut site = setup();
    let db = site.db();
    let manifest = json!({"api_version":1,"id":"archives","name":"Legacy fields","version":"1.0",
        "taxonomies":{"ignore_sticky":{"label":"Existing label","types":["post"],"hierarchical":false}}});
    extensions::install(&db, manifest.to_string().as_bytes()).unwrap();
    extensions::command(&db, &["activate".into(), "archives".into()]).unwrap();
    site.reset_server();
    let admin = site.admin().await;
    let term = site
        .api(&admin, "POST", "ignore_sticky", json!({"name":"Notes"}))
        .await
        .expect(201)
        .json()["id"]
        .as_i64()
        .unwrap();
    site.api(
        &admin,
        "POST",
        "posts/6",
        json!({"version":1,"ignore_sticky":[term]}),
    )
    .await
    .expect(200);
    let option = site
        .api(&admin, "OPTIONS", "posts", Value::Null)
        .await
        .expect(200)
        .json();
    let read = &option["endpoints"][0]["args"]["ignore_sticky"];
    assert_eq!(read["type"], json!(["object", "array"]));
    assert_eq!(read["oneOf"][0]["items"]["type"], "integer");
    assert!(
        read["oneOf"][1]["properties"]
            .get("include_children")
            .is_none()
    );
    assert_eq!(
        option["endpoints"][1]["args"]["ignore_sticky"]["type"],
        "array"
    );
    assert_eq!(
        ids(&site
            .visit(&format!(
                "{API}&ignore_sticky[terms][]={term}&ignore_sticky[operator]=OR"
            ))
            .await),
        [6]
    );
    assert_eq!(
        ids(&site.visit(&format!("{API}&ignore_sticky={term}")).await),
        [6]
    );
    site.visit(&format!("{API}&ignore_sticky=false"))
        .await
        .expect(400);
    // The site's own front page is not a REST request and needs no parameter.
    assert_eq!(
        listed(&site.visit("/").await.expect(200).text()),
        [5, 3, 1, 6]
    );
}
