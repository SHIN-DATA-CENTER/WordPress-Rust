mod common;
use common::*;
use serde_json::{Value, json};

const API: &str = "/wp-json/wp/v2";
async fn create(s: &Site, actor: &Client, kind: &str, item: Value) -> Value {
    let response = s.api(actor, "POST", kind, item).await;
    let data = response.expect(201).json();
    assert_eq!(
        response.headers["location"],
        data["_links"]["self"][0]["href"].as_str().unwrap()
    );
    data
}

#[tokio::test]
async fn discover_a_page_then_navigate_filtered_results_and_wrapped_errors() {
    let source = include_str!("../wp-includes/rest-api/class-wp-rest-server.php");
    for key in [
        "'_envelope'",
        "'body'",
        "'status'",
        "'headers'",
        "'_method'",
    ] {
        assert!(source.contains(key));
    }
    let s = Site::new(true);
    let admin = s.admin().await;
    for n in 1..=3 {
        create(
            &s,
            &admin,
            "posts",
            json!({"title":format!("Lake {n}"),"content":"Public","status":"publish"}),
        )
        .await;
    }
    let singular = s.visit("/lake-1/").await;
    let head = singular.expect(200).text();
    let resource = format!("{BASE}{API}/posts/1");
    assert!(head.contains("rel=\"https://api.w.org/\""));
    assert!(head.contains(&format!(
        r#"rel="alternate" type="application/json" href="{resource}""#
    )));
    let discovery: Vec<_> = singular
        .headers
        .get_all("link")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert!(discovery.iter().any(|link| link.contains(&resource)));
    let url = format!(
        "{API}/posts?per_page=1&page=2&search=Lake&_fields[]=id&_fields[]=title.rendered&orderby=id&order=asc&password=not-to-be-echoed&_wpnonce=synthetic"
    );
    let mid = s.visit(&url).await;
    assert_eq!(
        mid.expect(200).json(),
        json!([{"id":2,"title":{"rendered":"Lake 2"}}])
    );
    assert_eq!(mid.headers["x-wp-total"], "3");
    let links = mid.headers["link"].to_str().unwrap();
    assert!(links.contains("rel=\"prev\"") && links.contains("rel=\"next\""));
    assert!(!links.contains("password") && !links.contains("_wpnonce"));
    for (entry, id) in links.split(", ").zip([1, 3]) {
        let href = entry
            .split_once('>')
            .unwrap()
            .0
            .trim_start_matches('<')
            .strip_prefix(BASE)
            .unwrap();
        let adjacent = s.visit(href).await.expect(200).json();
        assert_eq!(
            adjacent,
            json!([{"id":id,"title":{"rendered":format!("Lake {id}")}}])
        );
    }
    let wrapped=s.visit("/?rest_route=/wp/v2/posts&offset=1&per_page=1&orderby=id&order=asc&_fields=id&_envelope=1").await.expect(200).json();
    assert_eq!(wrapped["status"], 200);
    assert_eq!(wrapped["headers"]["X-WP-TotalPages"], 3);
    assert!(
        wrapped["headers"]["Link"]
            .as_str()
            .unwrap()
            .contains("offset=2")
    );
    assert_eq!(wrapped["body"], json!([{"id":2}]));
    let missing = s
        .visit("/wp-json/wp/v2/posts/800?_envelope")
        .await
        .expect(200)
        .json();
    assert_eq!(missing["status"], 404);
    assert_eq!(missing["body"]["data"]["status"], 404);
    assert_eq!(missing["headers"], json!({}));
    let head = s
        .request(
            &Client::default(),
            "HEAD",
            "/wp-json/wp/v2/posts?per_page=1&_envelope",
            &[],
            vec![],
        )
        .await;
    assert!(head.expect(200).bytes.is_empty());
    assert_eq!(head.headers["x-wp-total"], "3");
    assert!(
        s.visit("/?_envelope")
            .await
            .expect(200)
            .text()
            .starts_with("<!doctype html>")
    );
}

