//! No PHP runtime. Read only the literal capability assignments from the
//! pinned 7.2 role-population functions and compare supported role thresholds.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use wordpress_rust::auth;

const ROLES: [&str; 5] = [
    "subscriber",
    "contributor",
    "author",
    "editor",
    "administrator",
];
type Ledger = BTreeMap<&'static str, BTreeSet<&'static str>>;
fn upstream() -> Ledger {
    let mut table: Ledger = BTreeMap::new();
    let mut blocks = 0;
    for function in include_str!("../wp-admin/includes/schema.php")
        .split("function populate_roles_")
        .skip(1)
    {
        blocks += 1;
        let mut roles = Vec::new();
        for line in function.lines().take_while(|line| *line != "}") {
            let s = line.trim();
            if s.starts_with("$roles = array( ") || s.starts_with("$role = get_role( '") {
                roles = s.split('\'').skip(1).step_by(2).collect();
                assert!(!roles.is_empty() && roles.iter().all(|name| ROLES.contains(name)));
            }
            if let Some(name) = s
                .strip_prefix("$role->add_cap( '")
                .and_then(|v| v.split_once('\''))
                .map(|(key, _)| key)
            {
                assert!(!roles.is_empty());
                for role in &roles {
                    table.entry(role).or_default().insert(name);
                }
            }
        }
    }
    assert_eq!(blocks, 8);
    assert_eq!(table.len(), 5);
    table
}
async fn users(site: &Site) -> Vec<(i64, Client)> {
    let admin = site.admin().await;
    let mut actors = Vec::new();
    for role in &ROLES[..4] {
        let username = format!("role-{role}");
        let pass = auth::random();
        let u=site.api(&admin,"POST","users",json!({"username":username,"email":format!("{role}@example.test"),"password":pass,"roles":[role]})).await.expect(201).json();
        actors.push((
            u["id"].as_i64().unwrap(),
            site.login(&username, &pass).await,
        ));
    }
    actors.push((1, admin));
    actors
}
#[tokio::test]
async fn all_reported_capabilities_match_default_roles_and_collection_filters() {
    let s = Site::new(true);
    let actors = users(&s).await;
    let admin = &actors[4].1;
    let table = upstream();
    let schema = s
        .api(admin, "OPTIONS", "users", Value::Null)
        .await
        .expect(200)
        .json();
    let projected = schema["schema"]["properties"]["capabilities"]["properties"]
        .as_object()
        .unwrap();
    assert_eq!(projected.len(), 35);
    assert!(
        projected
            .values()
            .all(|item| item["type"] == "boolean" && item["readonly"] == true)
    );
    let filter = schema["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|ep| {
            ep.pointer("/args/capabilities/items/enum")
                .and_then(|v| v.as_array())
        })
        .unwrap();
    let labels = filter
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(labels, projected.keys().map(String::as_str).collect());
    for key in [
        "unfiltered_html",
        "edit_plugins",
        "update_core",
        "install_themes",
        "manage_network",
    ] {
        assert!(!labels.contains(key));
    }
    for ((id, actor), role) in actors.iter().zip(ROLES) {
        let actual = s
            .api(actor, "GET", "users/me?context=edit", Value::Null)
            .await
            .expect(200)
            .json();
        assert_eq!(actual["id"], *id);
        assert_eq!(actual["extra_capabilities"], json!({(role):true}));
        assert_eq!(
            actual["capabilities"].as_object().unwrap().len(),
            labels.len()
        );
        for key in &labels {
            assert!(
                table["administrator"].contains(key),
                "not in the pinned role sets: {key}"
            );
            assert_eq!(
                actual["capabilities"][*key],
                table[role].contains(key),
                "{role} / {key}"
            );
        }
        let public = s
            .api(actor, "GET", "users/me?context=view", Value::Null)
            .await
            .expect(200)
            .json();
        for key in ["capabilities", "extra_capabilities", "roles"] {
            assert!(public.get(key).is_none());
        }
    }
    for key in &labels {
        let names = s
            .api(
                admin,
                "GET",
                &format!("users?capabilities={key}&_fields=id"),
                Value::Null,
            )
            .await
            .expect(200)
            .json();
        let actual = names
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_i64().unwrap())
            .collect::<BTreeSet<_>>();
        let expected: BTreeSet<_> = actors
            .iter()
            .zip(ROLES)
            .filter(|(_, role)| table[role].contains(key))
            .map(|((id, _), _)| *id)
            .collect();
        assert_eq!(actual, expected, "filter / {key}");
    }
    s.api(
        &actors[3].1,
        "GET",
        "users?capabilities=publish_posts",
        Value::Null,
    )
    .await
    .expect(403);
    s.api(admin, "GET", "users?capabilities=update_core", Value::Null)
        .await
        .expect(400);
}

#[tokio::test]
async fn discovery_never_grants_writes_and_revocation_survives_a_restart() {
    let mut s = Site::new(true);
    let actors = users(&s).await;
    let admin = &actors[4].1;
    for (i, (_, actor)) in actors.iter().enumerate() {
        for (route, status, minimum) in [
            ("posts", "draft", 1),
            ("posts", "publish", 2),
            ("pages", "publish", 3),
        ] {
            let result = s
                .api(
                    actor,
                    "POST",
                    route,
                    json!({"title":format!("Own {route} {i} {status}"),"status":status}),
                )
                .await;
            if i < minimum {
                result.expect(403);
                continue;
            }
            let item = result.expect(201).json();
            let uri = format!("{route}/{}", item["id"]);
            s.api(actor, "POST", &uri, json!({"title":"Own content update"}))
                .await
                .expect(200);
            s.api(actor, "DELETE", &uri, Value::Null).await.expect(200);
        }
        s.api(
            actor,
            "POST",
            "categories",
            json!({"name":format!("Subject {i}")}),
        )
        .await
        .expect(if i >= 3 { 201 } else { 403 });
        s.api(actor, "GET", "settings", Value::Null)
            .await
            .expect(if i >= 4 { 200 } else { 403 });
        s.api(actor, "GET", "widgets", Value::Null)
            .await
            .expect(if i >= 4 { 200 } else { 403 });
    }
    let author = &actors[2].1;
    let (id, editor) = &actors[3];
    let create = s
        .api(
            admin,
            "POST",
            "posts",
            json!({"title":"Private working item","status":"private"}),
        )
        .await
        .expect(201)
        .json();
    let path = format!("posts/{}", create["id"]);
    s.api(author, "POST", &path, json!({"title":"Unexpected edit"}))
        .await
        .expect(403);
    s.api(author, "DELETE", &path, Value::Null)
        .await
        .expect(403);
    s.api(editor, "GET", &format!("{path}?context=edit"), Value::Null)
        .await
        .expect(200);
    s.api(editor, "POST", &path, json!({"title":"Reviewed item"}))
        .await
        .expect(200);
    let update = format!("users/{id}");
    s.api(
        admin,
        "POST",
        &update,
        json!({"roles":["subscriber"],"wpr_expected_role":"editor"}),
    )
    .await
    .expect(200);
    s.reset_server();
    s.api(editor, "GET", "users/me?context=edit", Value::Null)
        .await
        .expect(401);
    let current = s
        .api(admin, "GET", &format!("{update}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(current["capabilities"]["edit_others_posts"], false);
    assert_eq!(current["capabilities"]["read"], true);
    assert_eq!(
        s.api(admin, "GET", &format!("{path}?context=edit"), Value::Null)
            .await
            .expect(200)
            .json()["title"]["raw"],
        "Reviewed item"
    );
}
