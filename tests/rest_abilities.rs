mod common;
use common::{BASE, Client, Reply, Site};
use serde_json::{Value, json};
use wordpress_rust::auth;

const ROOT: &str = "/wp-json/wp-abilities/v1";
const USER: &str = "abilities/core/get-user-info/run";
const SITE: &str = "abilities/core/get-site-info/run";
const SETTINGS: &str = "abilities/core/settings-get/run";

async fn call(s: &Site, a: &Client, method: &str, path: &str) -> Reply {
    s.request(a, method, &format!("{ROOT}/{path}"), &[], vec![])
        .await
}
async fn read(s: &Site, a: &Client, path: &str) -> Value {
    call(s, a, "GET", path).await.expect(200).json()
}
async fn member(s: &Site, admin: &Client) -> (Client, Value) {
    let password = auth::random();
    let user = s
        .api(
            admin,
            "POST",
            "users",
            json!({"username":"test-reader","slug":"reader","name":"Test Reader",
        "first_name":"Ada","last_name":"Reader","nickname":"Nickname","locale":"ja",
        "email":"private@example.test","password":password,"roles":["subscriber"]}),
        )
        .await
        .expect(201)
        .json();
    (s.login("test-reader", &password).await, user)
}

#[tokio::test]
async fn discovery_describes_only_native_reads_and_does_not_grant_execution() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let guest = Client::default();
    let ns = s
        .visit(&format!("{ROOT}?context=help"))
        .await
        .expect(200)
        .json();
    let routes = ns["routes"].as_object().unwrap();
    assert_eq!(routes.len(), 6);
    for (path, title) in [
        ("categories", "ability-category"),
        ("categories/user", "ability-category"),
        ("abilities", "ability"),
        ("abilities/core/get-site-info", "ability"),
        (SITE, "ability-execution"),
    ] {
        let options = call(&s, &guest, "OPTIONS", path).await;
        let entry = options.expect(200).json();
        assert!(options.headers.get("allow").is_none());
        assert_eq!(entry["methods"], json!(["GET"]));
        assert_eq!(entry["schema"]["title"], title);
        assert!(routes.values().any(|route| route == &entry));
        assert_eq!(
            call(&s, &admin, "OPTIONS", path).await.expect(200).headers["allow"],
            "GET"
        );
        call(&s, &guest, "GET", path).await.expect(401);
    }
    let metadata = read(&s, &admin, "abilities/core/get-site-info").await;
    assert_eq!(metadata["required_capabilities"], json!(["manage_options"]));
    assert_eq!(
        metadata["_links"]["wp:action-run"][0]["href"],
        format!("{BASE}{ROOT}/{SITE}")
    );
    assert_eq!(
        metadata["meta"]["annotations"],
        json!({"readonly":true,"destructive":false,"idempotent":true})
    );
    assert_eq!(
        metadata["output_schema"]["properties"]["admin_email"]["type"],
        "string"
    );
    assert_eq!(
        read(
            &s,
            &admin,
            "categories/user?context=embed&_fields=slug,label,meta,description"
        )
        .await,
        json!({"slug":"user","label":"User"})
    );
    assert_eq!(
        read(&s, &admin, "categories/content").await["_links"]["abilities"][0]["href"],
        format!("{BASE}{ROOT}/abilities?category=content")
    );
    let categories = read(&s, &admin, "categories?_fields=slug").await;
    assert_eq!(
        categories,
        json!([{"slug":"site"},{"slug":"user"},{"slug":"content"}])
    );
    assert_eq!(
        call(&s, &admin, "GET", "categories/missing")
            .await
            .expect(404)
            .json()["code"],
        "rest_ability_category_not_found"
    );
    for path in ["abilities/core/unregistered", "abilities/acme/add/run"] {
        assert_eq!(
            call(&s, &admin, "GET", path).await.expect(404).json()["code"],
            "rest_ability_not_found"
        );
    }
}

