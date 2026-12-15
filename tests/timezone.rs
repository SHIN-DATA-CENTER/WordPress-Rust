mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{
    clock::Zone,
    db,
    mysql::{self, Options},
    wxr,
};

#[tokio::test]
async fn local_midnight_controls_links_archives_blocks_comments_and_wxr() {
    let mut s = Site::new(true);
    let a = s.admin().await;
    let set=s.api(&a,"POST","settings",json!({"timezone":"Asia/Tokyo","language":"ja","date_format":"Y年n月j日","time_format":"H:i","permalink_structure":"/%year%/%monthnum%/%day%/%postname%/"})).await;
    assert_eq!(set.expect(200).json()["timezone"], "Asia/Tokyo");
    s.reset_server();
    let root = s.visit("/wp-json/").await.expect(200).json();
    assert_eq!(root["timezone_string"], "Asia/Tokyo");
    assert_eq!(root["gmt_offset"].as_f64(), Some(9.0));
    let edit = s
        .request(&a, "GET", "/wp-admin/post-new.php", &[], vec![])
        .await;
    assert!(
        edit.expect(200)
            .text()
            .contains("data-timezone=\"Asia/Tokyo\"")
    );
    let post=s.api(&a,"POST","posts",json!({"title":"At midnight","slug":"midnight","status":"publish","date":"2025-01-01T00:00:00",
        "content":"<!-- wp:post-date {\"format\":\"Y-m-d H:i P\"} /--><!-- wp:archives {\"showPostCounts\":true} /--><!-- wp:calendar {\"year\":2025,\"month\":1} /-->"})).await.expect(201).json();
    assert_eq!(post["date"], "2025-01-01T00:00:00");
    assert_eq!(post["date_gmt"], "2024-12-31T15:00:00");
    assert_eq!(post["link"], format!("{BASE}/2025/01/01/midnight/"));
    let comment = s
        .api(
            &a,
            "POST",
            "comments",
            json!({"post":1,"content":"Morning!","date":"2025-01-01T01:30:00"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(comment["date_gmt"], "2024-12-31T16:30:00");
    let page = s.visit("/2025/01/01/midnight/").await.expect(200).text();
    for item in [
        "wp-calendar-table",
        "2025年1月",
        "/2025/01/01/\"",
        ">月</th>",
        "2025年1月1日",
        "2025-01-01 00:00 +09:00",
        "2025年1月1日 01:30",
        "/2025/01/",
    ] {
        assert!(page.contains(item), "{item} absent");
    }
    for path in ["/2025/", "/2025/01/", "/2025/01/01/"] {
        assert!(
            s.visit(path)
                .await
                .expect(200)
                .text()
                .contains("At midnight")
        );
    }
    assert!(!s.visit("/2024/12/").await.text().contains("At midnight"));
    let guest = Client::default();
    let hits = s
        .api(
            &guest,
            "GET",
            "posts?before=2025-01-01T00:00:01",
            Value::Null,
        )
        .await;
    assert_eq!(hits.expect(200).json().as_array().unwrap().len(), 1);
    assert_eq!(
        s.api(
            &guest,
            "GET",
            "posts?after=2025-01-01T00:00:00",
            Value::Null
        )
        .await
        .expect(200)
        .json(),
        json!([])
    );
    assert_eq!(
        s.api(
            &guest,
            "GET",
            "comments?before=2025-01-01T01:29:59",
            Value::Null
        )
        .await
        .expect(200)
        .json(),
        json!([])
    );
    s.api(&a, "POST", "posts/1", json!({"title":"Midnight notes"}))
        .await
        .expect(200);
    let rev = s
        .api(&a, "GET", "posts/1/revisions", Value::Null)
        .await
        .expect(200)
        .json();
    assert_ne!(rev[0]["date"], rev[0]["date_gmt"]);
    let xml = wxr::export(&s.db(), BASE).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    for (key, val) in [
        ("post_date", "2025-01-01 00:00:00"),
        ("post_date_gmt", "2024-12-31 15:00:00"),
        ("comment_date", "2025-01-01 01:30:00"),
        ("comment_date_gmt", "2024-12-31 16:30:00"),
    ] {
        assert!(
            doc.descendants()
                .any(|e| e.is_element() && e.tag_name().name() == key && e.text() == Some(val)),
            "missing {key}"
        );
    }
    let restored = Site::new(true);
    wxr::import(&restored.db(), BASE, &xml, None, false).unwrap();
    assert_eq!(
        restored
            .api(&guest, "GET", "posts", Value::Null)
            .await
            .expect(200)
            .json()[0]["date"],
        "2024-12-31T15:00:00"
    );
}

#[tokio::test]
async fn scheduling_preserves_the_instant_and_rejects_ambiguous_input() {
    let s = Site::new(true);
    let a = s.admin().await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"timezone":"America/New_York"}),
    )
    .await
    .expect(200);
    for zone in ["UTC+xyz", "+14:30", "-90:00", "Bad/Zone"] {
        s.api(&a, "POST", "settings", json!({"timezone":zone}))
            .await
            .expect(400);
    }
    for date in ["2024-03-10T02:30:00", "2024-11-03T01:30:00"] {
        s.api(
            &a,
            "POST",
            "posts",
            json!({"title":"Check dates","date":date}),
        )
        .await
        .expect(400);
    }
    let first = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Before change","date":"2024-11-03T01:30:00-04:00"}),
        )
        .await
        .expect(201)
        .json();
    let second=s.api(&a,"POST","posts",json!({"title":"After change","date_gmt":"2024-11-03T06:30:00Z","date":"2024-11-03T01:30:00"})).await.expect(201).json();
    assert_eq!(first["date"], second["date"]);
    assert_eq!(first["date_gmt"], "2024-11-03T05:30:00");
    assert_eq!(second["date_gmt"], "2024-11-03T06:30:00");
    s.api(&a,"POST","posts",json!({"title":"Contradictory","date_gmt":"2024-11-03T06:30:00Z","date":"2024-11-03T09:30:00"})).await.expect(400);
    let future = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Scheduled","status":"publish","date":"2099-01-01T09:00:00"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(future["status"], "future");
    assert_eq!(future["date_gmt"], "2099-01-01T14:00:00");
    s.api(&a, "POST", "settings", json!({"timezone":"+05:45"}))
        .await
        .expect(200);
    let later = s
        .api(
            &a,
            "GET",
            &format!("posts/{}?context=edit", future["id"]),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(later["date"], "2099-01-01T19:45:00");
    assert_eq!(later["date_gmt"], future["date_gmt"]);
    assert_eq!(
        s.visit("/wp-json/").await.json()["gmt_offset"].as_f64(),
        Some(5.75)
    );
    assert_eq!(db::cron(&s.db()).unwrap(), 0);
}

