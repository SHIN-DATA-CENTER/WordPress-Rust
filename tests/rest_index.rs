//! Read-only index contract against the pinned server and native handlers.
mod common;
use common::{BASE, Client, Site};
use serde_json::json;
use wordpress_rust::{auth, db};

#[tokio::test]
async fn root_and_namespace_self_descriptions_match_actual_options_and_project_links() {
    let s = Site::new(true);
    let guest = Client::default();
    let root = s.visit("/wp-json/?context=help").await.expect(200).json();
    let pinned = include_str!("../wp-includes/rest-api/class-wp-rest-server.php");
    let index = pinned
        .split_once("public function get_index(")
        .unwrap()
        .1
        .split_once("$response = new WP_REST_Response")
        .unwrap()
        .0;
    for field in [
        "name",
        "description",
        "url",
        "home",
        "gmt_offset",
        "timezone_string",
        "page_for_posts",
        "page_on_front",
        "show_on_front",
        "namespaces",
        "authentication",
        "routes",
    ] {
        assert!(
            index
                .lines()
                .any(|l| l.trim_start().starts_with(&format!("'{field}'"))),
            "{field}"
        );
        assert!(root.get(field).is_some(), "{field}");
    }
    assert_eq!(
        root["namespaces"],
        json!([
            "wp/v2",
            "oembed/1.0",
            "wp-block-editor/v1",
            "wp-abilities/v1",
            "wp-site-health/v1"
        ])
    );
    for ns in [
        "",
        "wp/v2",
        "oembed/1.0",
        "wp-block-editor/v1",
        "wp-abilities/v1",
        "wp-site-health/v1",
    ] {
        let url = format!("/wp-json/{ns}");
        let key = format!("/{ns}");
        let opts = s.request(&guest, "OPTIONS", &url, &[], vec![]).await;
        let descriptor = opts.expect(200).json();
        assert_eq!(descriptor, root["routes"][&key]);
        assert_eq!(descriptor["namespace"], ns);
        assert_eq!(descriptor["methods"], json!(["GET"]));
        assert_eq!(
            descriptor["endpoints"][0]["args"]["context"]["default"],
            "view"
        );
        assert_eq!(
            descriptor["_links"]["self"][0]["href"],
            format!("{BASE}{url}")
        );
        assert_eq!(opts.headers["allow"], "GET");
        let head = s.request(&guest, "HEAD", &url, &[], vec![]).await;
        assert_eq!(head.expect(200).headers["allow"], "GET");
        assert!(head.bytes.is_empty());
        if ns.is_empty() {
            continue;
        }
        assert_eq!(
            descriptor["endpoints"][0]["args"]["namespace"]["default"],
            ns
        );
        let alias = s
            .visit(&format!("/?rest_route=/{ns}&context=help"))
            .await
            .expect(200)
            .json();
        assert_eq!(alias["namespace"], ns);
        assert_eq!(alias["_links"]["up"][0]["href"], format!("{BASE}/wp-json/"));
        assert_eq!(alias["routes"][&key], descriptor);
        assert!(!alias["routes"].as_object().unwrap().contains_key("/"));
        for (route, entry) in alias["routes"].as_object().unwrap() {
            assert!(route == &key || route.starts_with(&format!("{key}/")));
            assert_eq!(entry, &root["routes"][route]);
        }
    }
    let partial = s
        .visit("/wp-json/?_fields=name,_links.help.href")
        .await
        .expect(200)
        .json();
    assert_eq!(
        partial,
        json!({"name":root["name"],"_links":{"help":[{"href":"https://developer.wordpress.org/rest-api/"}]}})
    );
    let opts = s
        .request(&guest, "OPTIONS", "/wp-json/?_fields=methods", &[], vec![])
        .await;
    assert_eq!(opts.expect(200).json(), json!({"methods":["GET"]}));
}