#[tokio::test]
async fn requested_embeddings_use_public_views_and_only_approved_replies() {
    let s = Site::new(true);
    let a = s.admin().await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Trail","content":"Publication body","status":"publish"}),
    )
    .await;
    create(
        &s,
        &a,
        "comments",
        json!({"post":1,"content":"Visible reply"}),
    )
    .await;
    create(
        &s,
        &a,
        "comments",
        json!({"post":1,"content":"On hold","status":"hold"}),
    )
    .await;
    let item = s
        .visit("/wp-json/wp/v2/posts/1?_embed=author,replies")
        .await
        .expect(200)
        .json();
    let related = item["_embedded"].as_object().unwrap();
    assert_eq!(related.len(), 2);
    assert_eq!(related["author"][0]["id"], 1);
    assert!(related["author"][0].get("email").is_none());
    assert!(related["author"][0].get("roles").is_none());
    assert_eq!(related["replies"][0].as_array().unwrap().len(), 1);
    let comment = &related["replies"][0][0];
    assert!(
        comment["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains("Visible reply")
    );
    assert!(comment.get("author_email").is_none());
    assert!(comment.get("status").is_none());
    let result = s
        .visit("/wp-json/wp/v2/posts?_embed=wp:term&_fields=id,_embedded.wp:term.name")
        .await
        .expect(200)
        .json();
    assert_eq!(
        result[0]["_embedded"]["wp:term"][0][0]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    assert!(result[0]["_embedded"].get("author").is_none());
    let brief = s
        .visit("/wp-json/wp/v2/posts/1?context=embed")
        .await
        .expect(200)
        .json();
    for key in ["content", "meta", "modified", "status", "guid"] {
        assert!(brief.get(key).is_none(), "{key}");
    }
    assert_eq!(brief["title"]["rendered"], "Trail");
    let parent = create(
        &s,
        &a,
        "pages",
        json!({"title":"Regions","status":"publish"}),
    )
    .await;
    let child = create(
        &s,
        &a,
        "pages",
        json!({"title":"North","status":"publish","parent":parent["id"]}),
    )
    .await;
    let details = s
        .visit(&format!("{API}/pages/{}?_embed=up", child["id"]))
        .await
        .expect(200)
        .json();
    assert_eq!(details["_embedded"]["up"][0]["id"], parent["id"]);
    assert!(details["_embedded"]["up"][0].get("content").is_none());
}

#[tokio::test]
async fn search_supports_subtype_lists_public_terms_and_format_archives() {
    for handler in [
        include_str!("../wp-includes/rest-api/search/class-wp-rest-post-search-handler.php"),
        include_str!("../wp-includes/rest-api/search/class-wp-rest-term-search-handler.php"),
        include_str!("../wp-includes/rest-api/search/class-wp-rest-post-format-search-handler.php"),
    ] {
        assert!(handler.contains("function prepare_item_links"));
    }
    let s = Site::new(true);
    let a = s.admin().await;
    let cat = create(&s, &a, "categories", json!({"name":"Map Journal"})).await;
    create(&s, &a, "tags", json!({"name":"Map Tag"})).await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Map Story","format":"gallery","status":"publish"}),
    )
    .await;
    create(
        &s,
        &a,
        "pages",
        json!({"title":"Map Page","status":"publish"}),
    )
    .await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Map Draft","status":"draft","format":"aside"}),
    )
    .await;
    let posts = s
        .visit("/wp-json/wp/v2/search?search=Map&subtype=post,page&_embed=self")
        .await
        .expect(200)
        .json();
    assert_eq!(posts.as_array().unwrap().len(), 2);
    for item in posts.as_array().unwrap() {
        assert_eq!(item["id"], item["_embedded"]["self"][0]["id"]);
        assert!(item["_embedded"]["self"][0].get("content").is_none());
    }
    let terms=s.visit("/wp-json/wp/v2/search?type=term&search=Map&subtype[]=category&subtype[]=post_tag&_embed").await.expect(200).json();
    assert_eq!(terms.as_array().unwrap().len(), 2);
    assert_eq!(terms[0]["id"], cat["id"]);
    assert_eq!(terms[0]["subtype"], "category");
    assert_eq!(terms[0]["_embedded"]["self"][0]["name"], "Map Journal");
    assert_eq!(terms[1]["subtype"], "post_tag");
    assert!(terms[1]["_embedded"]["self"][0].get("count").is_none());
    let one = s
        .visit("/wp-json/wp/v2/search?type=term&subtype=post_tag&_fields=title")
        .await
        .expect(200)
        .json();
    assert_eq!(one, json!([{"title":"Map Tag"}]));
    s.visit("/wp-json/wp/v2/search?type=term&subtype=post")
        .await
        .expect(400);
    s.visit("/wp-json/wp/v2/search?subtype=wp_block")
        .await
        .expect(400);
    let formats = s
        .visit("/wp-json/wp/v2/search?type=post-format")
        .await
        .expect(200)
        .json();
    assert_eq!(formats.as_array().unwrap().len(), 1);
    assert_eq!(formats[0]["id"], "gallery");
    let path = formats[0]["url"]
        .as_str()
        .unwrap()
        .strip_prefix(BASE)
        .unwrap();
    let archive = s.visit(path).await.expect(200).text();
    let articles = archive
        .split_once(r#"<div class="stories">"#)
        .unwrap()
        .1
        .split_once(r#"<nav class="pagination""#)
        .unwrap()
        .0;
    assert!(
        articles.contains("Map Story")
            && !articles.contains("Map Draft")
            && !articles.contains("Map Page")
    );
    assert_eq!(articles.matches(r#"<article class="story">"#).count(), 1);
}

#[tokio::test]
async fn post_method_transport_preserves_write_auth_and_single_dispatch() {
    let s = Site::new(true);
    let a = s.admin().await;
    let created = s
        .api(
            &a,
            "POST",
            "posts?_envelope",
            json!({"title":"Map","status":"publish"}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(created["status"], 201);
    assert_eq!(
        created["headers"]["Location"],
        format!("{BASE}{API}/posts/1")
    );
    let mut no_nonce = a.clone();
    no_nonce.nonce.clear();
    s.api(
        &no_nonce,
        "POST",
        "posts/1?_method=PATCH",
        json!({"title":"No"}),
    )
    .await
    .expect(403);
    s.visit("/wp-json/wp/v2/posts/1?_method=DELETE")
        .await
        .expect(400);
    let updated = s
        .api(
            &a,
            "POST",
            "posts/1?_method=PATCH",
            json!({"title":"Revised"}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(updated["title"]["raw"], "Revised");
    let result = s
        .request(
            &a,
            "POST",
            "/wp-json/wp/v2/posts/1?_envelope",
            &[("x-http-method-override", "DELETE")],
            vec![],
        )
        .await
        .expect(200)
        .json();
    assert_eq!(result["status"], 200);
    s.visit("/wp-json/wp/v2/posts/1").await.expect(404);
}

async fn ids(s: &Site, path: &str) -> Vec<i64> {
    let url = format!("{API}/{path}&_fields=id");
    s.visit(&url)
        .await
        .expect(200)
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect()
}
#[tokio::test]
async fn taxonomy_groups_child_expansion_ordering_and_visibility_are_composable() {
    let php = include_str!("../wp-includes/rest-api/endpoints/class-wp-rest-posts-controller.php");
    for key in [
        "tax_relation",
        "include_children",
        "search_columns",
        "parent_exclude",
        "include_slugs",
    ] {
        assert!(php.contains(key));
    }
    let s = Site::new(true);
    let a = s.admin().await;
    let root = create(&s, &a, "categories", json!({"name":"Land"})).await;
    let child = create(
        &s,
        &a,
        "categories",
        json!({"name":"Hill","parent":root["id"]}),
    )
    .await;
    let tag = create(&s, &a, "tags", json!({"name":"Blue"})).await;
    assert_eq!(root["id"], 2);
    assert_eq!(child["id"], 3);
    assert_eq!(tag["id"], 4);
    for input in [
        json!({"title":"Vista","status":"publish","categories":[3],"content":"Wide"}),
        json!({"title":"Sky","status":"publish","categories":[2],"tags":[4],"content":"Vista"}),
        json!({"title":"Both","status":"publish","categories":[2,3],"excerpt":"Vista"}),
        json!({"title":"Water","status":"publish","tags":[4]}),
        json!({"title":"Hidden","status":"draft","tags":[4],"categories":[2,3]}),
    ] {
        create(&s, &a, "posts", input).await;
    }
    assert_eq!(ids(&s, "posts?categories=2&tags=4").await, [2]);
    for operator in ["OR", "IN"] {
        let q = format!(
            "posts?categories[terms][]=2&categories[terms][]=3&categories[operator]={operator}&orderby=id&order=asc"
        );
        assert_eq!(ids(&s, &q).await, [1, 2, 3]);
    }
    let page=s.visit(&format!("{API}/posts?categories[terms]=2,3&categories[operator]=OR&per_page=1&orderby=id&order=asc")).await;
    let link = page.expect(200).headers["link"].to_str().unwrap();
    assert!(
        link.contains("categories%5Boperator%5D=OR")
            && link.contains("categories%5Bterms%5D=2%2C3")
    );
    assert_eq!(
        ids(
            &s,
            "posts?categories=2&tags=4&tax_relation=OR&orderby=id&order=asc"
        )
        .await,
        [2, 3, 4]
    );
    assert_eq!(
        ids(
            &s,
            "posts?categories[terms][]=2&categories[include_children]=true&orderby=id&order=asc"
        )
        .await,
        [1, 2, 3]
    );
    assert_eq!(
        ids(
            &s,
            "posts?categories[terms][0]=2&categories[terms][1]=3&categories[operator]=AND"
        )
        .await,
        [3]
    );
    assert_eq!(
        ids(
            &s,
            "posts?categories_exclude[terms]=2&categories_exclude[include_children]=true"
        )
        .await,
        [4]
    );
    assert_eq!(
        ids(&s, "posts?search=Vista&search_columns=post_excerpt").await,
        [3]
    );
    assert_eq!(ids(&s,"posts?search=Vista&search_columns[]=post_title&search_columns[]=post_content&orderby=relevance").await,[1,2]);
    assert_eq!(
        ids(&s, "posts?include=3,1,4,5&orderby=include").await,
        [3, 1, 4]
    );
    assert_eq!(
        ids(&s, "posts?slug=water,sky&orderby=include_slugs").await,
        [4, 2]
    );
    assert_eq!(
        ids(&s, "categories?include=3,2&orderby=include").await,
        [3, 2]
    );
    for query in [
        "search_columns=unknown",
        "orderby=include",
        "categories=2&categories[terms]=3",
        "tags[terms]=4&tags[include_children]=1",
        "tags[terms]=4&tags[include_children]=false",
        "categories[terms]=2&categories[operator]=XOR",
        "categories[terms]=2&categories[operator][]=AND",
        "categories_exclude[terms]=3&categories_exclude[operator]=OR",
        "categories[term]=2",
        "categories[terms]=2&categories[terms][bad]=3",
        "tax_relation=XOR",
    ] {
        s.visit(&format!("{API}/posts?{query}")).await.expect(400);
    }
    let links = s
        .visit(
            "/wp-json/wp/v2/posts?categories[terms][]=2&categories[include_children]=1&per_page=1",
        )
        .await;
    let next = links.expect(200).headers["link"].to_str().unwrap();
    assert!(next.contains("categories%5Bterms%5D%5B%5D=2"));
    assert!(next.contains("categories%5Binclude_children%5D=1"));
    let root = create(&s, &a, "pages", json!({"title":"Start","status":"publish"})).await;
    let child = create(
        &s,
        &a,
        "pages",
        json!({"title":"Inside","status":"publish","parent":root["id"]}),
    )
    .await;
    assert_eq!(
        ids(&s, "pages?parent=0").await,
        [root["id"].as_i64().unwrap()]
    );
    assert_eq!(
        ids(&s, "pages?parent_exclude=0").await,
        [child["id"].as_i64().unwrap()]
    );
    assert_eq!(
        ids(&s, &format!("pages?parent=0,{}", root["id"]))
            .await
            .len(),
        2
    );
}
