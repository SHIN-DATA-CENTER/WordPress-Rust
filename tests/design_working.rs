//! Active site design and operator-private working copies.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use wordpress_rust::auth;

const BASE: &str = "templates/paper//front-page";
const DRAFT: &str = "  <main>Visible only after review {{content}}</main>\n";
const OTHER: &str = "<main>Another layout {{content}}</main>";
const PART: &str = "template-parts/paper//header";

async fn user(site: &Site, admin: &Client, name: &str, role: &str) -> Client {
    let password = auth::random();
    site.api(
        admin,
        "POST",
        "users",
        json!({"username":name,"email":format!("{name}@example.test"),
        "password":password,"roles":[role]}),
    )
    .await
    .expect(201);
    site.login(name, &password).await
}

#[tokio::test]
async fn every_site_editor_resource_has_a_private_descriptor_and_exact_method_groups() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let editor = user(&site, &admin, "writer", "editor").await;
    let guest = Client::default();
    let index = site
        .request(&admin, "GET", "/wp-json/wp/v2?context=help", &[], vec![])
        .await
        .expect(200)
        .json();
    let routes = index["routes"].as_object().unwrap();
    let anonymous = site
        .visit("/wp-json/wp/v2?context=help")
        .await
        .expect(200)
        .json();
    let style = site
        .api(&admin, "GET", "global-styles/themes/paper", Value::Null)
        .await
        .expect(200)
        .json();
    let mut checks = 0;
    for ep in ["templates", "template-parts", "global-styles"] {
        let root = format!("/wp/v2/{ep}");
        assert!(
            anonymous["routes"]
                .as_object()
                .unwrap()
                .keys()
                .all(|k| !k.starts_with(&root))
        );
        let list = routes
            .iter()
            .filter(|(k, _)| k.starts_with(&root))
            .collect::<Vec<_>>();
        assert_eq!(list.len(), if ep == "global-styles" { 5 } else { 9 });
        for (pattern, descriptor) in list {
            let parent = if ep == "global-styles" {
                style["id"].to_string()
            } else if ep == "templates" {
                "paper//front-page".into()
            } else {
                "paper//header".into()
            };
            let path = pattern
                .strip_prefix("/wp/v2/")
                .unwrap()
                .replace("(?P<id>(?:[a-z0-9-]+//?)?[a-z0-9-]+)", &parent)
                .replace("(?P<parent>(?:[a-z0-9-]+//?)?[a-z0-9-]+)", &parent)
                .replace("(?P<stylesheet>[a-z0-9-]+)", "paper")
                .replace("(?P<parent>[0-9]+)", &parent)
                .replace(
                    "(?P<id>[0-9]+)",
                    if pattern.contains("/revisions") || pattern.contains("/autosaves") {
                        "1"
                    } else {
                        &parent
                    },
                );
            let response = site.api(&admin, "OPTIONS", &path, Value::Null).await;
            let data = response.expect(200).json();
            assert_eq!(&data, descriptor, "{path}");
            let methods = descriptor["methods"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m.as_str().unwrap())
                .collect::<Vec<_>>();
            assert!(!methods.is_empty());
            assert_eq!(response.headers["allow"], methods.join(", "));
            assert!(
                !descriptor["schema"]["properties"]
                    .as_object()
                    .unwrap()
                    .is_empty()
            );
            for (actor, status) in [(&guest, 401), (&editor, 403)] {
                site.api(actor, "OPTIONS", &path, Value::Null)
                    .await
                    .expect(status);
            }
            checks += 1;
        }
    }
    assert_eq!(checks, 23);
    for path in [
        "templates/paper//not-a-template",
        "template-parts/paper//index",
        "global-styles/not-a-number",
        "templates/paper//front-page/revisions/1/other",
        "templates/paper//front-page/autosaves/1/restore",
    ] {
        let reply = site.api(&admin, "OPTIONS", path, Value::Null).await;
        assert_eq!(reply.expect(200).json(), json!([]));
        assert!(!reply.headers.contains_key("allow"));
        site.api(&admin, "GET", path, Value::Null).await.expect(404);
    }
    site.api(
        &admin,
        "POST",
        "templates/lookup",
        json!({"content":"{{content}}"}),
    )
    .await
    .expect(404);
    site.api(
        &admin,
        "PATCH",
        "templates",
        json!({"slug":"index","content":"{{content}}"}),
    )
    .await
    .expect(404);
    let lookup = site
        .api(
            &admin,
            "GET",
            "templates/lookup?slug=front-page&_fields=id,version",
            Value::Null,
        )
        .await;
    assert_eq!(
        lookup.expect(200).json(),
        json!({"id":"paper//front-page","version":0})
    );
    assert_eq!(lookup.headers["allow"], "GET");
    let head = site.api(&admin, "HEAD", BASE, Value::Null).await;
    assert!(head.expect(200).bytes.is_empty());
    assert_eq!(head.headers["allow"], "GET, POST, PUT, PATCH, DELETE");
}

