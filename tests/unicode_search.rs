mod common;
use common::{Client, Site};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

fn enc(query: &str) -> String {
    utf8_percent_encode(query, NON_ALPHANUMERIC).to_string()
}

async fn create(site: &Site, a: &Client, path: &str, body: Value) -> i64 {
    site.api(a, "POST", path, body).await.expect(201).json()["id"]
        .as_i64()
        .unwrap()
}

async fn list(site: &Site, actor: &Client, path: &str, query: &str) -> Vec<i64> {
    let joiner = if path.contains('?') { '&' } else { '?' };
    let result = site
        .api(
            actor,
            "GET",
            &format!("{path}{joiner}search={}", enc(query)),
            Value::Null,
        )
        .await;
    let body = result.expect(200).json();
    let ids = body
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(result.headers["x-wp-total"], ids.len().to_string());
    ids
}

#[tokio::test]
async fn public_and_rest_match_width_katakana_and_accents_without_exposing_private_items() {
    let site = Site::new(true);
    let a = site.admin().await;
    let guest = Client::default();
    let first = create(
        &site,
        &a,
        "posts",
        json!({"title":"東京ｶﾞｲﾄﾞ ＣＡＦÉ","slug":"tokyo-guide","status":"publish"}),
    )
    .await;
    let second = create(
        &site,
        &a,
        "posts",
        json!({"title":"Other text","content":"ガイド café","status":"publish"}),
    )
    .await;
    for (title, state, password) in [
        ("Draft", "draft", ""),
        ("Protected", "publish", "local-test-only"),
        ("Private", "private", ""),
    ] {
        create(
            &site,
            &a,
            "posts",
            json!({"title":format!("{title} ガイド"),"status":state,"password":password}),
        )
        .await;
    }
    for needle in ["ガイド", "ｶﾞｲﾄﾞ", "CAFE\u{301}", "café"] {
        assert_eq!(
            list(&site, &guest, "posts?orderby=relevance", needle).await,
            [first, second]
        );
        assert_eq!(
            list(&site, &guest, "posts?search_columns=post_title", needle).await,
            [first]
        );
        assert_eq!(
            list(&site, &guest, "posts?search_columns=post_content", needle).await,
            [second]
        );
    }
    assert_eq!(list(&site, &guest, "search", "東京ガイド").await, [first]);
    assert!(list(&site, &guest, "posts", "cafe").await.is_empty());
    let html = site
        .visit(&format!("/?s={}", enc("東京ガイド")))
        .await
        .expect(200)
        .text();
    assert!(html.contains("東京ｶﾞｲﾄﾞ ＣＡＦÉ"), "{html}");
    assert!(html.contains("tokyo-guide"));
    let page = site
        .api(
            &guest,
            "GET",
            &format!(
                "posts?per_page=1&orderby=relevance&search={}",
                enc("ガイド")
            ),
            Value::Null,
        )
        .await;
    assert_eq!(
        page.expect(200).json()[0]["title"]["rendered"],
        "東京ｶﾞｲﾄﾞ ＣＡＦÉ"
    );
    assert_eq!(page.headers["x-wp-total"], "2");
    assert_eq!(page.headers["x-wp-totalpages"], "2");
    assert!(
        site.visit("/?name=tokyo-guide")
            .await
            .expect(200)
            .text()
            .contains("東京ｶﾞｲﾄﾞ ＣＡＦÉ")
    );
}

#[tokio::test]
async fn equality_filters_and_wildcards_do_not_become_search_operators() {
    let site = Site::new(true);
    let a = site.admin().await;
    let guest = Client::default();
    let page = create(
        &site,
        &a,
        "pages",
        json!({"title":"СТАТЬЯ　１００％＿","slug":"copy","status":"publish"}),
    )
    .await;
    create(
        &site,
        &a,
        "pages",
        json!({"title":"СТАТЬЯ 100kb","slug":"different","status":"publish"}),
    )
    .await;
    let exact = "pages?search_semantics=exact&search_columns=post_title";
    assert_eq!(
        list(&site, &guest, exact, r#""статья 100%_""#).await,
        [page]
    );
    for query in ["статья 100%_", "％＿", "%", "_"] {
        assert!(list(&site, &guest, exact, query).await.is_empty());
        assert_eq!(list(&site, &guest, "pages", query).await, [page]);
    }
    let result = site
        .api(
            &guest,
            "GET",
            &format!("pages?slug={}", enc("ｃｏｐｙ")),
            Value::Null,
        )
        .await;
    assert_eq!(result.expect(200).json(), json!([]));
    site.api(
        &guest,
        "GET",
        &format!("pages?search={}", enc(&"ａ".repeat(167))),
        Value::Null,
    )
    .await
    .expect(400);
}

#[tokio::test]
async fn term_comment_and_user_searches_use_literal_substrings_in_authorized_fields() {
    let site = Site::new(true);
    let a = site.admin().await;
    let guest = Client::default();
    let post = create(
        &site,
        &a,
        "posts",
        json!({"title":"Discussion","comment_status":"open","status":"publish"}),
    )
    .await;
    let c = create(
        &site,
        &a,
        "comments",
        json!({"post":post,"status":"approved","content":"ＣＡＦÉ ｶﾞｲﾄﾞ"}),
    )
    .await;
    create(
        &site,
        &a,
        "comments",
        json!({"post":post,"status":"hold","content":"café ガイド"}),
    )
    .await;
    let t = create(
        &site,
        &a,
        "categories",
        json!({"name":"ＣＡＦÉ ｶﾞｲﾄﾞ","slug":"notes"}),
    )
    .await;
    let u=create(&site,&a,"users",json!({"username":"writer","name":"ＣＡＦÉ ｶﾞｲﾄﾞ","email":"writer@example.test","password":wordpress_rust::auth::random(),"roles":["subscriber"]})).await;
    for (path, id, actor) in [
        ("categories", t, &guest),
        ("comments", c, &guest),
        ("users?search_columns=name", u, &a),
    ] {
        assert_eq!(list(&site, actor, path, "café ガイド").await, [id]);
        assert!(list(&site, actor, path, "ガイド café").await.is_empty());
    }
    assert_eq!(
        list(&site, &a, "users?search_columns=id", &u.to_string()).await,
        [u]
    );
    site.api(
        &guest,
        "GET",
        "users?search_columns=email&search=writer",
        Value::Null,
    )
    .await
    .expect(403);
}
