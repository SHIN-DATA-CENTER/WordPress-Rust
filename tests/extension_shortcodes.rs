mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{extensions, wxr};

const LIBRARY: &[u8] = include_bytes!("../docs/examples/library.json");
async fn activate(s: &Site, admin: &Client, enabled: bool) {
    let status = if enabled { "active" } else { "inactive" };
    let plugin = s
        .api(admin, "POST", "plugins/library", json!({"status":status}))
        .await
        .expect(200)
        .json();
    assert_eq!(plugin["status"], status);
    assert_eq!(plugin["shortcodes"]["book_isbn"]["post_type"], "book");
}
async fn book(s: &Site, admin: &Client, title: &str, isbn: &str, body: &str) -> Value {
    s.api(
        admin,
        "POST",
        "book",
        json!({"title":title,"content":body,"status":"publish","meta":{"isbn":isbn}}),
    )
    .await
    .expect(201)
    .json()
}
#[tokio::test]
async fn manifest_tags_expand_public_text_once_and_keep_the_original_editor_source() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    extensions::install(&s.db(), LIBRARY).unwrap();
    let raw = r#"<p>[reading_source]</p><p>[[reading_source]]</p><code>[reading_source]</code><pre>[reading_source]</pre><a title="[reading_source]" href="/home">Note</a>"#;
    let item = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Read","content":raw,"meta":{},"status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let id = item["id"].as_i64().unwrap();
    let route = format!("posts/{id}");
    let inactive = s.visit("/read/").await.expect(200).text();
    assert!(inactive.contains("[reading_source]") && !inactive.contains("wpr-shortcode-"));
    activate(&s, &a, true).await;
    let missing = s.visit("/read/").await.expect(200).text();
    assert!(missing.contains("[reading_source]") && !missing.contains("wpr-shortcode-"));
    let edit = s
        .api(
            &a,
            "POST",
            &route,
            json!({"meta":{"source":"Tokyo <books> & [gallery] [reading_source]"}}),
        )
        .await
        .expect(200)
        .json();
    assert_eq!(edit["content"]["raw"], raw);
    s.reset_server();
    let public = s
        .api(&Client::default(), "GET", &route, Value::Null)
        .await
        .expect(200)
        .json();
    let body = public["content"]["rendered"].as_str().unwrap();
    assert_eq!(
        body.matches("wpr-shortcode-reading_source").count(),
        1,
        "{body}"
    );
    assert!(body.contains("Read · Tokyo &lt;books&gt; &amp; [gallery] [reading_source]"));
    assert!(
        body.contains("<code>[reading_source]</code>")
            && body.contains("<pre>[reading_source]</pre>")
    );
    assert!(body.contains("<p>[reading_source]</p>") && !body.contains("[[reading_source]]"));
    let locked = s
        .api(&a, "POST", &route, json!({"password":"private notes"}))
        .await
        .expect(200)
        .json();
    assert_eq!(locked["content"]["raw"], raw);
    let body = s
        .api(&Client::default(), "GET", &route, Value::Null)
        .await
        .expect(200)
        .text();
    assert!(!body.contains("Tokyo") && !body.contains("wpr-shortcode-"));
    s.api(&a, "POST", &route, json!({"password":""}))
        .await
        .expect(200);
    activate(&s, &a, false).await;
    assert!(
        !s.visit("/read/")
            .await
            .expect(200)
            .text()
            .contains("wpr-shortcode-")
    );
    let raw_after = s
        .api(&a, "GET", &format!("{route}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(raw_after["content"]["raw"], raw);
    activate(&s, &a, true).await;
    assert!(
        s.visit("/read/")
            .await
            .expect(200)
            .text()
            .contains("wpr-shortcode-reading_source")
    );
}
#[tokio::test]
async fn query_rows_and_wxr_reactivation_use_local_values_not_the_containing_article() {
    let s = Site::new(true);
    let a = s.admin().await;
    extensions::install(&s.db(), LIBRARY).unwrap();
    activate(&s, &a, true).await;
    let raw = r#"<!-- wp:shortcode -->[book_isbn LABEL='品番' /]<!-- /wp:shortcode --><p>[book_isbn]</p><p>[book_isbn no_such="value"]</p><p>[book_isbn label="A" label="B"]</p>"#;
    let row = book(&s, &a, "Tales", "0001", raw).await;
    assert_eq!(row["content"]["raw"], raw);
    let page = s.visit("/book/tales/").await.expect(200).text();
    assert_eq!(page.matches("wpr-shortcode-book_isbn").count(), 2);
    assert!(page.contains("品番: 0001") && page.contains("ISBN: 0001"));
    assert!(page.contains("[book_isbn no_such=") && page.contains("[book_isbn label="));
    book(&s, &a, "Prose", "0002", "[book_isbn]Words[/book_isbn]").await;
    let enclosed = s.visit("/book/prose/").await.expect(200).text();
    assert!(enclosed.contains("[book_isbn]Words[/book_isbn]"));
    let list = r#"<!-- wp:query {"query":{"postType":"book"}} --><!-- wp:post-template --><!-- wp:shortcode -->[book_isbn label=Entry]<!-- /wp:shortcode --><!-- /wp:post-template --><!-- /wp:query -->"#;
    s.api(
        &a,
        "POST",
        "posts",
        json!({"title":"Catalogue","content":list,"status":"publish"}),
    )
    .await
    .expect(201);
    let home = s.visit("/catalogue/").await.expect(200).text();
    assert!(
        home.contains("Entry: 0002") && home.contains("Entry: 0001"),
        "{home}"
    );
    let export = wxr::export(&s.db(), BASE).unwrap();
    let dest = Site::new(true);
    let other = dest.admin().await;
    extensions::install(&dest.db(), LIBRARY).unwrap();
    activate(&dest, &other, true).await;
    wxr::import(&dest.db(), "http://localhost:8838", &export, None, false).unwrap();
    let page = dest.visit("/book/tales/").await.expect(200).text();
    assert!(page.contains("品番: 0001") && page.contains("ISBN: 0001"));
    assert_eq!(
        dest.visit("/catalogue/")
            .await
            .expect(200)
            .text()
            .matches("wpr-shortcode-book_isbn")
            .count(),
        2
    );
}
#[test]
fn registrations_are_bounded_reserved_and_tied_to_their_own_public_schema() {
    let s = Site::new(true);
    for (tag, body) in [
        ("caption", json!({"post_type":"post","template":"Heading"})),
        ("bad-tag", json!({"post_type":"post","template":"Bad"})),
        (
            "markup",
            json!({"post_type":"post","template":"<em>Not text</em>"}),
        ),
        (
            "missing",
            json!({"post_type":"post","template":"{{attr:label}}"}),
        ),
        (
            "unshared",
            json!({"post_type":"book","template":"{{meta:review_score}}"}),
        ),
        (
            "expression",
            json!({"post_type":"post","template":"{{title+1}}"}),
        ),
        (
            "unbound",
            json!({"post_type":"book","template":"{{meta:source}}"}),
        ),
        (
            "callback",
            json!({"post_type":"post","template":"Hello","callback":"custom"}),
        ),
        (
            "deep",
            json!({"post_type":"post","template":"{{title}}".repeat(13)}),
        ),
    ] {
        let mut m: Value = serde_json::from_slice(LIBRARY).unwrap();
        m["shortcodes"][tag] = body;
        assert!(
            extensions::install(&s.db(), &serde_json::to_vec(&m).unwrap()).is_err(),
            "{tag}"
        );
    }
    extensions::install(&s.db(), LIBRARY).unwrap();
    let alias=br#"{"api_version":1,"id":"alias","name":"Other","version":"1","shortcodes":{"book_isbn":{"post_type":"post","template":"Other"}}}"#;
    assert!(extensions::install(&s.db(), alias).is_err());
    let foreign=br#"{"api_version":1,"id":"reader","name":"Reader","version":"1","shortcodes":{"reader":{"post_type":"post","template":"{{meta:source}}"}}}"#;
    assert!(extensions::install(&s.db(), foreign).is_err());
}
#[tokio::test]
async fn borrowed_metadata_with_multiple_values_or_excessive_expansions_stays_literal() {
    let s = Site::new(true);
    let a = s.admin().await;
    extensions::install(&s.db(), LIBRARY).unwrap();
    activate(&s, &a, true).await;
    let created = book(&s, &a, "Budget", "123", &"[book_isbn] ".repeat(67)).await;
    let id = created["id"].as_i64().unwrap();
    let body = created["content"]["rendered"].as_str().unwrap();
    assert_eq!(body.matches("wpr-shortcode-book_isbn").count(), 64);
    assert_eq!(body.matches("[book_isbn]").count(), 3);
    s.db()
        .execute(
            "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(?,'isbn','conflicting')",
            [id],
        )
        .unwrap();
    let body = s.visit("/book/budget/").await.expect(200).text();
    assert!(!body.contains("wpr-shortcode-") && !body.contains("conflicting"));
}
