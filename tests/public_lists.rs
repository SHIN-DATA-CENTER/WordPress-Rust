mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{extensions, wxr};

async fn create(s: &Site, a: &Client, kind: &str, body: Value) -> i64 {
    s.api(a, "POST", kind, body).await.expect(201).json()["id"]
        .as_i64()
        .unwrap()
}
async fn render(s: &Site, a: &Client, kind: &str, attrs: Value) -> String {
    s.api(
        a,
        "POST",
        &format!("block-renderer/core/{kind}"),
        json!({"attributes":attrs}),
    )
    .await
    .expect(200)
    .json()["rendered"]
        .as_str()
        .unwrap()
        .to_owned()
}
async fn page(s: &Site, a: &Client, title: &str, parent: i64, order: i64) -> i64 {
    create(
        s,
        a,
        "pages",
        json!({"title":title,"parent":parent,"status":"publish","menu_order":order}),
    )
    .await
}

#[tokio::test]
async fn standalone_and_navigation_tree_keep_published_ancestry_order_and_selection() {
    let s = Site::new(true);
    let a = s.admin().await;
    let atlas = page(&s, &a, "Atlas", 0, 2).await;
    page(&s, &a, "Zulu", 0, 1).await;
    let map = page(&s, &a, "Map", atlas, 1).await;
    page(&s, &a, "Berlin", atlas, 2).await;
    page(&s, &a, "Antwerp", atlas, 2).await;
    page(&s, &a, "North", map, 1).await;
    let locked = create(
        &s,
        &a,
        "pages",
        json!({"title":"Locked parent","password":"sample-not-public","status":"publish"}),
    )
    .await;
    page(&s, &a, "Unlisted child", locked, 1).await;
    let all = render(&s, &a, "page-list", json!({})).await;
    for (first, next) in [
        ("Zulu", "Atlas"),
        ("Atlas", "Map"),
        ("Map", "North"),
        ("North", "Antwerp"),
        ("Antwerp", "Berlin"),
    ] {
        assert!(
            all.find(first).unwrap() < all.find(next).unwrap(),
            "{first} then {next}: {all}"
        );
    }
    assert!(
        all.contains("/atlas/map/north/")
            && !all.contains("Locked parent")
            && !all.contains("Unlisted child")
    );
    let branch = render(&s, &a, "page-list", json!({"parentPageID":atlas})).await;
    assert!(
        branch.contains("Map")
            && branch.contains("North")
            && !branch.contains("Atlas")
            && !branch.contains("Zulu")
    );
    for parent in [locked, -1, 123456] {
        assert!(
            render(&s, &a, "page-list", json!({"parentPageID":parent}))
                .await
                .is_empty()
        );
    }
    let body = format!(
        r#"<!-- wp:page-list /--><!-- wp:navigation --><!-- wp:page-list {{"parentPageID":{atlas}}} /--><!-- /wp:navigation -->"#
    );
    create(
        &s,
        &a,
        "pages",
        json!({"title":"Overview","status":"publish","content":body}),
    )
    .await;
    let html = s.visit("/overview/").await.expect(200).text();
    let active = html
        .split("<a ")
        .filter_map(|s| s.split_once('>'))
        .any(|(attrs, label)| {
            attrs.contains("aria-current=\"page\"") && label.starts_with("Overview</a>")
        });
    assert!(
        active,
        "Missing page-list current item: {}",
        html.split("wp-block-page-list")
            .nth(1)
            .unwrap_or("")
            .chars()
            .take(280)
            .collect::<String>()
    );
    assert!(
        html.contains("<details>") && html.contains("Submenu: Map"),
        "Missing accessible submenu"
    );
    assert_eq!(html.matches("/atlas/map/north/").count(), 2);
    s.api(
        &a,
        "POST",
        &format!("pages/{map}"),
        json!({"status":"draft"}),
    )
    .await
    .expect(200);
    let updated = render(&s, &a, "page-list", json!({})).await;
    assert!(!updated.contains("North") && !updated.contains("Map") && updated.contains("Antwerp"));
}

