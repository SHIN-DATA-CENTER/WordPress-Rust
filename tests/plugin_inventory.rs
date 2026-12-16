mod common;
use common::{BASE, Site};
use serde_json::Value;
use std::{fs, process::Command};
use wordpress_rust::{mysql, wxr};

// Synthetic, local exports only. All source keys and values must stay out of diagnostics.
fn run(mode: &str, input: &str, args: &[&str], success: bool) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("must_not_exist");
    let file = dir.path().join("input");
    fs::write(&file, input).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
        .env("WP_DATA_DIR", &site)
        .env("WP_ORIGIN", "invalid-on-purpose")
        .args(["plugin-inventory", mode])
        .arg(&file)
        .args(args)
        .output()
        .unwrap();
    assert!(!site.exists());
    assert_eq!(fs::read_to_string(&file).unwrap(), input);
    for text in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(text).contains("canary"));
    }
    assert_eq!(
        output.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if !success {
        assert!(output.stdout.is_empty());
        return Value::Null;
    }
    assert!(output.stderr.is_empty());
    let out: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(out["format"], "wordpress-rust/plugin-inventory-v1");
    assert_eq!(out["source"], mode);
    assert_eq!(out["dry_run"], true);
    for name in ["postmeta", "commentmeta", "termmeta"] {
        let m = &out[name];
        let categories = [
            "filtered_keys",
            "acf_reference_rows",
            "acf_value_rows",
            "woo_like_rows",
            "yoast_like_rows",
            "known_core_rows",
            "unclassified_rows",
        ];
        assert_eq!(
            m["rows"],
            categories
                .iter()
                .map(|k| m[k].as_u64().unwrap())
                .sum::<u64>()
        );
        assert_eq!(
            m["acf_reference_rows"],
            m["acf_string_candidates"].as_u64().unwrap()
                + m["acf_references_needing_review"].as_u64().unwrap()
        );
    }
    out
}

#[test]
fn xml_namespaces_object_boundaries_and_ambiguous_pairs() {
    let mut xml = String::from(
        r#"<rss xmlns:w="http://wordpress.org/export/1.2/"><channel>
    <w:wxr_version>1.2</w:wxr_version>
    <w:category><w:termmeta><w:meta_key>canary</w:meta_key></w:termmeta></w:category>
    <item><w:post_type>page</w:post_type>
    <w:comment><w:commentmeta><w:meta_key>_wc_canary</w:meta_key></w:commentmeta></w:comment>"#,
    );
    let pair = |key: &str, value: &str| {
        format!(
            "<w:postmeta><w:meta_key>{key}</w:meta_key><w:meta_value><![CDATA[{value}]]></w:meta_value></w:postmeta>"
        )
    };
    for (k, v) in [
        ("_canary", "field_123"),
        ("canary", "0007"),
        ("list", "a:0:{}"),
        ("_list", "field_x"),
        ("_separate", "field_z"),
        ("_repeat", "field_3"),
        ("repeat", "1"),
        ("repeat", "2"),
        ("_edit_lock", "canary"),
        ("_wpr_reserved", "canary"),
        ("", "canary"),
        ("_thumbnail_id", "4"),
        ("_yoast_wpseo_title", "canary"),
        ("_duplicated", "field_a"),
        ("_duplicated", "field_b"),
        ("duplicated", "ok"),
        ("bad name", "x"),
        ("_bad name", "field_q"),
    ] {
        xml.push_str(&pair(k, v));
    }
    xml.push_str("</item><item><w:post_type>acf-field</w:post_type>");
    xml.push_str(&pair("separate", "canary"));
    xml.push_str("</item></channel></rss>");
    let out = run("wxr", &xml, &[], true);
    assert!(out["mysql"].is_null());
    assert_eq!(out["posts"], 2);
    assert_eq!(out["acf_definition_posts"], 1);
    assert_eq!(out["termmeta"]["unclassified_rows"], 1);
    assert_eq!(out["commentmeta"]["woo_like_rows"], 1);
    let m = &out["postmeta"];
    assert_eq!(m["acf_reference_rows"], 7);
    assert_eq!(m["acf_value_rows"], 6);
    assert_eq!(m["acf_string_candidates"], 1);
    assert_eq!(m["structured_looking_rows"], 1);
    assert_eq!(m["duplicate_extra_rows"], 2);
    assert_eq!(m["filtered_keys"], 3);
    assert_eq!(m["unclassified_rows"], 1);
    assert_eq!(m["yoast_like_rows"], 1);
    assert_eq!(m["known_core_rows"], 1);
}

