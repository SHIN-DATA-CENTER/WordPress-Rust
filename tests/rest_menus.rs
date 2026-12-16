mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, wxr};

async fn create(s: &Site, a: &Client, route: &str, input: Value) -> i64 {
    s.api(a, "POST", route, input).await.expect(201).json()["id"]
        .as_i64()
        .unwrap()
}
async fn read(s: &Site, a: &Client, path: &str) -> Value {
    s.api(a, "GET", path, Value::Null).await.expect(200).json()
}
async fn classic(s: &Site, a: &Client) -> i64 {
    create(
        s,
        a,
        "menus",
        json!({"name":"Library","slug":"library","locations":["primary"]}),
    )
    .await
}
async fn link(s: &Site, a: &Client, id: i64, name: &str, parent: i64) -> i64 {
    create(
        s,
        a,
        "menu-items",
        json!({"menus":id,"title":name,"url":"/map/","parent":parent}),
    )
    .await
}
async fn header(s: &Site) -> String {
    s.visit("/")
        .await
        .expect(200)
        .text()
        .split_once("<header class=\"mast\">")
        .unwrap()
        .1
        .split_once("</header>")
        .unwrap()
        .0
        .to_owned()
}

#[tokio::test]
async fn managed_term_and_items_render_live_targets_and_persist_across_restart() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let id = classic(&s, &a).await;
    let page = create(
        &s,
        &a,
        "pages",
        json!({"title":"Region","status":"publish","slug":"west"}),
    )
    .await;
    let term = create(
        &s,
        &a,
        "categories",
        json!({"name":"Archive","slug":"books"}),
    )
    .await;
    let first = create(
        &s,
        &a,
        "menu-items",
        json!({"menus":id,"type":"post_type","object":"page","object_id":page}),
    )
    .await;
    let next=create(&s,&a,"menu-items",json!({"menus":id,"type":"taxonomy","object":"category","object_id":term,"parent":first,"menu_order":8})).await;
    let custom=create(&s,&a,"menu-items",json!({"menus":id,"title":{"raw":"A & <B>"},"url":"/search/?x=1&y=2","parent":first,"target":"_blank","menu_order":3})).await;
    let locations = read(&s, &a, "menu-locations").await;
    assert_eq!(locations["primary"]["menu"], id);
    assert_eq!(
        locations["primary"],
        read(&s, &a, "menu-locations/primary").await
    );
    let entries = read(
        &s,
        &a,
        &format!("menu-items?menus={id}&parent={first}&context=edit"),
    )
    .await;
    assert_eq!(entries[0]["id"], custom);
    assert_eq!(entries[0]["title"]["raw"], "A & <B>");
    assert_eq!(entries[1]["id"], next);
    assert_eq!(entries[1]["url"], format!("{BASE}/category/books/"));
    assert_eq!(
        read(&s, &a, "menus?slug=library&_fields=id,locations").await,
        json!([{"id":id,"locations":["primary"]}])
    );
    s.reset_server();
    let html = header(&s).await;
    for value in [
        "Submenu: Region",
        "/west/",
        "/category/books/",
        "A &amp; &lt;B&gt;",
        "/search/?x=1&amp;y=2",
        r#"target="_blank" rel="noopener noreferrer""#,
    ] {
        assert!(html.contains(value), "{value} in {html}");
    }
    s.api(
        &a,
        "POST",
        &format!("pages/{page}"),
        json!({"slug":"east","title":"New region"}),
    )
    .await
    .expect(200);
    let html = header(&s).await;
    assert!(html.contains("/east/") && !html.contains("/west/") && html.contains("New region"));
    s.api(
        &a,
        "POST",
        &format!("pages/{page}"),
        json!({"status":"private"}),
    )
    .await
    .expect(200);
    let hidden = header(&s).await;
    assert!(
        !hidden.contains("/east/")
            && !hidden.contains("New region")
            && !hidden.contains("/category/books/")
            && !hidden.contains("/search/")
    );
    let stale = read(&s, &a, &format!("menu-items/{first}?context=edit")).await;
    assert_eq!(stale["invalid"], true);
    assert_eq!(stale["url"], "");
    assert!(!stale.to_string().contains("New region"));
}

