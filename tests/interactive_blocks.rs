mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{data::Data, db};
const JSON: &[(&str, &str)] = &[("content-type", "application/json")];

#[tokio::test]
async fn scoped_search_renders_in_previews_and_pages_without_loosening_html_rules() {
    let site = Site::new(true);
    let admin = site.admin().await;
    for block in ["search", "loginout"] {
        let desc = site
            .api(
                &admin,
                "GET",
                &format!("block-types/core/{block}"),
                Value::Null,
            )
            .await
            .expect(200)
            .json();
        assert_eq!(desc["is_dynamic"], true);
    }
    let attrs = json!({"showLabel":false,"label":"Notes & news","placeholder":"A \"word\"","buttonText":"Go","buttonUseIcon":true,"query":{"post_type":"page","paged":"4","other":"ignored"}});
    let preview = site
        .api(
            &admin,
            "POST",
            "block-renderer/core/search",
            json!({"attributes":attrs}),
        )
        .await
        .expect(200)
        .json();
    let form = preview["rendered"].as_str().unwrap();
    for expected in [
        "wp-block-search",
        "wpr-screen-reader",
        "Notes &amp; news",
        r#"type="search""#,
        r#"action="/" role="search""#,
        r#"name="post_type" value="page""#,
        r#"aria-label="Go""#,
    ] {
        assert!(form.contains(expected), "{expected}: {form}");
    }
    assert!(!form.contains("ignored") && !form.contains("paged"));
    let sample = format!(
        r#"<form><input type="text"><button>Raw form text</button></form><!-- wp:search {attrs} /-->"#
    );
    let saved = site
        .api(
            &admin,
            "POST",
            "pages",
            json!({"title":"Sky guide","status":"publish","content":sample}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(saved["content"]["raw"], sample);
    let page = site.visit("/sky-guide/").await.expect(200).text();
    assert!(page.contains(form));
    assert_eq!(page.matches("<form class=\"wp-block-search\"").count(), 2);
    assert!(!page.contains("wpr-search-") && !page.contains("type=\"text\""));
    site.api(
        &admin,
        "POST",
        "posts",
        json!({"title":"Sky archive","status":"publish"}),
    )
    .await
    .expect(201);
    let results = site
        .visit("/?s=Sky&post_type=page")
        .await
        .expect(200)
        .text();
    assert!(results.contains("Sky guide") && !results.contains("Sky archive"));
    assert!(
        site.visit("/?s=Sky")
            .await
            .expect(200)
            .text()
            .contains("Sky archive")
    );
    let compact=site.api(&admin,"GET","block-renderer/core/search?attributes%5BbuttonPosition%5D=no-button&attributes%5BshowLabel%5D=false",Value::Null).await.expect(200).json();
    let compact = compact["rendered"].as_str().unwrap();
    assert!(compact.contains("wpr-screen-reader") && !compact.contains("<button"));
}

#[tokio::test]
async fn account_block_only_links_to_dedicated_screens_and_returns_to_a_published_post() {
    let site = Site::new(true);
    let guest = Client::default();
    let admin = site.admin().await;
    let saved=site.api(&admin,"POST","posts",json!({"title":"Current issue","status":"publish","content":r#"<!-- wp:loginout {"redirectToCurrent":true,"displayLoginAsForm":true} /-->"#})).await.expect(201).json();
    let id = saved["id"].as_i64().unwrap();
    let direct = format!("/?p={id}");
    let login = format!("/wp-login.php?wpr_return={id}");
    let logged_out = site.visit(&direct).await.expect(200).text();
    assert!(logged_out.contains("wp-block-loginout logged-out") && logged_out.contains(&login));
    assert!(!logged_out.contains("type=\"password\""));
    let field = format!(r#"name="wpr_return" value="{id}""#);
    assert!(site.visit(&login).await.expect(200).text().contains(&field));
    let response = site
        .request(
            &guest,
            "POST",
            "/wp-login.php",
            JSON,
            json!({"log":"admin","pwd":site.password,"wpr_return":id})
                .to_string()
                .into_bytes(),
        )
        .await;
    assert_eq!(response.expect(303).headers["location"], direct.as_str());
    let signed = site
        .request(&admin, "GET", &direct, &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(
        signed.contains("wp-block-loginout logged-in")
            && signed.contains(&format!("action=logout&amp;wpr_return={id}"))
    );
    // The separate signed-in comment form requires a nonce; the account
    // block itself and its REST rendering may not expose it.
    let account = signed
        .split_once("wp-block-loginout logged-in")
        .unwrap()
        .1
        .split_once("</div>")
        .unwrap()
        .0;
    assert!(
        !account.contains(&admin.nonce)
            && !saved["content"]["rendered"]
                .as_str()
                .unwrap()
                .contains(&admin.nonce)
    );
    let confirm = site
        .request(
            &admin,
            "GET",
            &format!("/wp-login.php?action=logout&wpr_return={id}"),
            &[],
            vec![],
        )
        .await
        .expect(200)
        .text();
    assert!(confirm.contains("Confirm log out") && confirm.contains(&field));
    site.api(&admin, "GET", "users/me", Value::Null)
        .await
        .expect(200);
    let signed_out = site
        .request(
            &admin,
            "POST",
            "/wp-login.php?action=logout",
            JSON,
            json!({"wpr_return":id}).to_string().into_bytes(),
        )
        .await;
    assert_eq!(signed_out.expect(303).headers["location"], direct.as_str());
    site.api(&admin, "GET", "users/me", Value::Null)
        .await
        .expect(401);
}

#[tokio::test]
async fn account_destination_rechecks_status_and_ignores_unrelated_urls() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let saved = site
        .api(
            &admin,
            "POST",
            "pages",
            json!({"title":"Current page","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let id = saved["id"].as_i64().unwrap();
    let link = format!("/wp-login.php?wpr_return={id}");
    assert!(
        site.visit(&link)
            .await
            .expect(200)
            .text()
            .contains("name=\"wpr_return\"")
    );
    site.api(
        &admin,
        "POST",
        &format!("pages/{id}"),
        json!({"status":"draft","version":saved["version"]}),
    )
    .await
    .expect(200);
    assert!(
        !site
            .visit(&link)
            .await
            .expect(200)
            .text()
            .contains("name=\"wpr_return\"")
    );
    let result=site.request(&guest,"POST","/wp-login.php",JSON,json!({"log":"admin","pwd":site.password,"wpr_return":id,"redirect_to":"https://example.invalid/"}).to_string().into_bytes()).await;
    assert_eq!(result.expect(303).headers["location"], "/wp-admin/");
    let html = site
        .visit("/wp-login.php?wpr_return=abc")
        .await
        .expect(200)
        .text();
    assert!(!html.contains("wpr_return"));
}

#[tokio::test]
async fn child_site_scopes_search_language_and_login_to_its_own_origin_path() {
    let site = Site::new(true);
    let path = db::site_path(site.temp.path(), "studio").unwrap();
    let mut opts = Data::default();
    opts.set("title", "Studio");
    opts.set("user", "studio");
    opts.set("email", "studio@example.test");
    db::install(
        &path,
        &format!("{BASE}/sites/studio"),
        &opts,
        &site.password,
    )
    .unwrap();
    let db = db::open(&path, false).unwrap();
    db::set(&db, "WPLANG", "ja").unwrap();
    db.execute(
        "UPDATE wp_posts SET post_content=? WHERE post_type='post'",
        ["<!-- wp:search /--><!-- wp:loginout /-->"],
    )
    .unwrap();
    let body = site
        .visit("/sites/studio/hello-world/")
        .await
        .expect(200)
        .text();
    assert_eq!(
        body.matches("action=\"/sites/studio/\" role=\"search\"")
            .count(),
        2
    );
    assert!(
        body.contains("記事を検索")
            && body.contains("ログイン")
            && body.contains("href=\"/sites/studio/wp-login.php\"")
    );
}
#[tokio::test]
async fn template_loginout_is_an_account_link_not_an_inline_password_field() {
    let site = Site::new(false);
    let admin = site.admin().await;
    let part = "template-parts/paper//header";
    site.api(&admin,"POST",part,json!({"version":0,"content":"<header><!-- wp:site-title /--><!-- wp:loginout /--></header>"})).await.expect(200);
    let guest = site.visit("/").await.expect(200).text();
    assert!(
        guest.contains("wp-block-loginout logged-out")
            && guest.contains("href=\"/wp-login.php\"")
            && !guest.contains("type=\"password\"")
    );
    let signed = site
        .request(&admin, "GET", "/", &[], vec![])
        .await
        .expect(200)
        .text();
    assert!(signed.contains("wp-block-loginout logged-in") && !signed.contains(&admin.nonce));
    site.api(
        &admin,
        "POST",
        part,
        json!({"version":1,"content":r#"<!-- wp:loginout {"displayLoginAsForm":true} /-->"#}),
    )
    .await
    .expect(400);
}