#[test]
fn sql_counts_exclusions_and_never_projects_options_or_users() {
    let input = r#"
        INSERT INTO lab_posts (ID,post_status,post_type) VALUES (1,'publish','post'),
        (2,'publish','product'),(3,'publish','shop_order'),(4,'inherit','revision'),(5,'auto-draft','post');
        INSERT INTO lab_options (option_value,option_name) VALUES
        ('canary','woocommerce_canary'),('canary','unknown_canary'),('canary\0','home');
        INSERT INTO lab_users (id,user_login,user_pass) VALUES (1,'canary','canary');
        INSERT INTO lab_usermeta VALUES (1,1,'canary','canary');
        INSERT INTO lab_wc_orders VALUES (1,'canary'),(2,'canary');
        INSERT INTO lab_wc_orders_meta VALUES (1,'canary');
        INSERT INTO other_wc_orders VALUES (1,'canary');
        INSERT INTO lab_extra_canary VALUES (1,'canary');
        INSERT INTO lab_postmeta (post_id,meta_key,meta_value) VALUES
        (1,'canary','plain'),(1,'_canary','field_42'),(2,'_price','1.25'),(1,'_price','not-a-product'),
        (3,'_wc_canary','canary'),(4,'f','value'),(5,'_d','field_t'),(5,'d','canary'),(99,'other','orphan');
        INSERT INTO lab_termmeta VALUES (1,9,'_acf','field_9'),(2,9,'acf','canary');
        INSERT INTO lab_commentmeta VALUES (1,1,'_yoast_wpseo_canary','canary');"#;
    let out = run("mysql", input, &["--prefix", "lab_"], true);
    let info = &out["mysql"];
    assert_eq!(out["woo_product_posts"], 1);
    assert_eq!(out["woo_order_posts"], 1);
    assert_eq!(info["excluded_options"], 2);
    assert_eq!(info["plugin_like_excluded_options"], 1);
    assert_eq!(info["ignored_inserts"], 5);
    assert_eq!(info["woo_hpos_inserts"], 2);
    assert_eq!(info["usermeta_inserts"], 1);
    assert_eq!(info["postmeta_without_importable_owner"], 4);
    assert_eq!(out["postmeta"]["woo_like_rows"], 2);
    assert_eq!(out["postmeta"]["acf_string_candidates"], 1);
    assert_eq!(out["postmeta"]["acf_references_needing_review"], 1);
    assert_eq!(out["termmeta"]["acf_references_needing_review"], 1);
    assert_eq!(out["commentmeta"]["yoast_like_rows"], 1);
    run("mysql", input, &[], false);
}
#[test]
fn unsupported_inputs_fail_without_echoing_source_data() {
    run("wxr", "<rss><channel>canary</channel></rss>", &[], false);
    run(
        "wxr",
        "<!DOCTYPE rss [<!ENTITY x 'canary'>]><rss/>",
        &[],
        false,
    );
    run(
        "mysql",
        "INSERT INTO wp_posts (id) VALUES (canary);",
        &[],
        false,
    );
    run("mysql", "", &["--settings"], false);
    run("wxr", "", &["--prefix", "canary"], false);
}

#[test]
fn sql_to_wxr_roundtrip_preserves_unregistered_data_without_enabling_it() {
    let sql = format!(
        "{}\n{}",
        include_str!("fixtures/wordpress-7.2.sql"),
        r#"
        INSERT INTO lab_postmeta (post_id,meta_key,meta_value) VALUES
        (4,'canary','0007'), (4,'_canary','field_12'),
        (4,'canary_extra','a:0:{}'), (4,'canary_extra','roundtrip'),
        (4,'_wpr_canary','private-marker'),(4,'_edit_lock','canary');
        INSERT INTO lab_options (option_name,option_value) VALUES ('woocommerce_canary','never-exported');
        INSERT INTO lab_termmeta VALUES (2,12,'term_canary','reference');
        INSERT INTO lab_commentmeta VALUES (2,50,'comment_canary','reference');
    "#
    );
    let site = Site::new(true);
    let db = site.db();
    let options = mysql::Options {
        prefix: Some("lab_"),
        ..Default::default()
    };
    mysql::import(&db, BASE, &sql, &options).unwrap();
    let xml = wxr::export(&db, BASE).unwrap();
    let second = Site::new(true);
    let db = second.db();
    wxr::import(&db, BASE, &xml, None, false).unwrap();
    let out = run("wxr", &xml, &[], true);
    assert_eq!(out["postmeta"]["acf_string_candidates"], 1);
    assert!(!xml.contains("never-exported"));
    let mut query = db.prepare("SELECT meta_key,meta_value FROM wp_postmeta WHERE meta_key LIKE '%canary%' OR meta_key='_edit_lock' ORDER BY meta_id").unwrap();
    let rows = query
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            ("canary".into(), "0007".into()),
            ("_canary".into(), "field_12".into()),
            ("canary_extra".into(), "a:0:{}".into()),
            ("canary_extra".into(), "roundtrip".into())
        ]
    );
    for sql in [
        "SELECT count(*) FROM wp_termmeta WHERE meta_key='term_canary' AND meta_value='reference'",
        "SELECT count(*) FROM wp_commentmeta WHERE meta_key='comment_canary' AND meta_value='reference'",
    ] {
        assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
}