#[tokio::test]
async fn sql_source_zone_applies_to_missing_gmt_without_overwriting_destination_settings() {
    let sql = r#"INSERT INTO wp_options(option_name,option_value) VALUES
        ('timezone_string','Asia/Tokyo'),('gmt_offset','9'),('date_format','Y/m/d'),('home','https://source.example');
        INSERT INTO wp_posts(ID,post_type,post_status,post_password,post_name,post_title,post_date,post_date_gmt,post_modified_gmt)
        VALUES (19,'post','publish','','dawn','Dawn','2024-03-02 06:45:00','0000-00-00 00:00:00','2024-03-01 22:00:00'),
        (20,'post','future','','unsure','No date','','','');"#;
    let s = Site::new(true);
    let report = mysql::import(&s.db(), BASE, sql, &Options::default()).unwrap();
    assert_eq!(report.content.local_dates_converted, 1);
    assert_eq!(report.content.scheduled_dates_quarantined, 1);
    assert_eq!(db::cron(&s.db()).unwrap(), 0);
    let posts = s.visit("/wp-json/wp/v2/posts").await.expect(200).json();
    assert_eq!(posts.as_array().unwrap().len(), 1);
    assert_eq!(posts[0]["date"], "2024-03-01T21:45:00");
    let migrated = Site::new(true);
    let opts = Options {
        settings: true,
        ..Default::default()
    };
    mysql::import(&migrated.db(), BASE, sql, &opts).unwrap();
    let posts = migrated
        .visit("/wp-json/wp/v2/posts")
        .await
        .expect(200)
        .json();
    assert_eq!(posts[0]["date"], "2024-03-02T06:45:00");
    assert_eq!(posts[0]["modified"], "2024-03-02T07:00:00");
    assert!(
        migrated
            .visit("/")
            .await
            .expect(200)
            .text()
            .contains("2024/03/02")
    );
    assert_eq!(Zone::from_options("", "-3.5").unwrap().name(), "-03:30");
}

#[test]
fn day_boundaries_are_not_fixed_durations() {
    use chrono::NaiveDate;
    let ny = Zone::parse("America/New_York").unwrap();
    let start = NaiveDate::from_ymd_opt(2024, 3, 10).unwrap();
    assert_eq!(ny.boundary(start, false).unwrap(), "2024-03-10T05:00:00Z");
    assert_eq!(
        ny.boundary(start.succ_opt().unwrap(), false).unwrap(),
        "2024-03-11T04:00:00Z"
    );
    let samoa = Zone::parse("Pacific/Apia").unwrap();
    let skipped = NaiveDate::from_ymd_opt(2011, 12, 30).unwrap();
    assert_eq!(
        samoa.boundary(skipped, false).unwrap(),
        samoa.boundary(skipped.succ_opt().unwrap(), false).unwrap()
    );
}