#[tokio::test]
async fn remapping_page_list_parents_keeps_the_selected_branch_and_does_not_fall_back_to_the_root()
{
    let s = Site::new(true);
    let a = s.admin().await;
    let parent = page(&s, &a, "Original", 0, 1).await;
    page(&s, &a, "Target", parent, 1).await;
    let content = format!(
        r#"<!-- wp:page-list {{"parentPageID":{parent}}} /--><!-- wp:page-list {{"parentPageID":"999999"}} /-->"#
    );
    create(
        &s,
        &a,
        "posts",
        json!({"status":"publish","title":"Index","content":content}),
    )
    .await;
    let export = wxr::export(&s.db(), BASE).unwrap();
    let dst = Site::new(true);
    let user = dst.admin().await;
    let occupied = page(&dst, &user, "Local", 0, 1).await;
    assert_eq!(occupied, parent);
    page(&dst, &user, "Unrelated", occupied, 1).await;
    wxr::import(&dst.db(), "http://localhost:8838", &export, None, false).unwrap();
    let raw: String = dst
        .db()
        .query_row(
            "SELECT post_content FROM wp_posts WHERE post_title='Index'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(raw.contains(r#""parentPageID":"-1""#), "{raw}");
    let html = dst.visit("/index/").await.expect(200).text();
    assert!(html.contains("/original/target/") && !html.contains("Unrelated"));
    assert_eq!(html.matches("wp-block-page-list\"").count(), 1);
}

#[tokio::test]
async fn categories_share_public_paths_and_support_hierarchy_and_selector_labels() {
    let s = Site::new(true);
    let a = s.admin().await;
    let region = create(&s, &a, "categories", json!({"name":"Region"})).await;
    let city = create(&s, &a, "categories", json!({"name":"City","parent":region})).await;
    create(
        &s,
        &a,
        "categories",
        json!({"name":"Unused","parent":region}),
    )
    .await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"One Trip","status":"publish","categories":[city]}),
    )
    .await;
    create(
        &s,
        &a,
        "posts",
        json!({"title":"Not Live","status":"draft","categories":[city]}),
    )
    .await;
    let tree = render(
        &s,
        &a,
        "categories",
        json!({"showHierarchy":true,"showPostCounts":true}),
    )
    .await;
    assert!(
        tree.contains("Region</a> (0)<ul class=\"children\">")
            && tree.contains("/category/region/city/")
            && tree.contains("City</a> (1)")
            && !tree.contains("Unused"),
        "{tree}"
    );
    let top = render(&s, &a, "categories", json!({"showOnlyTopLevel":true})).await;
    assert!(top.contains("Region") && !top.contains("City") && !top.contains("Unused"));
    let attrs = json!({"displayAsDropdown":true,"showHierarchy":true,"showEmpty":true,"label":"Pick & choose","showLabel":false});
    let form = render(&s, &a, "categories", attrs).await;
    for needle in [
        "name=\"category_name\"",
        "wpr-screen-reader",
        "Pick &amp; choose",
        "value=\"city\">— City",
        "— Unused",
        "type=\"submit\"",
    ] {
        assert!(form.contains(needle), "{needle}: {form}");
    }
    assert!(!form.contains("onchange="));
    let page = s.visit("/?category_name=city").await.expect(200).text();
    assert!(page.contains("One Trip") && !page.contains("Not Live"));
    assert!(
        render(&s, &a, "categories", json!({"taxonomy":"not_registered"}))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn custom_taxonomy_options_are_registry_bound_and_feedable() {
    let s = Site::new(true);
    let a = s.admin().await;
    extensions::install(&s.db(), include_bytes!("../docs/examples/library.json")).unwrap();
    extensions::command(&s.db(), &["activate".into(), "library".into()]).unwrap();
    let root = create(&s, &a, "genre", json!({"name":"Fantasy"})).await;
    let sub = create(&s, &a, "genre", json!({"name":"Epic","parent":root})).await;
    create(
        &s,
        &a,
        "book",
        json!({"status":"publish","title":"Epic Tale","genre":[sub]}),
    )
    .await;
    let dropdown = render(
        &s,
        &a,
        "categories",
        json!({"taxonomy":"genre","displayAsDropdown":true,"showHierarchy":true}),
    )
    .await;
    assert!(
        dropdown.contains("name=\"taxonomy\" value=\"genre\"")
            && dropdown.contains("name=\"term\"")
            && dropdown.contains("value=\"epic\"")
    );
    for path in [
        "/?taxonomy=genre&term=epic",
        "/?taxonomy=genre&term=fantasy",
        "/?taxonomy=genre&term=epic&feed=rss2",
        "/genre/fantasy/epic/",
    ] {
        assert!(
            s.visit(path).await.expect(200).text().contains("Epic Tale"),
            "{path}"
        );
    }
    for path in [
        "/?taxonomy=genre",
        "/?term=epic",
        "/?taxonomy=unknown&term=epic",
        "/?taxonomy=genre&term=epic&tag=epic",
    ] {
        assert_eq!(s.visit(path).await.status, 404, "{path}");
    }
    extensions::command(&s.db(), &["deactivate".into(), "library".into()]).unwrap();
    assert_eq!(s.visit("/?taxonomy=genre&term=epic").await.status, 404);
}

#[tokio::test]
async fn tag_cloud_selects_by_popularity_then_displays_alphabetically_with_self_hosted_weights() {
    let s = Site::new(true);
    let a = s.admin().await;
    let first = create(&s, &a, "tags", json!({"name":"Apple"})).await;
    let last = create(&s, &a, "tags", json!({"name":"Zebra"})).await;
    create(&s, &a, "tags", json!({"name":"Empty"})).await;
    create(
        &s,
        &a,
        "posts",
        json!({"status":"publish","title":"First","tags":[first,last]}),
    )
    .await;
    create(
        &s,
        &a,
        "posts",
        json!({"status":"publish","title":"Second","tags":[last]}),
    )
    .await;
    let top = render(&s, &a, "tag-cloud", json!({"numberOfTags":1})).await;
    assert!(top.contains("Zebra") && !top.contains("Apple"));
    let cloud = render(
        &s,
        &a,
        "tag-cloud",
        json!({"showTagCounts":true,"smallestFontSize":"12pt","largestFontSize":"32px"}),
    )
    .await;
    assert!(cloud.find("Apple").unwrap() < cloud.find("Zebra").unwrap());
    for key in ["wpr-tag-12", "wpr-tag-24", "/tag/apple/", " (2)"] {
        assert!(cloud.contains(key), "{key}: {cloud}");
    }
    assert!(!cloud.contains("style=") && !cloud.contains("Empty"));
    let dropdown = render(
        &s,
        &a,
        "categories",
        json!({"taxonomy":"post_tag","displayAsDropdown":true}),
    )
    .await;
    assert!(dropdown.contains("name=\"tag\"") && dropdown.contains("value=\"apple\""));
}