#[tokio::test]
async fn role_filter_is_not_authorization_and_user_projection_is_current_account_only() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let (reader, profile) = member(&s, &admin).await;
    let all = read(&s, &reader, "abilities").await;
    assert_eq!(all.as_array().unwrap().len(), 6);
    assert!(!all.to_string().contains("private@example.test"));
    let limited = read(
        &s,
        &reader,
        "abilities?has_required_capabilities=true&_fields=name,label,required_capabilities",
    )
    .await;
    assert_eq!(
        limited,
        json!([{"name":"core/get-user-info","label":"ユーザー情報の取得","required_capabilities":[]},
        {"name":"core/content-query","label":"コンテンツの検索","required_capabilities":[]},
        {"name":"core/users-query","label":"ユーザーの検索","required_capabilities":[]}])
    );
    for path in [SITE, SETTINGS] {
        let response = call(&s, &reader, "GET", path).await;
        assert_eq!(
            response.expect(403).json()["code"],
            "rest_ability_cannot_execute"
        );
        assert!(
            call(&s, &reader, "OPTIONS", path)
                .await
                .expect(200)
                .headers
                .get("allow")
                .is_none()
        );
    }
    let me = read(&s, &reader, USER).await;
    assert_eq!(me.as_object().unwrap().len(), 11);
    for (key, source) in [
        ("id", "id"),
        ("display_name", "name"),
        ("user_nicename", "slug"),
        ("user_login", "username"),
        ("roles", "roles"),
        ("locale", "locale"),
        ("first_name", "first_name"),
        ("last_name", "last_name"),
        ("nickname", "nickname"),
        ("description", "description"),
        ("user_url", "url"),
    ] {
        assert_eq!(me[key], profile[source], "{key}");
    }
    for key in [
        "email",
        "capabilities",
        "meta",
        "wpr_account_kind",
        "_links",
    ] {
        assert!(me.get(key).is_none());
    }
    assert_ne!(read(&s, &admin, USER).await["id"], me["id"]);
    let chosen = read(
        &s,
        &reader,
        &format!("{USER}?input%5Bfields%5D%5B%5D=id&input%5Bfields%5D%5B%5D=roles"),
    )
    .await;
    assert_eq!(chosen, json!({"id":profile["id"],"roles":["subscriber"]}));
    let alias=s.request(&reader,"GET",&format!("/?rest_route=/wp-abilities/v1/{USER}&input[fields][0]=id&input[fields][1]=roles&_fields=id"),&[],vec![]).await;
    assert_eq!(alias.expect(200).json(), json!({"id":profile["id"]}));
}

#[tokio::test]
async fn settings_get_only_returns_pinned_approved_groups_and_typed_values() {
    let s = Site::new(true);
    let admin = s.admin().await;
    let settings = s
        .api(&admin, "GET", "settings", Value::Null)
        .await
        .expect(200)
        .json();
    let site = read(&s, &admin, SITE).await;
    assert_eq!(site.as_object().unwrap().len(), 8);
    assert_eq!(site["url"], BASE);
    assert_eq!(site["wpurl"], BASE);
    assert_eq!(site["charset"], "UTF-8");
    assert_eq!(
        site["language"],
        settings["language"].as_str().unwrap().replace('_', "-")
    );
    assert_eq!(site["admin_email"], settings["email"]);
    assert_eq!(site["name"], settings["title"]);
    assert!(
        site["version"]
            .as_str()
            .unwrap()
            .starts_with("wordpress-rust ")
    );
    let all = read(&s, &admin, SETTINGS).await;
    let schema = read(&s, &admin, "abilities/core/settings-get").await;
    let props = &schema["output_schema"]["properties"];
    assert_eq!(all.as_object().unwrap().len(), 19);
    assert_eq!(props.as_object().unwrap().len(), 19);
    let mut covered = 0;
    for (group, keys) in [
        (
            "general",
            "title description url email timezone date_format time_format start_of_week language",
        ),
        (
            "writing",
            "use_smilies default_category default_post_format",
        ),
        (
            "reading",
            "posts_per_page show_on_front page_on_front page_for_posts page_for_privacy_policy",
        ),
        ("discussion", "default_ping_status default_comment_status"),
    ] {
        let data = read(&s, &admin, &format!("{SETTINGS}?input[group]={group}")).await;
        assert_eq!(
            data.as_object().unwrap().len(),
            keys.split_whitespace().count()
        );
        for key in keys.split_whitespace() {
            covered += 1;
            assert!(!data[key].is_null());
            assert_eq!(data[key], settings[key]);
            assert_eq!(data[key], all[key]);
            let kind = match &data[key] {
                Value::String(_) => "string",
                Value::Bool(_) => "boolean",
                Value::Number(n) if n.is_i64() => "integer",
                _ => panic!("{key}"),
            };
            assert_eq!(props[key]["type"], kind);
        }
    }
    assert_eq!(covered, 19);
    let intersect = read(
        &s,
        &admin,
        &format!(
            "{SETTINGS}?input[group]=reading&input[fields][]=email&input[fields][]=posts_per_page"
        ),
    )
    .await;
    assert_eq!(
        intersect,
        json!({"posts_per_page":settings["posts_per_page"]})
    );
    assert_eq!(
        read(
            &s,
            &admin,
            &format!("{SETTINGS}?input[group]=discussion&input[fields][]=title")
        )
        .await,
        json!({})
    );
}