#[tokio::test]
async fn only_administers_authorized_menus_and_does_not_disclose_drafts_or_invalid_targets() {
    let s = Site::new(true);
    let a = s.admin().await;
    let guest = Client::default();
    let menu = classic(&s, &a).await;
    let id = link(&s, &a, menu, "Published", 0).await;
    let draft = create(
        &s,
        &a,
        "menu-items",
        json!({"menus":menu,"title":"Unpublished","url":"#draft","status":"draft"}),
    )
    .await;
    let password = auth::random();
    create(&s,&a,"users",json!({"username":"mei","password":password,"email":"mei@example.test","roles":["contributor"]})).await;
    let contributor = s.login("mei", &password).await;
    for endpoint in ["menus", "menu-items", "menu-locations"] {
        s.api(&guest, "GET", endpoint, Value::Null)
            .await
            .expect(401);
        s.api(
            &contributor,
            "GET",
            &format!("{endpoint}?context=edit"),
            Value::Null,
        )
        .await
        .expect(403);
    }
    let visible = read(&s, &contributor, "menu-items?_fields=id,title").await;
    assert_eq!(visible, json!([{"id":id,"title":{"rendered":"Published"}}]));
    s.api(&contributor, "GET", "menu-locations", Value::Null)
        .await
        .expect(403);
    s.api(&contributor, "GET", "menu-items?status=any", Value::Null)
        .await
        .expect(403);
    s.api(
        &contributor,
        "GET",
        &format!("menu-items/{draft}"),
        Value::Null,
    )
    .await
    .expect(404);
    s.api(&contributor, "POST", "menus", json!({"name":"No"}))
        .await
        .expect(403);
    let path = format!("menu-items/{id}");
    assert_eq!(
        s.api(&a, "OPTIONS", &path, Value::Null)
            .await
            .expect(200)
            .headers["allow"],
        "GET, POST, PUT, PATCH, DELETE"
    );
    assert_eq!(
        s.api(&contributor, "OPTIONS", &path, Value::Null)
            .await
            .expect(200)
            .headers["allow"],
        "GET"
    );
    assert!(
        s.api(&guest, "OPTIONS", &path, Value::Null)
            .await
            .expect(200)
            .headers
            .get("allow")
            .is_none()
    );
    assert!(
        s.api(
            &contributor,
            "OPTIONS",
            &format!("menu-items/{draft}"),
            Value::Null
        )
        .await
        .expect(200)
        .headers
        .get("allow")
        .is_none()
    );
    assert!(!header(&s).await.contains("Unpublished"));
    let listed = s
        .api(
            &a,
            "GET",
            "menu-items?status=any&page=2&per_page=1",
            Value::Null,
        )
        .await;
    assert_eq!(listed.expect(200).headers["x-wp-total"], "2");
    assert_eq!(listed.headers["x-wp-totalpages"], "2");
    assert_eq!(listed.json()[0]["id"], draft);
}