#[test]
fn opt_in_block_preflight_counts_shape_only_in_wxr_and_reordered_sql() {
    let data = [
        (
            "book",
            r#"<!-- wp:library/book-number {"label":"canary"} /--><!-- wp:library/book-number --><p>canary</p><!-- /wp:library/book-number --><!-- wp:library/book-number {"other":"canary"} /--><!-- wp:library/book-number {"label":23} /--><!-- wp:library/book-number --><!-- wp:paragraph --><p>canary</p><!-- /wp:paragraph --><!-- /wp:library/book-number -->"#,
        ),
        (
            "post",
            r#"<!-- wp:library/book-number /--><!-- wp:library/source /--><!-- wp:canary/unknown --><b>canary</b><!-- /wp:canary/unknown --><!-- wp:query --><!-- wp:post-template --><!-- wp:library/book-number /--><!-- /wp:post-template --><!-- /wp:query -->"#,
        ),
        ("wp_block", "<!-- wp:library/source /-->"),
        ("post", "<!-- wp:library/source -->unclosed"),
        (
            "post",
            "<!-- wp:core/paragraph --><p>canary</p><!-- /wp:core/paragraph -->",
        ),
    ];
    let mut xml = String::from(
        r#"<rss xmlns:w="http://wordpress.org/export/1.2/" xmlns:c="http://purl.org/rss/1.0/modules/content/"><channel><w:wxr_version>1.2</w:wxr_version>"#,
    );
    let mut sql =
        String::from("INSERT INTO lab_posts(post_password,post_content,post_type,ID) VALUES ");
    let large = "canary".repeat(175_000);
    for (i, (kind, body)) in data
        .into_iter()
        .chain([("post", large.as_str())])
        .enumerate()
    {
        let id = i + 1;
        xml.push_str(&format!("<item><w:post_id>{id}</w:post_id><w:post_type>{kind}</w:post_type><c:encoded><![CDATA[{body}]]></c:encoded></item>"));
        if i != 0 {
            sql.push(',')
        }
        sql.push_str(&format!("('canary','{body}','{kind}',{id})"));
    }
    xml.push_str("</channel></rss>");
    sql.push(';');
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/examples/library.json");
    let report = run("wxr", &xml, &["--check-blocks", manifest], true);
    let mysql = run(
        "mysql",
        &sql,
        &["--prefix", "lab_", "--check-blocks", manifest],
        true,
    );
    let blocks = &report["blocks"];
    assert_eq!(*blocks, mysql["blocks"]);
    assert_eq!(
        *blocks,
        serde_json::json!({
            "inspected_items":4,"oversized_items":1,"unparsed_items":1,
            "items_with_namespaced_blocks":3,"namespaced_instances":10,
            "unregistered":1,"nested_children":1,"unsupported_attributes":2,
            "needs_runtime_context":2,"different_post_type":1,"structural_candidates":3,
            "has_saved_fallback":2
        })
    );
    for report in [&report, &mysql] {
        let encoded = report.to_string();
        for word in ["canary", "library", "book-number", "label", "paragraph"] {
            assert!(!encoded.contains(word));
        }
    }
    assert!(
        run("mysql", &sql, &["--prefix", "lab_"], true)
            .get("blocks")
            .is_none()
    );
    assert!(run("wxr", &xml, &[], true).get("blocks").is_none());
}

#[test]
fn invalid_manifest_is_refused_before_preflight() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("candidate.json");
    fs::write(&file,r#"{"api_version":1,"id":"library","name":"Demo","version":"1","blocks":{"library/book":{"post_type":"post","title":"Demo","template":"{{meta:canary}}"}}}"#).unwrap();
    let xml = r#"<rss xmlns:w="http://wordpress.org/export/1.2/"><channel><w:wxr_version>1.2</w:wxr_version></channel></rss>"#;
    run(
        "wxr",
        xml,
        &["--check-blocks", file.to_str().unwrap()],
        false,
    );
    run("wxr", xml, &["--check-blocks"], false);
}
