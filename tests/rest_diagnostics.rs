mod common;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::auth;

const CHECK: &str = "/wp-json/wp-site-health/v1/tests";
const ENV: &str = "/wp-json/wp-abilities/v1/abilities/core/get-environment-info";

async fn role(s: &Site, a: &Client) -> Client {
    let pass = auth::random();
    s.api(a,"POST","users",json!({"username":"test-editor","roles":["editor"],"email":"editor@example.test","password":pass})).await.expect(201);
    s.login("test-editor", &pass).await
}

#[tokio::test]
async fn native_diagnostic_ability_does_not_claim_a_php_runtime_or_read_arbitrary_values() {
    let s = Site::new(true);
    let a = s.admin().await;
    let editor = role(&s, &a).await;
    let exec = format!("{ENV}/run");
    let item = s
        .request(&editor, "GET", ENV, &[], vec![])
        .await
        .expect(200)
        .json();
    assert_eq!(
        item["required_capabilities"],
        json!(["view_site_health_checks"])
    );
    assert_eq!(
        item["output_schema"]["properties"]["php_version"]["enum"],
        json!([""])
    );
    let result = s
        .request(&a, "GET", &exec, &[], vec![])
        .await
        .expect(200)
        .json();
    assert_eq!(result.as_object().unwrap().len(), 4);
    assert!(
        ["local", "development", "staging", "production"]
            .contains(&result["environment"].as_str().unwrap())
    );
    assert_eq!(result["php_version"], "");
    assert_eq!(
        result["wp_version"],
        format!("wordpress-rust {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        result["db_server_info"],
        format!("SQLite {}", rusqlite::version())
    );
    let selected = s
        .request(
            &a,
            "GET",
            &format!("{exec}?input[fields][]=wp_version"),
            &[],
            vec![],
        )
        .await
        .expect(200)
        .json();
    assert_eq!(selected, json!({"wp_version":result["wp_version"]}));
    s.request(
        &a,
        "GET",
        &format!("{exec}?input[fields][]=database_path"),
        &[],
        vec![],
    )
    .await
    .expect(400);
    s.request(&editor, "GET", &exec, &[], vec![])
        .await
        .expect(403);
    s.visit(&exec).await.expect(401);
    let reference = std::fs::read_to_string("wp-includes/abilities.php").unwrap();
    for needle in [
        "'core/get-environment-info'",
        "'environment'",
        "'php_version'",
        "'db_server_info'",
        "'wp_version'",
        "'view_site_health_checks'",
    ] {
        assert!(reference.contains(needle));
    }
}

#[tokio::test]
async fn rest_health_has_only_local_checks_and_never_confuses_permission_with_discovery() {
    let s = Site::new(true);
    let a = s.admin().await;
    let editor = role(&s, &a).await;
    let namespace = s
        .visit("/wp-json/wp-site-health/v1?context=help")
        .await
        .expect(200)
        .json();
    assert_eq!(namespace["routes"].as_object().unwrap().len(), 3);
    let reference = std::fs::read_to_string(
        "wp-includes/rest-api/endpoints/class-wp-rest-site-health-controller.php",
    )
    .unwrap();
    for name in ["https-status", "authorization-header"] {
        assert!(reference.contains(&format!("'{name}'")));
        let path = format!("{CHECK}/{name}");
        let guest = Client::default();
        let options = s.request(&guest, "OPTIONS", &path, &[], vec![]).await;
        let data = options.expect(200).json();
        assert!(options.headers.get("allow").is_none());
        assert_eq!(
            data,
            namespace["routes"][path.strip_prefix("/wp-json").unwrap()]
        );
        assert_eq!(data["schema"]["title"], "wp-site-health-test");
        assert_eq!(data["methods"], json!(["GET"]));
        s.visit(&path).await.expect(401);
        s.request(&editor, "GET", &path, &[], vec![])
            .await
            .expect(403);
        let head = s.request(&a, "HEAD", &path, &[], vec![]).await;
        assert_eq!(head.expect(200).headers["allow"], "GET");
        assert!(head.bytes.is_empty());
        let result = s
            .request(&a, "GET", &path, &[], vec![])
            .await
            .expect(200)
            .json();
        assert_eq!(result["test"], name.replace('-', "_"));
        assert_eq!(result["status"], "recommended");
        assert_eq!(result["badge"], json!({"label":"Security","color":"blue"}));
        assert!(result["description"].as_str().unwrap().starts_with("<p>"));
        assert_eq!(result["actions"], "");
        assert_eq!(result.as_object().unwrap().len(), 6);
    }
    for missing in [
        "background-updates",
        "page-cache",
        "loopback-requests",
        "dotorg-communication",
    ] {
        s.request(&a, "GET", &format!("{CHECK}/{missing}"), &[], vec![])
            .await
            .expect(404);
    }
    s.db().execute("UPDATE wp_options SET option_value='https://mismatch.example.test' WHERE option_name='home'",[]).unwrap();
    let result = s
        .request(
            &a,
            "GET",
            &format!("{CHECK}/https-status?_fields=status,test"),
            &[],
            vec![],
        )
        .await
        .expect(200)
        .json();
    assert_eq!(result, json!({"status":"critical","test":"https_status"}));
}
#[tokio::test]
async fn subsite_admin_may_check_the_site_but_not_the_shared_environment() {
    use wordpress_rust::{data::Data, db};
    let s = Site::new(true);
    let mut input = Data::default();
    input.set("title", "Journal");
    input.set("user", "owner");
    input.set("email", "owner@example.test");
    let password = auth::random();
    db::install(
        &db::site_path(s.temp.path(), "journal").unwrap(),
        &format!("{}/sites/journal", common::BASE),
        &input,
        &password,
    )
    .unwrap();
    let response = s
        .request(
            &Client::default(),
            "POST",
            "/sites/journal/wp-login.php",
            &[("content-type", "application/json")],
            json!({"log":"owner","pwd":password})
                .to_string()
                .into_bytes(),
        )
        .await;
    let mut owner = Client {
        cookie: response.expect(303).headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned(),
        ..Default::default()
    };
    owner.nonce = s
        .request(
            &owner,
            "GET",
            "/sites/journal/wp-admin/admin-ajax.php?action=rest-nonce",
            &[],
            vec![],
        )
        .await
        .expect(200)
        .text();
    let path = format!("/sites/journal{ENV}/run");
    s.request(&owner, "GET", &path, &[], vec![])
        .await
        .expect(403);
    assert!(
        s.request(&owner, "OPTIONS", &path, &[], vec![])
            .await
            .expect(200)
            .headers
            .get("allow")
            .is_none()
    );
    let list=s.request(&owner,"GET","/sites/journal/wp-json/wp-abilities/v1/abilities?has_required_capabilities=true&category=site",&[],vec![]).await.expect(200).json();
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert!(!list.to_string().contains("get-environment-info"));
    s.request(
        &owner,
        "GET",
        &format!("/sites/journal{CHECK}/https-status"),
        &[],
        vec![],
    )
    .await
    .expect(200);
}

#[tokio::test]
async fn only_verified_application_authentication_proves_a_header_reached_the_server() {
    let s = Site::new(true);
    let a = s.admin().await;
    let keys = "users/me/application-passwords";
    let key = s
        .api(&a, "POST", keys, json!({"name":"Local diagnostic"}))
        .await
        .expect(201)
        .json();
    let secret = key["password"].as_str().unwrap();
    let client = Client {
        basic: format!("Basic {}", STANDARD.encode(format!("admin:{secret}"))),
        ..Default::default()
    };
    let path = format!("{CHECK}/authorization-header");
    let response = s.request(&client, "GET", &path, &[], vec![]).await;
    assert_eq!(response.expect(200).json()["status"], "good");
    assert!(!response.text().contains(secret));
    assert!(!response.text().contains(&client.basic));
    s.api(
        &a,
        "DELETE",
        &format!("{keys}/{}", key["uuid"].as_str().unwrap()),
        Value::Null,
    )
    .await
    .expect(200);
    s.request(&client, "GET", &path, &[], vec![])
        .await
        .expect(401);
    assert_eq!(
        s.request(&a, "GET", &path, &[], vec![])
            .await
            .expect(200)
            .json()["status"],
        "recommended"
    );
}