#[tokio::test]
async fn rejected_cross_links_stale_writes_and_unsupported_fields_roll_back_the_whole_change() {
    let s = Site::new(true);
    let a = s.admin().await;
    let menu = classic(&s, &a).await;
    let other = create(&s, &a, "menus", json!({"name":"Other"})).await;
    let first = link(&s, &a, menu, "Top", 0).await;
    let second = link(&s, &a, menu, "Sub", first).await;
    let foreign = link(&s, &a, other, "Outside", 0).await;
    let path = format!("menu-items/{first}");
    let original = read(&s, &a, &format!("{path}?context=edit")).await;
    let prior = read(&s, &a, &format!("menus/{menu}?context=edit")).await;
    for bad in [
        json!({"parent":second}),
        json!({"parent":foreign}),
        json!({"parent":first}),
        json!({"menus":other}),
        json!({"url":"//example.test/not-local"}),
        json!({"target":"parent"}),
        json!({"xfn":["unsupported"]}),
        json!({"type":"taxonomy","object_id":9999,"object":"category","url":""}),
    ] {
        s.api(&a, "PATCH", &path, bad).await.expect(400);
        assert_eq!(
            read(&s, &a, &format!("{path}?context=edit")).await,
            original
        );
    }
    s.api(&a, "POST", &path, json!({"status":"draft"}))
        .await
        .expect(409);
    s.api(
        &a,
        "POST",
        &format!("menus/{menu}"),
        json!({"locations":["unknown"],"name":"New"}),
    )
    .await
    .expect(400);
    s.api(
        &a,
        "POST",
        &format!("menus/{menu}"),
        json!({"auto_add":true}),
    )
    .await
    .expect(400);
    assert_eq!(
        read(&s, &a, &format!("menus/{menu}?context=edit")).await,
        prior
    );
    let rev = original["wpr_version"].as_i64().unwrap();
    s.api(
        &a,
        "PUT",
        &path,
        json!({"title":"Revised","wpr_version":rev}),
    )
    .await
    .expect(200);
    s.api(
        &a,
        "POST",
        &path,
        json!({"title":"Stale","wpr_version":rev}),
    )
    .await
    .expect(409);
    s.api(
        &a,
        "POST",
        &format!("menus/{menu}"),
        json!({"name":"Stale","wpr_version":prior["wpr_version"]}),
    )
    .await
    .expect(409);
    let html = header(&s).await;
    assert!(
        html.contains("Revised")
            && html.contains("Sub")
            && !html.contains("Outside")
            && !html.contains("Stale")
    );
}

#[tokio::test]
async fn menu_removal_is_explicit_leaf_first_and_detaches_the_location() {
    let s = Site::new(true);
    let a = s.admin().await;
    let menu = classic(&s, &a).await;
    let first = link(&s, &a, menu, "Top", 0).await;
    let second = link(&s, &a, menu, "Sub", first).await;
    for path in [format!("menus/{menu}"), format!("menu-items/{first}")] {
        s.api(&a, "DELETE", &path, Value::Null).await.expect(400);
        s.api(&a, "DELETE", &format!("{path}?force=true"), Value::Null)
            .await
            .expect(409);
    }
    for path in [
        format!("menu-items/{second}"),
        format!("menu-items/{first}"),
        format!("menus/{menu}"),
    ] {
        let deleted = s
            .api(&a, "DELETE", &format!("{path}?force=true"), Value::Null)
            .await;
        assert_eq!(deleted.expect(200).json()["deleted"], true);
        s.api(&a, "GET", &path, Value::Null).await.expect(404);
    }
    assert_eq!(read(&s, &a, "menu-locations/primary").await["menu"], 0);
    assert_eq!(read(&s, &a, "settings").await["classic_primary"], 0);
    assert!(!header(&s).await.contains("Top"));
}

