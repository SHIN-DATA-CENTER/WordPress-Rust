mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};

async fn post(s: &Site, a: &Client, title: &str, date: &str) -> i64 {
    s.api(
        a,
        "POST",
        "posts",
        json!({"title":title,"content":"Archive item.","status":"publish","date":date}),
    )
    .await
    .expect(201)
    .json()["id"]
        .as_i64()
        .unwrap()
}

async fn block(s: &Site, a: &Client, attributes: Value) -> String {
    s.api(
        a,
        "POST",
        "block-renderer/core/archives",
        json!({"attributes":attributes}),
    )
    .await
    .expect(200)
    .json()["rendered"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn settings(s: &Site, a: &Client, value: Value) {
    s.api(a, "POST", "settings", value).await.expect(200);
}

#[tokio::test]
async fn period_keys_labels_and_aliases_use_the_site_date_not_utc() {
    let s = Site::new(true);
    let a = s.admin().await;
    settings(
        &s,
        &a,
        json!({"timezone":"Asia/Tokyo","language":"ja","date_format":"Y年n月j日"}),
    )
    .await;
    assert!(
        block(&s, &a, json!({"displayAsDropdown":true}))
            .await
            .is_empty()
    );
    post(&s, &a, "Last December", "2024-12-31T23:59:59").await;
    post(&s, &a, "First January", "2025-01-01T00:00:00").await;
    post(&s, &a, "Second January", "2025-01-02T10:00:00").await;
    let monthly = block(&s, &a, json!({"showPostCounts":true})).await;
    for pattern in ["/2025/01/", "2025年1月 (2)", "2024年12月 (1)"] {
        assert!(monthly.contains(pattern), "{pattern}: {monthly}");
    }
    let yearly = block(&s, &a, json!({"type":"yearly","showPostCounts":true})).await;
    assert!(yearly.contains("/2025/\"") && yearly.contains("2025年 (2)"));
    let dropdown = block(
        &s,
        &a,
        json!({"type":"daily","displayAsDropdown":true,"showLabel":false}),
    )
    .await;
    for pattern in [
        "wpr-screen-reader",
        "アーカイブ",
        "日を選択",
        "name=\"m\"",
        "value=\"20250101\">2025年1月1日",
        "<button",
        "method=\"get\"",
    ] {
        assert!(dropdown.contains(pattern), "{pattern}: {dropdown}");
    }
    assert!(!dropdown.contains(BASE));
    for path in [
        "/2025/01/01/",
        "/?m=20250101",
        "/?year=2025&monthnum=1&day=01",
        "/?feed=rss2&m=20250101",
        "/?year=2025&monthnum=1&day=1&feed=atom",
    ] {
        let out = s.visit(path).await.expect(200).text();
        assert!(
            out.contains("First January")
                && !out.contains("Last December")
                && !out.contains("Second January"),
            "{path}"
        );
    }
    for path in ["/?m=2025", "/?m=202501", "/?year=2025&monthnum=01"] {
        let out = s.visit(path).await.expect(200).text();
        assert!(
            out.contains("First January")
                && out.contains("Second January")
                && !out.contains("Last December"),
            "{path}"
        );
    }
    for path in [
        "/?m=20250229",
        "/?m=20251",
        "/?year=2025&day=1",
        "/?m=202500",
        "/?m=2025&w=54",
        "/?m=202501&w=1",
        "/?year=2023&m=2025",
        "/?m=2025&w=-1",
        "/?m=2025&cat=1",
        "/?wpr_week=202501&m=2025",
        "/?wpr_week=2025X0",
        "/?m=2025x1&feed=rss2",
        "/?m=%E5%B9%B4%2F",
    ] {
        assert_eq!(s.visit(path).await.status, 404, "{path}");
    }
}

#[tokio::test]
async fn weeks_follow_site_start_preserve_week_zero_and_roundtrip_paging_and_rss() {
    let s = Site::new(true);
    let a = s.admin().await;
    settings(&s,&a,json!({"timezone":"America/New_York","start_of_week":0,"posts_per_page":1,"date_format":"Y-m-d"})).await;
    post(&s, &a, "Old year", "2024-12-31T23:30:00").await;
    post(&s, &a, "New year", "2025-01-01T00:15:00").await;
    post(&s, &a, "Saturday", "2025-01-04T23:59:59").await;
    post(&s, &a, "Sunday", "2025-01-05T00:00:00").await;
    post(&s, &a, "Monday", "2025-01-06T00:00:00").await;
    let weekly = block(&s, &a, json!({"type":"weekly","showPostCounts":true})).await;
    for pattern in [
        "/?m=2025&amp;w=0",
        "2024-12-29 – 2025-01-04 (2)",
        "2025-01-05 – 2025-01-11 (2)",
    ] {
        assert!(weekly.contains(pattern), "{pattern}: {weekly}");
    }
    let page = s.visit("/?wpr_week=202500").await.expect(200).text();
    assert!(page.contains("Saturday") && !page.contains("Sunday") && !page.contains("New year"));
    assert!(page.contains("paged=2&amp;m=2025&amp;w=0"));
    let second = s.visit("/?paged=2&m=2025&w=0").await.expect(200).text();
    assert!(
        second.contains("New year") && !second.contains("Saturday") && !second.contains("Old year")
    );
    let feed = s.visit("/?m=2025&w=0&feed=rss2").await.expect(200).text();
    assert!(
        feed.contains("New year")
            && feed.contains("Saturday")
            && !feed.contains("Sunday")
            && !feed.contains("Old year")
    );
    assert!(feed.contains("m=2025&amp;w=0"));
    settings(&s, &a, json!({"start_of_week":1,"posts_per_page":10})).await;
    let first = s.visit("/?year=2025&w=1").await.expect(200).text();
    assert!(first.contains("Sunday") && first.contains("New year") && !first.contains("Monday"));
    let fields = block(&s, &a, json!({"type":"weekly","displayAsDropdown":true})).await;
    assert!(fields.contains("name=\"wpr_week\"") && fields.contains("value=\"202501\""));
    settings(&s, &a, json!({"start_of_week":2})).await;
    let tue = s.visit("/?m=2025&w=0").await.expect(200).text();
    assert!(tue.contains("Monday") && tue.contains("Saturday") && !tue.contains("New year"));
}

#[tokio::test]
async fn post_lists_have_distinct_order_and_forms_contain_no_unreviewed_fields_or_titles() {
    let s = Site::new(true);
    let a = s.admin().await;
    let old = post(&s, &a, "Apple & Juice", "2024-02-29T18:00:00").await;
    let new = post(&s, &a, "Zebra", "2025-03-01T18:00:00").await;
    for attrs in [
        json!({"status":"draft"}),
        json!({"status":"private"}),
        json!({"status":"publish","password":"sample-archive-lock"}),
    ] {
        let mut body = attrs;
        body["title"] = json!("Not in public selection");
        s.api(&a, "POST", "posts", body).await.expect(201);
    }
    let recent = block(&s, &a, json!({"type":"postbypost"})).await;
    assert!(recent.find("Zebra").unwrap() < recent.find("Apple &amp; Juice").unwrap());
    assert!(!recent.contains("Not in public selection"));
    let body = r#"<!-- wp:archives {"type":"alpha","displayAsDropdown":true} /--><!-- wp:archives {"type":"yearly","displayAsDropdown":true} /-->"#;
    let page = s
        .api(
            &a,
            "POST",
            "pages",
            json!({"title":"Browse","slug":"browse","content":body,"status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let html = s.visit("/browse/").await.expect(200).text();
    let rest = page["content"]["rendered"].as_str().unwrap();
    for source in [&html, rest] {
        assert!(!source.contains("Not in public selection"));
        assert_eq!(source.matches("wp-block-archives-dropdown").count(), 2);
        assert!(source.contains("name=\"p\""));
        assert!(source.find("Apple &amp; Juice").unwrap() < source.find("Zebra").unwrap());
        assert!(source.contains(&format!("value=\"{old}\">Apple &amp; Juice")));
        assert!(source.contains(&format!("value=\"{new}\">Zebra")));
        assert!(!source.contains("wpr-control-") && !source.contains("onchange="));
    }
    assert!(
        s.visit(&format!("/?p={old}"))
            .await
            .expect(200)
            .text()
            .contains("Apple &amp; Juice")
    );
}

#[tokio::test]
async fn date_aliases_use_civil_not_constant_length_days() {
    let s = Site::new(true);
    let a = s.admin().await;
    settings(&s, &a, json!({"timezone":"America/New_York"})).await;
    for (name, date) in [
        ("Early spring", "2025-03-09T00:00:00"),
        ("Late spring", "2025-03-09T23:59:59"),
        ("Next spring day", "2025-03-10T00:00:00"),
        ("Early autumn", "2025-11-02T00:00:00"),
        ("Late autumn", "2025-11-02T23:59:59"),
        ("Next autumn day", "2025-11-03T00:00:00"),
    ] {
        post(&s, &a, name, date).await;
    }
    for (key, season) in [("20250309", "spring"), ("20251102", "autumn")] {
        let page = s.visit(&format!("/?m={key}")).await.expect(200).text();
        for heading in ["Early", "Late"] {
            assert!(page.contains(&format!("{heading} {season}")));
        }
        assert!(!page.contains("Next "));
    }
}