#[tokio::test]
async fn private_copies_survive_restart_but_never_publish_implicitly_or_leak_between_admins() {
    let mut site = Site::new(true);
    let admin = site.admin().await;
    let second = user(&site, &admin, "second", "administrator").await;
    let other = user(&site, &admin, "editor", "editor").await;
    let route = format!("{BASE}/autosaves");
    for (u, status) in [(&Client::default(), 401), (&other, 403)] {
        site.api(u, "GET", &route, Value::Null).await.expect(status);
        site.api(u, "POST", &route, json!({"content":DRAFT,"version":0}))
            .await
            .expect(status);
    }
    site.api(
        &admin,
        "POST",
        &route,
        json!({"content":"No content slot","version":0}),
    )
    .await
    .expect(400);
    site.api(&admin, "POST", &route, json!({"content":DRAFT,"version":1}))
        .await
        .expect(409);
    site.api(
        &admin,
        "POST",
        &route,
        json!({"content":DRAFT,"version":0,"wpr_theme_revision":"other"}),
    )
    .await
    .expect(409);
    let first = site
        .api(
            &admin,
            "POST",
            &route,
            json!({"content":{"raw":DRAFT},"version":0,"autosave_id":0}),
        )
        .await
        .expect(201)
        .json();
    let item = format!("{route}/{}", first["id"]);
    assert_eq!(first["parent"], "paper//front-page");
    assert_eq!(first["status"], "draft");
    assert_eq!(first["content"]["raw"], DRAFT);
    assert_eq!(first["wpr_stale"], false);
    assert_eq!(first["author"], 1);
    assert_eq!(
        site.api(&second, "GET", &route, Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    site.api(&second, "GET", &item, Value::Null)
        .await
        .expect(404);
    site.api(
        &second,
        "DELETE",
        &format!("{item}?force=true"),
        Value::Null,
    )
    .await
    .expect(404);
    let theirs = site
        .api(
            &second,
            "POST",
            &route,
            json!({"content":OTHER,"version":0}),
        )
        .await
        .expect(201)
        .json();
    assert_ne!(theirs["id"], first["id"]);
    site.reset_server();
    assert!(
        !site
            .visit("/")
            .await
            .expect(200)
            .text()
            .contains("Visible only after review")
    );
    let before = site
        .api(&admin, "GET", BASE, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(before["version"], 0);
    assert_ne!(before["content"]["raw"], DRAFT);
    assert_eq!(
        site.api(&admin, "GET", &item, Value::Null)
            .await
            .expect(200)
            .json(),
        first
    );
    let listing = site
        .api(
            &admin,
            "GET",
            &format!("{route}?_fields=id,version&per_page=1"),
            Value::Null,
        )
        .await;
    assert_eq!(
        listing.expect(200).json(),
        json!([{"id":first["id"],"version":0}])
    );
    assert_eq!(listing.headers["x-wp-total"], "1");
    site.api(
        &admin,
        "POST",
        &route,
        json!({"content":OTHER,"version":0,"autosave_id":0}),
    )
    .await
    .expect(409);
    site.api(
        &admin,
        "PUT",
        BASE,
        json!({"content":OTHER,"version":0,"autosave_id":0}),
    )
    .await
    .expect(409);
    let repeated = site
        .api(
            &admin,
            "POST",
            &route,
            json!({"content":DRAFT,"version":0,"autosave_id":first["id"]}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(repeated, first);
    // Even a valid copy ID cannot make a bad published edit consume the draft.
    site.api(
        &admin,
        "POST",
        BASE,
        json!({"content":"Not a layout","version":0,"autosave_id":first["id"]}),
    )
    .await
    .expect(400);
    assert_eq!(
        site.api(&admin, "GET", &item, Value::Null)
            .await
            .expect(200)
            .json(),
        first
    );
    let committed = site
        .api(
            &admin,
            "PATCH",
            BASE,
            json!({"content":DRAFT,"version":0,"autosave_id":first["id"]}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(committed["content"]["raw"], DRAFT);
    assert_eq!(committed["version"], 1);
    assert!(
        site.visit("/")
            .await
            .expect(200)
            .text()
            .contains("Visible only after review")
    );
    site.api(&admin, "GET", &item, Value::Null)
        .await
        .expect(404);
    let stale = site
        .api(&second, "GET", &route, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(stale[0]["wpr_stale"], true);
    let consent = json!({"version":1,"autosave_id":theirs["id"],"content":OTHER});
    for path in [BASE, &route] {
        site.api(&second, "POST", path, consent.clone())
            .await
            .expect(409);
    }
    let fresh = site
        .api(
            &second,
            "POST",
            &route,
            json!({"version":1,"autosave_id":theirs["id"],"content":OTHER,"wpr_rebase":true}),
        )
        .await
        .expect(201)
        .json();
    assert_ne!(fresh["id"], theirs["id"]);
    assert_eq!(fresh["wpr_stale"], false);
    let fresh_path = format!("{route}/{}", fresh["id"]);
    site.api(&second, "DELETE", &fresh_path, Value::Null)
        .await
        .expect(400);
    let deleted = site
        .api(
            &second,
            "DELETE",
            &format!("{fresh_path}?force=true"),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(deleted["previous"], fresh);
    assert!(
        site.visit("/")
            .await
            .expect(200)
            .text()
            .contains("Visible only after review")
    );
}

#[tokio::test]
async fn part_and_style_histories_are_addressable_and_template_deletion_only_removes_reviewed_history()
 {
    let site = Site::new(true);
    let admin = site.admin().await;
    let section = "<header>First {{siteTitle}}</header>";
    let copy = site
        .api(
            &admin,
            "POST",
            &format!("{PART}/autosaves"),
            json!({"content":section,"version":0}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(copy["type"], "wp_template_part");
    assert_eq!(
        site.api(&admin, "GET", &format!("{BASE}/autosaves"), Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    let saved = site
        .api(
            &admin,
            "POST",
            "template-parts",
            json!({"content":section,"version":0,"slug":"header","autosave_id":copy["id"]}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(saved["version"], 1);
    let next = "<header>Second {{siteTitle}}</header>";
    site.api(&admin, "POST", PART, json!({"content":next,"version":1}))
        .await
        .expect(200);
    let rev = format!("{PART}/revisions/1");
    let before = site
        .api(&admin, "GET", &rev, Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(before["content"]["raw"], section);
    site.api(&admin, "DELETE", &rev, Value::Null)
        .await
        .expect(400);
    site.api(&admin, "GET", &rev, Value::Null).await.expect(200);
    let deleted = site
        .api(&admin, "DELETE", &format!("{rev}?force=true"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(deleted["previous"], before);
    site.api(&admin, "GET", &rev, Value::Null).await.expect(404);
    site.api(
        &admin,
        "POST",
        &format!("{rev}/restore"),
        json!({"version":2}),
    )
    .await
    .expect(404);
    assert_eq!(
        site.api(&admin, "GET", PART, Value::Null)
            .await
            .expect(200)
            .json()["content"]["raw"],
        next
    );
    let style = site
        .api(&admin, "GET", "global-styles/themes/paper", Value::Null)
        .await
        .expect(200)
        .json();
    let path = format!("global-styles/{}", style["id"]);
    for (version, color) in [(0, "#442211"), (1, "#114422")] {
        site.api(
            &admin,
            "PATCH",
            &path,
            json!({"version":version,"styles":{"color":{"text":color}}}),
        )
        .await
        .expect(200);
    }
    let old = format!("{path}/revisions/1");
    let history = site.api(&admin, "GET", &old, Value::Null).await;
    let prior = history.expect(200).json();
    assert_eq!(prior["parent"], style["id"]);
    assert_eq!(prior["styles"]["color"]["text"], "#442211");
    assert_eq!(history.headers["allow"], "GET");
    assert_eq!(
        site.api(
            &admin,
            "GET",
            &format!("{old}?_fields=id,parent"),
            Value::Null
        )
        .await
        .expect(200)
        .json(),
        json!({"id":1,"parent":style["id"]})
    );
    site.api(&admin, "DELETE", &format!("{old}?force=true"), Value::Null)
        .await
        .expect(404);
    site.api(&admin, "GET", &format!("{path}/revisions/2"), Value::Null)
        .await
        .expect(404);
    site.api(
        &admin,
        "POST",
        &format!("{old}/restore"),
        json!({"version":2}),
    )
    .await
    .expect(200);
}

#[tokio::test]
async fn same_slug_package_updates_and_role_changes_never_autopublish_or_expose_private_source() {
    use wordpress_rust::themes::Package;
    let s = Site::new(true);
    let owner = s.admin().await;
    let pass = auth::random();
    let profile = s
        .api(
            &owner,
            "POST",
            "users",
            json!({"username":"coadmin","password":pass,
        "email":"coadmin@example.test","roles":["administrator"]}),
        )
        .await
        .expect(201)
        .json();
    let editor = s.login("coadmin", &pass).await;
    let install = |version: &str| {
        let mut doc: Value =
            serde_json::from_str(include_str!("../themes/dist/fieldnotes.wpr.json")).unwrap();
        doc["version"] = json!(version);
        Package::parse(&doc.to_string())
            .unwrap()
            .install(&s.db(), true)
            .unwrap()
    };
    let first = install("1.0");
    s.api(&owner, "POST", "settings", json!({"theme":"fieldnotes"}))
        .await
        .expect(200);
    let path = "templates/fieldnotes//front-page";
    let copies = format!("{path}/autosaves");
    let draft = s
        .api(
            &editor,
            "POST",
            &copies,
            json!({"content":DRAFT,"version":0,"wpr_theme_revision":first}),
        )
        .await
        .expect(201)
        .json();
    let second = install("1.1");
    assert_ne!(second, first);
    assert_eq!(
        s.api(&editor, "GET", &copies, Value::Null)
            .await
            .expect(200)
            .json()[0]["wpr_stale"],
        true
    );
    for route in [path, &copies] {
        s.api(
            &editor,
            "POST",
            route,
            json!({"version":0,"content":DRAFT,"wpr_theme_revision":first,
            "autosave_id":draft["id"],"wpr_rebase":true}),
        )
        .await
        .expect(409);
    }
    assert_eq!(
        s.api(&editor, "GET", path, Value::Null)
            .await
            .expect(200)
            .json()["wpr_theme_revision"],
        second
    );
    assert!(
        !s.visit("/")
            .await
            .expect(200)
            .text()
            .contains("Visible only after review")
    );
    s.api(
        &owner,
        "POST",
        &format!("users/{}", profile["id"]),
        json!({"roles":["editor"]}),
    )
    .await
    .expect(200);
    let old = s.api(&editor, "GET", &copies, Value::Null).await;
    assert!(matches!(old.status, 401 | 403));
    let downgraded = s.login("coadmin", &pass).await;
    s.api(&downgraded, "GET", &copies, Value::Null)
        .await
        .expect(403);
    s.api(
        &downgraded,
        "POST",
        path,
        json!({"content":DRAFT,"version":0}),
    )
    .await
    .expect(403);
    assert_eq!(
        s.api(&owner, "GET", &copies, Value::Null)
            .await
            .expect(200)
            .json(),
        json!([])
    );
    assert!(
        !s.visit("/")
            .await
            .expect(200)
            .text()
            .contains("Visible only after review")
    );
}