#[tokio::test]
async fn catalog_links_preserve_filters_and_bad_inputs_never_expand_scope() {
    let s = Site::new(true);
    let a = s.admin().await;
    let path = "abilities?per_page=1&category=site&namespace=core&meta[annotations][readonly]=true&has_required_capabilities=true&_fields=name";
    let response = call(&s, &a, "GET", path).await;
    assert_eq!(
        response.expect(200).json(),
        json!([{"name":"core/get-site-info"}])
    );
    assert_eq!(response.headers["x-wp-total"], "3");
    assert_eq!(response.headers["x-wp-totalpages"], "3");
    let link = response.headers["link"].to_str().unwrap();
    for needle in [
        "category=site",
        "namespace=core",
        "meta%5Bannotations%5D%5Breadonly%5D=true",
        "has_required_capabilities=true",
        "page=2",
    ] {
        assert!(link.contains(needle), "{link}");
    }
    let next = link
        .split(['<', '>'])
        .nth(1)
        .unwrap()
        .strip_prefix(BASE)
        .unwrap();
    assert_eq!(
        s.request(&a, "GET", next, &[], vec![])
            .await
            .expect(200)
            .json(),
        json!([{"name":"core/settings-get"}])
    );
    let head = call(&s, &a, "HEAD", path).await;
    assert_eq!(head.expect(200).headers["x-wp-total"], "3");
    assert!(head.bytes.is_empty());
    for filter in [
        "namespace=custom",
        "category=missing",
        "meta[public]=false",
        "meta[annotations][destructive]=true",
    ] {
        assert_eq!(
            read(&s, &a, &format!("abilities?{filter}")).await,
            json!([])
        );
    }
    for path in [
        "abilities?per_page=0",
        "abilities?context=bad",
        "abilities?meta[unknown]=1",
        "abilities?has_required_capabilities=maybe",
        "abilities?category[]=site",
        "abilities?meta[annotations][readonly]=oops",
    ] {
        call(&s, &a, "GET", path).await.expect(400);
    }
    for (path, input) in [
        (USER, "input[id]=1"),
        (USER, "input[fields][]=email"),
        (USER, "input=opaque"),
        (USER, "input[fields]=id"),
        (USER, "input[fields][]=id&input[fields][]=id"),
        (SITE, "input[group]=general"),
        (SETTINGS, "input[group]=unknown"),
        (SETTINGS, "input[fields][]=version"),
        (SETTINGS, "input[fields][]=theme"),
    ] {
        call(&s, &a, "GET", &format!("{path}?{input}"))
            .await
            .expect(400);
    }
    let before = read(&s, &a, SETTINGS).await;
    for method in ["DELETE", "POST", "PUT", "PATCH"] {
        let result = call(&s, &a, method, SETTINGS).await;
        assert_eq!(
            result.expect(405).json()["code"],
            "rest_ability_invalid_method"
        );
    }
    assert_eq!(read(&s, &a, SETTINGS).await, before);
}

#[test]
fn definitions_are_present_in_upstream_sources_without_loading_php() {
    for (file, markers) in [
        (
            "abilities.php",
            &[
                "'core/get-site-info'",
                "'core/get-user-info'",
                "'manage_options'",
                "'user_nicename'",
            ][..],
        ),
        (
            "abilities/class-wp-abilities-settings.php",
            &[
                "'core/settings-get'",
                "'show_in_abilities'",
                "'manage_options'",
            ],
        ),
        (
            "rest-api/endpoints/class-wp-rest-abilities-v1-list-controller.php",
            &[
                "'wp-abilities/v1'",
                "'has_required_capabilities'",
                "'wp:action-run'",
            ],
        ),
        (
            "rest-api/endpoints/class-wp-rest-abilities-v1-run-controller.php",
            &[
                "'rest_ability_invalid_method'",
                "'rest_ability_cannot_execute'",
            ],
        ),
        (
            "rest-api/endpoints/class-wp-rest-abilities-v1-categories-controller.php",
            &["'rest_ability_category_not_found'", "'categories'"],
        ),
    ] {
        let source = std::fs::read_to_string(format!("wp-includes/{file}")).unwrap();
        for marker in markers {
            assert!(source.contains(marker), "{file} {marker}");
        }
    }
}