#[tokio::test]
async fn reading_assignment_ids_disappear_when_their_pages_are_no_longer_published() {
    let s = Site::new(true);
    let a = s.admin().await;
    let url = "/wp-json/?_fields=page_for_posts,page_on_front,show_on_front";
    assert_eq!(
        s.visit(url).await.expect(200).json(),
        json!({"page_for_posts":0,"page_on_front":0,"show_on_front":"posts"})
    );
    let home = s
        .api(
            &a,
            "POST",
            "pages",
            json!({"title":"Home","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let blog = s
        .api(
            &a,
            "POST",
            "pages",
            json!({"title":"Journal","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let selection =
        json!({"show_on_front":"page","page_on_front":home["id"],"page_for_posts":blog["id"]});
    s.api(&a, "POST", "settings", selection.clone())
        .await
        .expect(200);
    assert_eq!(s.visit(url).await.expect(200).json(), selection);
    let db = s.db();
    db.execute(
        "UPDATE wp_posts SET post_status='private' WHERE ID=?",
        [blog["id"].as_i64().unwrap()],
    )
    .unwrap();
    db::set(&db, "page_on_front", "999999").unwrap();
    let hidden = s.visit(url).await.expect(200).json();
    assert_eq!(
        hidden,
        json!({"show_on_front":"page","page_for_posts":0,"page_on_front":0})
    );
    assert_eq!(
        s.request(&a, "GET", url, &[], vec![])
            .await
            .expect(200)
            .json(),
        hidden
    );
}

#[tokio::test]
async fn active_theme_discovery_only_links_the_theme_the_current_role_can_read() {
    let s = Site::new(true);
    let a = s.admin().await;
    let mut callers = vec![(Client::default(), false)];
    for role in ["subscriber", "contributor", "author", "editor"] {
        let password = auth::random();
        let login = format!("theme-{role}");
        s.api(&a,"POST","users",json!({"username":login,"email":format!("{role}@example.test"),"roles":[role],"password":password})).await.expect(201);
        callers.push((s.login(&login, &password).await, role != "subscriber"));
    }
    callers.push((a, true));
    for (who, allowed) in callers {
        let result = s
            .request(
                &who,
                "GET",
                "/wp-json/?_fields=_links.wp:active-theme.href",
                &[],
                vec![],
            )
            .await;
        let value = result.expect(200).json();
        if !allowed {
            assert_eq!(value, json!({"_links":{}}));
            continue;
        }
        let url = value["_links"]["wp:active-theme"][0]["href"]
            .as_str()
            .unwrap();
        let item = s
            .request(&who, "GET", url.strip_prefix(BASE).unwrap(), &[], vec![])
            .await;
        assert_eq!(item.expect(200).json()["status"], "active");
    }
}

#[tokio::test]
async fn literal_v2_collection_reads_and_head_requests_match_by_caller() {
    let s = Site::new(true);
    let a = s.admin().await;
    let mut readers = vec![("anonymous", Client::default())];
    for role in ["subscriber", "contributor", "author", "editor"] {
        let password = auth::random();
        let login = format!("routes-{role}");
        s.api(&a,"POST","users",json!({"username":login,"email":format!("{role}@example.test"),"roles":[role],"password":password})).await.expect(201);
        readers.push((role, s.login(&login, &password).await));
    }
    readers.push(("administrator", a));
    let mut checked = json!({});
    for (rank, (label, who)) in readers.into_iter().enumerate() {
        let catalogue = s
            .request(&who, "GET", "/wp-json/wp/v2", &[], vec![])
            .await
            .expect(200)
            .json();
        let mut pass = 0;
        let mut blocked = vec![];
        for (route, desc) in catalogue["routes"].as_object().unwrap() {
            if route.contains("(?P") || !desc["methods"].as_array().unwrap().contains(&json!("GET"))
            {
                continue;
            }
            let mut url = format!("/wp-json{route}");
            if matches!(
                route.as_str(),
                "/wp/v2/view-config" | "/wp/v2/entity-fields" | "/wp/v2/entity-actions"
            ) {
                s.request(&who, "GET", &url, &[], vec![]).await.expect(400);
                url.push_str("?kind=postType&name=post");
            }
            if let Some(slug) = match route.as_str() {
                "/wp/v2/templates/lookup" => Some("index"),
                "/wp/v2/template-parts/lookup" => Some("header"),
                _ => None,
            } {
                s.request(&who, "GET", &url, &[], vec![]).await.expect(400);
                url.push_str("?slug=");
                url.push_str(slug);
            }
            let read = s.request(&who, "GET", &url, &[], vec![]).await;
            let head = s.request(&who, "HEAD", &url, &[], vec![]).await;
            assert_eq!(read.status, head.status, "{label} {url}");
            assert!(head.bytes.is_empty(), "{label} {url}");
            for header in [
                "allow",
                "x-wp-total",
                "x-wp-totalpages",
                "link",
                "content-type",
            ] {
                assert_eq!(
                    read.headers.get(header),
                    head.headers.get(header),
                    "{label} {url} {header}"
                );
            }
            let required = match route.as_str() {
                "/wp/v2/users/me" => 1,
                "/wp/v2/block-patterns/categories"
                | "/wp/v2/block-patterns/patterns"
                | "/wp/v2/icons"
                | "/wp/v2/icon-collections"
                | "/wp/v2/block-types"
                | "/wp/v2/menus"
                | "/wp/v2/view-config"
                | "/wp/v2/entity-fields"
                | "/wp/v2/entity-actions"
                | "/wp/v2/menu-items" => 2,
                "/wp/v2/blocks" | "/wp/v2/navigation" => 4,
                // This is the unfiltered theme list, not the active theme.
                "/wp/v2/settings"
                | "/wp/v2/themes"
                | "/wp/v2/menu-locations"
                | "/wp/v2/font-families"
                | "/wp/v2/font-collections" => 5,
                _ => 0,
            };
            let expected = if rank >= required {
                200
            } else if rank == 0 {
                401
            } else {
                403
            };
            assert_eq!(read.status, expected, "{label} {url}");
            match read.status {
                200 => {
                    let result = read.json();
                    assert!(result.is_array() || result.is_object(), "{label} {url}");
                    pass += 1;
                }
                401 | 403 => blocked.push(route),
                _ => panic!("{label}: {url} status {}: {}", read.status, read.text()),
            }
        }
        assert!(pass + blocked.len() >= if rank == 5 { 30 } else { 20 });
        checked[label] = json!({"success":pass,"auth_required_or_forbidden":blocked});
    }
    println!("{}", json!({"literal_read_head":checked}));
}
