//! Paired source formats, remapped parents, and decoded image bytes. No live data.
use super::{BASE, Site, Value, fs, run};
use rusqlite::Connection;
use std::fmt::Write as _;

const SOURCE: &str = "https://canary.example.test";
const DATE: &str = "2026-04-01 07:30:20";
const MEDIA: [(i64, i64, bool); 4] = [
    (21, 1, false), // password-protected
    (22, 2, true),  // published
    (23, 3, false), // draft
    (24, 0, true),  // detached
];

fn colour(id: i64) -> image::Rgb<u8> {
    image::Rgb([(id * 7) as u8, 50, 30])
}

fn write_sources(site: &Site) -> (String, String) {
    let mut wxr = format!(
        r#"<rss xmlns:wp="http://wordpress.org/export/1.2/" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
        <wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>{SOURCE}</wp:base_blog_url>"#
    );
    let mut sql =
        format!("INSERT INTO wp_options(option_name,option_value) VALUES('home','{SOURCE}');");
    // WXR children precede their parents. The SQL projection orders by source ID.
    for (id, parent, _) in MEDIA
        .into_iter()
        .chain([(1, 0, false), (2, 0, true), (3, 0, false)])
    {
        let mut tags = String::new();
        let mut body = String::new();
        let mut metadata = None;
        let (kind, status, password) = if id >= 21 {
            let path = format!("2026/{:02}/cover.png", id - 20);
            let dest = site.temp.path().join("uploads").join(&path);
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            image::RgbImage::from_pixel(400, 240, colour(id))
                .save(&dest)
                .unwrap();
            write!(
                tags,
                "<wp:attachment_url>{SOURCE}/wp-content/uploads/{path}</wp:attachment_url>"
            )
            .unwrap();
            metadata = Some(("_wp_attached_file", path));
            ("attachment", "inherit", "")
        } else {
            if id == 2 {
                body = format!(
                    r#"<!-- wp:image {{"id":22,"sizeSlug":"full"}} --><figure class="wp-block-image size-full"><img class="size-full wp-image-22  late" src="{SOURCE}/wp-content/uploads/2026/02/cover.png?rev=1#paint" alt="wp-image-22" /></figure><!-- /wp:image -->
<img src="/wp-content/uploads/2026/02/cover-300x180.png" class="detail wp-image-22" />
<code><img class="wp-image-22" src="{SOURCE}/wp-content/uploads/2026/02/cover.png"></code>"#
                );
                metadata = Some(("_thumbnail_id", "22".to_owned()));
            }
            (
                "page",
                if id == 3 { "draft" } else { "publish" },
                if id == 1 { "CanarySecret" } else { "" },
            )
        };
        if let Some((k, v)) = metadata {
            write!(tags, "<wp:postmeta><wp:meta_key>{k}</wp:meta_key><wp:meta_value>{v}</wp:meta_value></wp:postmeta>").unwrap();
            writeln!(
                sql,
                "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES({id},'{k}','{v}');"
            )
            .unwrap();
        }
        write!(wxr, r#"<item><title>Row {id}</title><wp:post_name>row-{id}</wp:post_name><wp:post_type>{kind}</wp:post_type>
            <wp:post_date_gmt>{DATE}</wp:post_date_gmt><wp:post_id>{id}</wp:post_id><wp:post_parent>{parent}</wp:post_parent>
            <wp:status>{status}</wp:status><wp:post_password>{password}</wp:post_password>
            <content:encoded><![CDATA[{body}]]></content:encoded>{tags}</item>"#).unwrap();
        writeln!(sql, "INSERT INTO wp_posts(ID,post_type,post_name,post_title,post_content,post_status,post_password,post_parent,post_date_gmt)
            VALUES({id},'{kind}','row-{id}','Row {id}','{body}','{status}','{password}',{parent},'{DATE}');").unwrap();
    }
    wxr.push_str("</channel></rss>");
    (wxr, sql)
}

fn local(db: &Connection, external: i64) -> i64 {
    if external == 0 {
        return 0;
    }
    db.query_row(
        "SELECT local_id FROM wxr_objects WHERE source=? AND kind='post' AND external_id=?",
        [SOURCE, &external.to_string()],
        |row| row.get(0),
    )
    .unwrap()
}

fn stats(result: &Value) -> &Value {
    result.get("content").unwrap_or(result)
}

async fn verify_import(mysql: bool) {
    let site = Site::new(false);
    let (xml, sql) = write_sources(&site);
    let (command, format, name, content) = if mysql {
        ("import-mysql", "mysql", "input.sql", sql)
    } else {
        ("import", "wxr", "input.xml", xml)
    };
    fs::write(site.temp.path().join(name), content).unwrap();
    let db = site.db();
    // Make both public and withheld source IDs collide with unrelated local rows.
    db.execute_batch(
        "INSERT INTO wp_posts(ID,post_type,post_author,post_name,post_title) VALUES
        (21,'post',1,'canary-a','First destination row'),
        (22,'post',1,'canary-b','Second destination row');",
    )
    .unwrap();
    let import = [command, name, "--uploads", "uploads", "--dry-run"];
    let preview = run(&site, &import, true);
    let count = || {
        db.query_row("SELECT COUNT(*) FROM media", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(count(), 0);
    let actual = run(&site, &import[..4], true);
    assert_eq!(count(), 4);
    assert_ne!(local(&db, 1), 1);
    for (old, parent, public) in MEDIA {
        let id = local(&db, old);
        let (status, p): (String, i64) = db
            .query_row(
                "SELECT post_status,post_parent FROM wp_posts WHERE ID=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(p, local(&db, parent));
        assert_eq!(
            status,
            if public { "inherit" } else { "private" },
            "attachment {old}"
        );
        let files = db
            .prepare(
                "SELECT filename,bytes FROM media WHERE attachment=?1
             UNION ALL SELECT filename,bytes FROM media_sizes WHERE attachment=?1",
            )
            .unwrap()
            .query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(files.len() >= 3);
        for (filename, bytes) in files {
            let decoded = image::load_from_memory(&bytes).unwrap().to_rgb8();
            assert_eq!(decoded.get_pixel(0, 0), &colour(old));
            let path = format!("/wp-content/uploads/{filename}");
            let response = site.visit(&path).await;
            if public {
                response.expect(200);
                assert_eq!(response.bytes, bytes);
            } else {
                response.expect(404);
            }
        }
        site.visit(&format!("/wp-json/wp/v2/media/{id}"))
            .await
            .expect(if public { 200 } else { 404 });
    }
    let (body, thumb): (String, i64) = db
        .query_row(
            "SELECT post_content,featured_media FROM wp_posts WHERE ID=?",
            [local(&db, 2)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(thumb, local(&db, 22));
    assert_ne!(thumb, 22);
    assert!(body.contains(&format!(r#""id":{thumb}"#)), "{body}");
    assert!(
        body.contains(&format!(r#"class="size-full wp-image-{thumb}  late""#)),
        "{body}"
    );
    assert!(
        body.contains(&format!(r#"class="detail wp-image-{thumb}""#)),
        "{body}"
    );
    for literal in [
        r#"alt="wp-image-22""#,
        r#"<code><img class="wp-image-22" src="https://canary.example.test/wp-content/uploads/2026/02/cover.png"></code>"#,
    ] {
        assert!(body.contains(literal), "{body}");
    }
    let public = site.visit(&format!("/?page_id={}", local(&db, 2))).await;
    assert!(
        public
            .expect(200)
            .text()
            .contains(&format!("wp-image-{thumb}"))
    );
    let rest = site
        .visit(&format!("/wp-json/wp/v2/pages/{}", local(&db, 2)))
        .await;
    assert!(
        rest.expect(200).json()["content"]["rendered"]
            .as_str()
            .unwrap()
            .contains(&format!("wp-image-{thumb}"))
    );
    assert!(body.contains(&format!("{BASE}/wp-content/uploads/")));
    for result in [&preview, &actual] {
        let s = stats(result);
        assert_eq!(s["images_created"], 4);
        assert_eq!(s["pending_attachments"], 0);
        assert_eq!(s["inherited_made_private"], 2);
        assert_eq!(s["remapped_image_classes"], 2);
        assert_eq!(s["unmatched_image_classes"], 0);
    }
    let audit = [
        "audit-import",
        format,
        name,
        "--uploads",
        "uploads",
        "--strict",
    ];
    let review = run(&site, &audit, true);
    assert_eq!(review["checks"]["checked_originals"], 4);
    assert_eq!(review["checks"]["policy_private"], 3);
    assert_eq!(review["needs_review"], false);
    // An explicit post-import approval must be reported, never undone on retries.
    db.execute(
        "UPDATE wp_posts SET post_status='inherit' WHERE ID=?",
        [local(&db, 21)],
    )
    .unwrap();
    let repeat = run(&site, &import[..4], true);
    assert_eq!(stats(&repeat)["skipped_existing"], 7);
    assert_eq!(stats(&repeat)["inherited_made_private"], 0);
    assert_eq!(stats(&repeat)["remapped_image_classes"], 0);
    assert_eq!(stats(&repeat)["unmatched_image_classes"], 0);
    assert_eq!(count(), 4);
    let drift = run(&site, &audit, false);
    assert_eq!(drift["checks"]["differences"]["now_public"], 1);
}

#[tokio::test]
async fn wxr_resolves_forward_inherited_visibility_and_audits_images() {
    verify_import(false).await;
}

#[tokio::test]
async fn mysql_resolves_inherited_visibility_and_audits_images() {
    verify_import(true).await;
}

#[test]
fn new_content_does_not_resolve_locally_protected_images_from_a_previous_batch() {
    let site = Site::new(false);
    let db = site.db();
    let (xml, _) = write_sources(&site);
    let source = site.temp.path().join("rows.xml");
    let args = ["import", "rows.xml", "--uploads", "uploads"];
    db.execute(
        "INSERT INTO wp_posts(ID,post_type,post_author,post_name) VALUES(22,'post',1,'taken')",
        [],
    )
    .unwrap();
    fs::write(&source, &xml).unwrap();
    run(&site, &args, true);
    let image = local(&db, 22);
    assert_ne!(image, 22);
    db.execute(
        "INSERT INTO post_passwords(post_id,password_hash) VALUES(?,'placeholder')",
        [image],
    )
    .unwrap();
    let saved = format!(
        r#"<img class='wp-image-22' src='{SOURCE}/wp-content/uploads/2026/02/cover.png'><a href='{SOURCE}/?attachment_id=22'>Cover</a>"#
    );
    let next = format!(
        r#"<item><title>Follow-up</title><wp:post_name>follow</wp:post_name>
        <wp:post_type>page</wp:post_type><wp:post_id>42</wp:post_id><wp:status>publish</wp:status>
        <wp:post_date_gmt>{DATE}</wp:post_date_gmt><content:encoded><![CDATA[{saved}]]></content:encoded></item></channel>"#
    );
    fs::write(source, xml.replace("</channel>", &next)).unwrap();
    let result = run(&site, &args, true);
    assert_eq!(result["created"], 1);
    assert_eq!(result["unmatched_image_classes"], 1);
    assert_eq!(result["remapped_image_classes"], 0);
    assert_eq!(result["media_urls_rewritten"], 0);
    assert_eq!(result["content_urls_rewritten"], 0);
    let body: String = db
        .query_row(
            "SELECT post_content FROM wp_posts WHERE ID=?",
            [local(&db, 42)],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(body, saved);
}

#[tokio::test]
async fn classic_image_and_gallery_identities_survive_both_source_formats() {
    for mysql in [false, true] {
        let site = Site::new(false);
        let (xml, sql) = write_sources(&site);
        let (command, format, name, content) = if mysql {
            ("import-mysql", "mysql", "legacy.sql", sql)
        } else {
            ("import", "wxr", "legacy.xml", xml)
        };
        let db = site.db();
        db.execute_batch(
            "INSERT INTO wp_posts(ID,post_type,post_author,post_name) VALUES
          (21,'post',1,'existing-a'), (22,'post',1,'existing-b');",
        )
        .unwrap();
        let space = '\u{00a0}';
        let classic = format!(
            r#"
[caption id="attachment_22" align="alignleft" width="300"]<a href="{SOURCE}/?attachment_id=22"><img src="{SOURCE}/wp-content/uploads/2026/02/cover.png" class="wp-image-22" /></a> A &amp; B[/caption]
[wp_caption{space}ID="attachment_22" width="300"]<img class="wp-image-22" src="/wp-content/uploads/2026/02/cover-300x180.png"> 本文[/wp_caption]
[Gallery IDS="22" data-ids="22" link="file" columns="2"]
[playlist InClUdE="22" exclude="21"]
<code>[caption id="attachment_22"]<img class="wp-image-22" src="{SOURCE}/wp-content/uploads/2026/02/cover.png"> sample[/caption]</code>
[[gallery ids="22"]]
"#
        );
        let source = content.replacen("<!-- wp:image", &format!("{classic}<!-- wp:image"), 1);
        fs::write(site.temp.path().join(name), source).unwrap();
        let args = [command, name, "--uploads", "uploads", "--dry-run"];
        let dry = run(&site, &args, true);
        let applied = run(&site, &args[..4], true);
        let mapped = local(&db, 22);
        assert_ne!(mapped, 22);
        let body: String = db
            .query_row(
                "SELECT post_content FROM wp_posts WHERE ID=?",
                [local(&db, 2)],
                |r| r.get(0),
            )
            .unwrap();
        for expected in [
            format!(r#"[caption id="attachment_{mapped}" align="alignleft""#),
            format!(r#"[wp_caption{space}ID="attachment_{mapped}" width="300"]"#),
            format!(r#"[Gallery IDS="{mapped}" data-ids="22" link="file" columns="2"]"#),
            format!(
                r#"[playlist InClUdE="{mapped}" exclude="{}"]"#,
                local(&db, 21)
            ),
            r#"<code>[caption id="attachment_22"]"#.into(),
            r#"[[gallery ids="22"]]"#.into(),
        ] {
            assert!(body.contains(&expected), "expected {expected} in {body}")
        }
        for result in [&dry, &applied] {
            assert_eq!(stats(result)["remapped_caption_ids"], 2);
            assert_eq!(stats(result)["unmatched_caption_ids"], 0);
        }
        let public = site.visit(&format!("/?page_id={}", local(&db, 2))).await;
        let html = public.expect(200).text();
        assert!(
            html.contains("gallery-columns-2") && html.contains("wp-caption"),
            "{html}"
        );
        let rest = site
            .visit(&format!("/wp-json/wp/v2/pages/{}", local(&db, 2)))
            .await;
        assert!(
            rest.expect(200).json()["content"]["rendered"]
                .as_str()
                .unwrap()
                .contains("gallery-columns-2")
        );
        let audit = run(
            &site,
            &[
                "audit-import",
                format,
                name,
                "--uploads",
                "uploads",
                "--strict",
            ],
            true,
        );
        assert_eq!(audit["checks"]["differences"]["unmatched_caption_ids"], 0);
        assert_eq!(
            stats(&run(&site, &args[..4], true))["remapped_caption_ids"],
            0
        );
    }
}

#[test]
fn caption_markers_require_the_class_url_and_single_shortcode_id_to_agree() {
    let site = Site::new(false);
    let (xml, _) = write_sources(&site);
    let img = format!(
        r#"<img class="wp-image-22" src="{SOURCE}/wp-content/uploads/2026/02/cover.png" />"#
    );
    let classic = format!(
        r#"
[caption id="attachment_21"]{img} conflict[/caption]
[caption id="attachment_22" id="attachment_24"]{img} duplicate[/caption]
[caption id="attachment_22"]<img src="{SOURCE}/wp-content/uploads/2026/02/cover.png"> no class[/caption]
[caption id="attachment_21"]<img class="wp-image-21" src="{SOURCE}/wp-content/uploads/2026/01/cover.png"> not public[/caption]
[caption id="attachment_22"]{img} <span>complex</span>[/caption]
[caption id="chapter_one"]{img} user-defined ID[/caption]
[caption id="attachment_22" id="chapter_two"]{img} ambiguous[/caption]
[caption id="attachment_22"]<a href="/">{img} link without its end[/caption]
[caption id="attachment_22"]{img}</a> link without its start[/caption]
"#
    );
    fs::write(
        site.temp.path().join("legacy.xml"),
        xml.replacen("<!-- wp:image", &format!("{classic}<!-- wp:image"), 1),
    )
    .unwrap();
    let result = run(
        &site,
        &["import", "legacy.xml", "--uploads", "uploads"],
        true,
    );
    let db = site.db();
    let body: String = db
        .query_row(
            "SELECT post_content FROM wp_posts WHERE ID=?",
            [local(&db, 2)],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(body.matches(r#"[caption id="attachment_22""#).count(), 6);
    assert_eq!(body.matches(r#"[caption id="attachment_21""#).count(), 2);
    assert!(body.contains(r#"id="chapter_one""#));
    assert_eq!(result["remapped_caption_ids"], 0);
    assert_eq!(result["unmatched_caption_ids"], 8);
    let audit = run(
        &site,
        &[
            "audit-import",
            "wxr",
            "legacy.xml",
            "--uploads",
            "uploads",
            "--strict",
        ],
        false,
    );
    assert_eq!(audit["checks"]["differences"]["unmatched_caption_ids"], 8);
}

#[test]
fn image_class_mismatches_do_not_imply_a_file_identity() {
    let site = Site::new(false);
    let (xml, _) = write_sources(&site);
    let tags = format!(
        r#"
<img class="wrong wp-image-21" src="{SOURCE}/wp-content/uploads/2026/02/cover.png" />
<img src="{SOURCE}/wp-content/uploads/2026/01/cover.png" class="held wp-image-21" />
<img src="https://other.example.test/cover.png" class="remote wp-image-22" />
<img src="{SOURCE}/wp-content/uploads/2026/02/cover.png" class="two wp-image-22 wp-image-24" />
<img class="lazy wp-image-22" data-src="{SOURCE}/wp-content/uploads/2026/02/cover.png" />
<img class="bare" src="{SOURCE}/wp-content/uploads/2026/02/cover.png" />
<img class="pseudo xwp-image-22 wp-image-22-right" src="{SOURCE}/wp-content/uploads/2026/02/cover.png" />"#
    );
    let xml = xml.replacen("<!-- wp:image", &format!("{tags}<!-- wp:image"), 1);
    let db = site.db();
    db.execute_batch(
        "INSERT INTO wp_posts(ID,post_type,post_author,post_name) VALUES
        (21,'post',1,'existing-a'), (22,'post',1,'existing-b');",
    )
    .unwrap();
    fs::write(site.temp.path().join("rows.xml"), xml).unwrap();
    let result = run(&site, &["import", "rows.xml", "--uploads", "uploads"], true);
    assert_eq!(result["unmatched_image_classes"], 5);
    assert_eq!(result["remapped_image_classes"], 2);
    let body: String = db
        .query_row(
            "SELECT post_content FROM wp_posts WHERE ID=?",
            [local(&db, 2)],
            |r| r.get(0),
        )
        .unwrap();
    for token in [
        "wrong wp-image-21",
        "held wp-image-21",
        "remote wp-image-22",
        "two wp-image-22 wp-image-24",
        "lazy wp-image-22",
        "pseudo xwp-image-22 wp-image-22-right",
    ] {
        assert!(body.contains(token), "{body}");
    }
    let audit = run(
        &site,
        &[
            "audit-import",
            "wxr",
            "rows.xml",
            "--uploads",
            "uploads",
            "--strict",
        ],
        false,
    );
    let differences = &audit["checks"]["differences"];
    assert_eq!(differences["unmatched_image_classes"], 5);
    assert_eq!(differences["unresolved_media_links"], 1);
}

#[test]
fn attachment_import_requires_current_proof_at_both_ends_without_following_raw_ids() {
    let site = Site::new(false);
    let db = site.db();
    let (xml, _) = write_sources(&site);
    let source = site.temp.path().join("rows.xml");
    let args = ["import", "rows.xml", "--uploads", "uploads"];
    let header = xml.split_once("<item>").unwrap().0;
    let parent = xml
        .split("<item>")
        .find(|item| item.starts_with("<title>Row 2</title>"))
        .unwrap();
    fs::write(&source, format!("{header}<item>{parent}</channel></rss>")).unwrap();
    run(&site, &args, true);
    db.execute(
        "INSERT INTO post_passwords(post_id,password_hash) VALUES(?,'placeholder')",
        [local(&db, 2)],
    )
    .unwrap();
    // The incoming file still says the parent is published. The destination
    // owner has since protected it. Another file refers to an absent parent.
    let xml = xml.replacen(
        "<wp:post_parent>0</wp:post_parent>",
        "<wp:post_parent>912</wp:post_parent>",
        1,
    );
    fs::write(&source, xml).unwrap();
    let outcome = run(&site, &args, true);
    assert_eq!(outcome["missing_parents"], 1);
    assert_eq!(outcome["inherited_made_private"], 4);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM wp_posts WHERE post_type='attachment' AND post_status='private'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        4
    );
}

#[test]
fn hidden_files_do_not_become_featured_media_or_url_targets_and_ambiguous_input_rolls_back() {
    let site = Site::new(true);
    let db = site.db();
    let (xml, _) = write_sources(&site);
    let source = site.temp.path().join("rows.xml");
    let args = ["import", "rows.xml", "--uploads", "uploads"];
    let ambiguous = xml.replacen(
        "<wp:post_parent>1</wp:post_parent>",
        "<wp:post_parent>0</wp:post_parent><wp:post_parent>1</wp:post_parent>",
        1,
    );
    fs::write(&source, ambiguous).unwrap();
    run(&site, &args, false);
    assert_eq!(
        db.query_row("SELECT count(*) FROM wp_posts", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let xml = xml
        .replace(
            "<wp:meta_value>22</wp:meta_value>",
            "<wp:meta_value>21</wp:meta_value>",
        )
        .replace(
            r#"src="https://canary.example.test/wp-content/uploads/2026/02/cover.png"#,
            r#"src="https://canary.example.test/wp-content/uploads/2026/01/cover.png"#,
        );
    fs::write(&source, xml).unwrap();
    let report = run(&site, &args, true);
    assert_eq!(report["missing_featured_images"], 1);
    let (body, thumb): (String, i64) = db
        .query_row(
            "SELECT post_content,featured_media FROM wp_posts WHERE ID=?",
            [local(&db, 2)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(thumb, 0);
    assert!(body.contains(&format!("{SOURCE}/wp-content/uploads/2026/01/cover.png")));
    let audit = run(
        &site,
        &[
            "audit-import",
            "wxr",
            "rows.xml",
            "--uploads",
            "uploads",
            "--strict",
        ],
        false,
    );
    assert_eq!(audit["checks"]["differences"]["featured_image_changes"], 1);
}