#[tokio::test]
async fn block_and_classic_primary_assignments_are_exclusive_and_settings_reject_ambiguity() {
    let s = Site::new(true);
    let a = s.admin().await;
    let menu = classic(&s, &a).await;
    link(&s, &a, menu, "Classic entry", 0).await;
    let block=create(&s,&a,"navigation",json!({"title":"Blocks","status":"publish",
        "content":r#"<!-- wp:navigation-link {"kind":"custom","label":"Block entry","url":"/menu/"} /-->"#})).await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"primary_navigation":block,"classic_primary":menu}),
    )
    .await
    .expect(400);
    assert!(header(&s).await.contains("Classic entry"));
    s.api(&a, "POST", "settings", json!({"primary_navigation":block}))
        .await
        .expect(200);
    let html = header(&s).await;
    assert!(html.contains("Block entry") && !html.contains("Classic entry"));
    assert_eq!(read(&s, &a, "menu-locations/primary").await["menu"], 0);
    s.api(&a, "POST", "settings", json!({"classic_primary":menu}))
        .await
        .expect(200);
    assert_eq!(read(&s, &a, "settings").await["primary_navigation"], 0);
    let new = create(
        &s,
        &a,
        "menus",
        json!({"name":"Separate","locations":["primary"]}),
    )
    .await;
    assert_eq!(read(&s, &a, "menu-locations/primary").await["menu"], new);
    assert_eq!(
        read(&s, &a, &format!("menus/{menu}")).await["locations"],
        json!([])
    );
    s.api(&a, "POST", &format!("menus/{new}"), json!({"locations":[]}))
        .await
        .expect(200);
    assert_eq!(read(&s, &a, "menu-locations/primary").await["menu"], 0);
}

#[tokio::test]
async fn exported_classic_items_import_as_private_review_material_not_as_a_live_assignment() {
    let s = Site::new(true);
    let a = s.admin().await;
    let menu = classic(&s, &a).await;
    let first = link(&s, &a, menu, "Map point", 0).await;
    link(&s, &a, menu, "Station", first).await;
    let source = wxr::export(&s.db(), BASE).unwrap();
    assert!(source.contains("_menu_item_menu_item_parent") && source.contains("nav_menu_item"));
    assert!(!source.contains("_wpr_classic_"));
    let target = Site::new(true);
    let report = wxr::import(&target.db(), BASE, &source, None, false).unwrap();
    assert_eq!(report.classic_menus.created_private, 1);
    let owner = target.admin().await;
    assert_eq!(read(&target, &owner, "menus").await, json!([]));
    assert_eq!(
        read(&target, &owner, "menu-items?status=any").await,
        json!([])
    );
    assert_eq!(
        read(&target, &owner, "menu-locations/primary").await["menu"],
        0
    );
    assert!(!header(&target).await.contains("Map point"));
    let snapshots = read(&target, &owner, "navigation?status=private&context=edit").await;
    let doc = snapshots[0]["content"]["raw"].as_str().unwrap();
    assert!(
        doc.contains("navigation-submenu") && doc.contains("Map point") && doc.contains("Station")
    );
    target
        .api(
            &owner,
            "POST",
            "menus",
            json!({"name":"Another Library","slug":"library"}),
        )
        .await
        .expect(409);
    let fresh = create(
        &target,
        &owner,
        "menus",
        json!({"name":"New library","locations":["primary"]}),
    )
    .await;
    assert_ne!(fresh, menu);
    assert!(!header(&target).await.contains("Station"));
}

#[tokio::test]
async fn prior_native_names_are_not_shadowed_and_new_manifests_cannot_take_a_menu_route() {
    use wordpress_rust::{db, extensions};
    let s = Site::new(true);
    let a = s.admin().await;
    let manifest = json!({"api_version":1,"id":"legacy","name":"Legacy","version":"1.0.0","post_types":{"menus":"Local menu records"}});
    assert!(extensions::install(&s.db(), &serde_json::to_vec(&manifest).unwrap()).is_err());
    for active in [false, true] {
        db::set(
            &s.db(),
            "_wpr_plugins_v1",
            &json!([{"active":active,"manifest":manifest}]).to_string(),
        )
        .unwrap();
        let index = s
            .request(&a, "GET", "/wp-json/wp/v2?context=help", &[], vec![])
            .await
            .expect(200)
            .json();
        assert_eq!(index["routes"].get("/wp/v2/menus").is_some(), active);
        assert!(index["routes"].get("/wp/v2/menu-items").is_none());
        assert!(
            index["routes"]["/wp/v2/settings"]["schema"]["properties"]
                .get("classic_primary")
                .is_none()
        );
        assert!(
            read(&s, &a, "settings")
                .await
                .get("classic_primary")
                .is_none()
        );
        s.api(&a, "GET", "menu-locations", Value::Null)
            .await
            .expect(404);
    }
    let post = s
        .api(
            &a,
            "POST",
            "menus",
            json!({"title":"Legacy entry","status":"publish"}),
        )
        .await;
    assert_eq!(post.expect(201).json()["type"], "menus");
}
