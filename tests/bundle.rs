mod common;
use common::*;
use serde_json::{Value, json};
use std::{fs, io::Cursor, path::Path, process::Command};
use wordpress_rust::{posts, wxr};

const NEW: &str = "https://next.example.test";
fn cli(site: &Site, cmd: &str, path: &Path, dry: bool, ok: bool) -> Value {
    let mut c = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"));
    c.arg(cmd)
        .arg(path)
        .env_remove("WP_SITE")
        .env_remove("WP_SETUP_KEY")
        .env("WP_LISTEN", "127.0.0.1:8787")
        .env("WP_DATA_DIR", site.temp.path())
        .env("WP_ORIGIN", if cmd == "export-bundle" { BASE } else { NEW });
    if dry {
        c.arg("--dry-run");
    }
    if cmd == "verify-bundle" {
        c.env("WP_LISTEN", "not-a-listener");
    }
    let output = c.output().unwrap();
    assert_eq!(
        output.status.success(),
        ok,
        "{cmd}: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if !ok {
        return Value::Null;
    }
    serde_json::from_slice(&output.stdout).unwrap()
}
fn image() -> Vec<u8> {
    let mut png = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(400, 300)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}
async fn upload(site: &Site, actor: &Client, mime: &str, name: &str, bytes: Vec<u8>) -> Value {
    site.request(
        actor,
        "POST",
        "/wp-json/wp/v2/media",
        &[
            ("content-type", mime),
            (
                "content-disposition",
                &format!("attachment; filename={name}"),
            ),
        ],
        bytes,
    )
    .await
    .expect(201)
    .json()
}
fn post_count(site: &Site) -> i64 {
    site.db()
        .query_row("SELECT COUNT(*) FROM wp_posts", [], |r| r.get(0))
        .unwrap()
}
fn lookup(site: &Site, old: &Value) -> i64 {
    site.db()
        .query_row(
            "SELECT local_id FROM wxr_objects WHERE source=? AND kind='post' AND external_id=?",
            rusqlite::params![BASE, old.to_string()],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn cli_transfers_wxr_originals_and_renderable_links_without_network_or_overwrites() {
    let a = Site::new(true);
    let admin = a.admin().await;
    let b = Site::new(false);
    let page = a
        .api(
            &admin,
            "POST",
            "pages",
            json!({"title":"Guidelines","content":"New page","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let photo = upload(&a, &admin, "image/png", "lake.png", image()).await;
    let notes = b"%PDF-1.4\n% Synthetic document only\n%%EOF\n".to_vec();
    let pdf = upload(&a, &admin, "application/pdf", "visit.pdf", notes.clone()).await;
    let p = photo["source_url"].as_str().unwrap();
    let small = photo["media_details"]["sizes"]["medium"]["source_url"]
        .as_str()
        .unwrap();
    let subsection = page["link"].as_str().unwrap();
    let doc = pdf["source_url"].as_str().unwrap();
    let content = format!(
        r#"<!-- wp:image {{"id":{},"url":"{p}"}} --><figure><img src="{p}?rev=1#lake" srcset="{small} 300w, {p} 400w"></figure><!-- /wp:image -->
<a href="{subsection}#directions">Guide</a> <a href='{doc}'>Document</a>
<p>{p}</p><code><a href="{subsection}">Not a link</a></code>
<a href="https://elsewhere.example.test/guide/">Other</a>"#,
        photo["id"]
    );
    let entry=a.api(&admin,"POST","posts",json!({"title":"Lake","content":content,"excerpt":format!("<a href=\"{subsection}\">Read</a>"),"status":"publish","featured_media":photo["id"]})).await.expect(201).json();
    let source_count = post_count(&a);
    let before = post_count(&b);
    let staging = tempfile::tempdir().unwrap();
    let bundle = staging.path().join("transfer");
    let exported = cli(&a, "export-bundle", &bundle, false, true);
    assert_eq!(exported["files"], 2);
    assert_eq!(exported["private_or_missing_attachments"], 0);
    assert_eq!(exported, cli(&b, "verify-bundle", &bundle, false, true));
    let original = fs::read(bundle.join("manifest.json")).unwrap();
    cli(&a, "export-bundle", &bundle, false, false);
    assert_eq!(original, fs::read(bundle.join("manifest.json")).unwrap());
    let plan = cli(&b, "import-bundle", &bundle, true, true);
    assert_eq!(plan["dry_run"], true);
    assert_eq!(plan["created"], source_count);
    assert_eq!(plan["images_created"], 1);
    assert_eq!(plan["other_files_created"], 1);
    assert_eq!(plan["media_urls_rewritten"], 5);
    assert_eq!(plan["content_urls_rewritten"], 2);
    assert_eq!(plan["unresolved_media_urls"], 0);
    assert_eq!(post_count(&b), before);
    let report = cli(&b, "import-bundle", &bundle, false, true);
    assert_eq!(report["created"], source_count);
    let id = lookup(&b, &entry["id"]);
    let page_id = lookup(&b, &page["id"]);
    let image_id = lookup(&b, &photo["id"]);
    let pdf_id = lookup(&b, &pdf["id"]);
    assert_ne!(page_id, page["id"].as_i64().unwrap());
    let item = posts::get(&b.db(), "post", id).unwrap();
    let content = &item.content;
    assert_eq!(item.featured, image_id);
    let dest = format!("{NEW}/?page_id={page_id}");
    assert!(item.excerpt.contains(&dest));
    assert!(content.contains(&format!(r#"href="{dest}#directions""#)));
    assert!(content.contains(&format!(
        r#"<p>{p}</p><code><a href="{subsection}">Not a link</a></code>"#
    )));
    assert!(content.contains("https://elsewhere.example.test/guide/"));
    let local = |row: i64| -> String {
        let name: String = b
            .db()
            .query_row(
                "SELECT filename FROM media WHERE attachment=?",
                [row],
                |r| r.get(0),
            )
            .unwrap();
        format!("/wp-content/uploads/{name}")
    };
    let full = local(image_id);
    let mini = full.replace(".png", "-300x225.png");
    assert!(content.contains(&format!("{NEW}{full}?rev=1#lake")));
    assert!(content.contains(&format!(r#"srcset="{NEW}{mini} 300w, {NEW}{full} 400w""#)));
    assert!(content.contains(&format!(r#""url":"{NEW}{full}""#)));
    b.visit(&full).await.expect(200);
    let variant = b.visit(&mini).await;
    assert_eq!(
        image::load_from_memory(&variant.expect(200).bytes)
            .unwrap()
            .width(),
        300
    );
    assert_eq!(b.visit(&local(pdf_id)).await.expect(200).bytes, notes);
    assert!(
        b.visit(&format!("/?p={id}"))
            .await
            .expect(200)
            .text()
            .contains(&dest)
    );
    assert!(
        b.visit(&format!("/?page_id={page_id}"))
            .await
            .expect(200)
            .text()
            .contains("New page")
    );
    let replay = cli(&b, "import-bundle", &bundle, false, true);
    assert_eq!(replay["created"], 0);
    assert_eq!(replay["skipped_existing"], source_count);
    assert_eq!(post_count(&b), before + source_count);
    assert_eq!(post_count(&a), source_count);
    assert_eq!(content, &posts::get(&b.db(), "post", id).unwrap().content);
}

#[tokio::test]
async fn inventory_bytes_identity_and_xml_are_verified_before_any_import_writes() {
    let s = Site::new(true);
    let actor = s.admin().await;
    upload(&s, &actor, "image/png", "lake.png", image()).await;
    let bundle = s.temp.path().join("bundle");
    wxr::export_bundle(&s.db(), BASE, &bundle).unwrap();
    let other = Site::new(true);
    let fail = || {
        assert!(wxr::verify_bundle(&bundle).is_err());
        assert!(wxr::import_bundle(&other.db(), NEW, &bundle, false).is_err());
        assert_eq!(post_count(&other), 0);
    };
    let original = fs::read_dir(bundle.join("uploads"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let preserve = fs::read(&original).unwrap();
    let mut different = preserve.clone();
    different[100] ^= 1;
    fs::write(&original, different).unwrap();
    fail();
    fs::write(&original, preserve).unwrap();
    let missing = s.temp.path().join("outside");
    fs::rename(&original, &missing).unwrap();
    fail();
    fs::rename(&missing, &original).unwrap();
    let extra = bundle.join("uploads").join("unexpected.txt");
    fs::write(&extra, "EXTRA").unwrap();
    fail();
    fs::rename(&extra, &missing).unwrap();
    let doc = bundle.join("content.xml");
    let text = fs::read_to_string(&doc).unwrap();
    fs::write(&doc, format!("{text}\n")).unwrap();
    fail();
    fs::write(&doc, text).unwrap();
    let m = bundle.join("manifest.json");
    let saved = fs::read(&m).unwrap();
    let mut index: Value = serde_json::from_slice(&saved).unwrap();
    index["files"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap()["attachment"] = json!(500);
    fs::write(&m, index.to_string()).unwrap();
    fail();
    fs::write(&m, saved).unwrap();
    assert_eq!(wxr::verify_bundle(&bundle).unwrap().files, 1);
}

#[test]
fn exact_mappings_do_not_expand_into_plain_text_meta_foreign_sites_or_ambiguous_links() {
    let src = include_str!("fixtures/wordpress-7.2.xml");
    let host = "https://archive.example.test";
    let old = format!("{host}/wp-content/uploads/2026/12/cover.png");
    let article = src
        .replace(
            "<item><title>",
            &format!("<item><link>{host}/repeated/</link><title>"),
        )
        .replace(
            "テスト & text",
            &format!(
                r##"<a href="{host}/repeated/">Ambiguous</a>
<a href="/?page_id=5#faq">FAQ</a>
<img src="/wp-content/uploads/2026/12/cover.png">
<img src="{old}.bak">
<pre><img src="{old}"></pre>
<a title='not an href="{old}"' href="https://example.test/unrelated/">Text</a>
<!-- wp:button {{"url":"{host}/?page_id=5#direct"}} /-->
<!-- wp:custom {{"url":"{old}"}} /-->"##
            ),
        );
    let uploads = tempfile::tempdir().unwrap();
    fs::create_dir_all(uploads.path().join("2026/12")).unwrap();
    fs::write(uploads.path().join("2026/12/cover.png"), image()).unwrap();
    let s = Site::new(true);
    let report = wxr::import(&s.db(), BASE, &article, Some(uploads.path()), false).unwrap();
    assert_eq!(report.ambiguous_urls, 1);
    assert_eq!(report.unresolved_media_urls, 1);
    assert_eq!(report.media_urls_rewritten, 2);
    assert_eq!(report.content_urls_rewritten, 2);
    let p = posts::get(&s.db(), "post", 1).unwrap();
    assert!(p.content.contains(&format!(r#"href="{host}/repeated/""#)));
    assert!(
        p.content
            .contains(&format!(r#"href="{BASE}/?page_id=5#faq""#))
    );
    assert!(
        p.content
            .contains(&format!(r#""url":"{BASE}/?page_id=5#direct""#))
    );
    assert!(
        p.content
            .contains(&format!(r#"<pre><img src="{old}"></pre>"#))
    );
    assert!(
        p.content
            .contains(&format!(r#"title='not an href="{old}"'"#))
    );
    assert!(
        p.content
            .contains(&format!(r#"<!-- wp:custom {{"url":"{old}"}} /-->"#))
    );
    assert!(p.content.contains(&format!(r#"src="{old}.bak""#)));
}

#[tokio::test]
async fn synced_pattern_instances_keep_bound_links_and_images_after_source_id_collisions() {
    let src = Site::new(true);
    let dst = Site::new(true);
    let from = src.admin().await;
    let to = dst.admin().await;
    let source = upload(&src, &from, "image/png", "original.png", image()).await;
    let other = upload(&dst, &to, "image/png", "unrelated.png", image()).await;
    assert_eq!(source["id"], other["id"]);
    let page = src
        .api(
            &from,
            "POST",
            "pages",
            json!({"title":"Guidelines","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    let template = r#"<!-- wp:image {"metadata":{"name":"Photo","bindings":{"__default":{"source":"core/pattern-overrides"}}}} --><figure><img src="/backup.png" alt="Backup"></figure><!-- /wp:image -->
        <!-- wp:button {"metadata":{"name":"Visit","bindings":{"url":{"source":"core/pattern-overrides"}}}} --><div><a href="/fallback/">Open details</a></div><!-- /wp:button -->"#;
    let pattern = src
        .api(
            &from,
            "POST",
            "blocks",
            json!({"title":"Photo card","status":"publish","content":template}),
        )
        .await
        .expect(201)
        .json();
    let attrs = json!({"ref":pattern["id"],"content":{
        "Photo":{"id":source["id"],"alt":"Migrated lake"},
        "Visit":{"values":{"url":format!("{BASE}/guidelines/#top"),"text":format!("{BASE}/guidelines/")}}
    }});
    let post=src.api(&from,"POST","posts",json!({"title":"Gallery","status":"publish","content":format!("<!-- wp:block {attrs} /-->")})).await.expect(201).json();
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("bundle");
    wxr::export_bundle(&src.db(), BASE, &folder).unwrap();
    wxr::import_bundle(&dst.db(), NEW, &folder, false).unwrap();
    let mapped = lookup(&dst, &source["id"]);
    assert_ne!(mapped, source["id"].as_i64().unwrap());
    let image = dst
        .visit(&format!("/wp-json/wp/v2/media/{mapped}"))
        .await
        .expect(200)
        .json();
    let data = dst
        .api(
            &to,
            "GET",
            &format!("posts/{}?context=edit", lookup(&dst, &post["id"])),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    let raw = data["content"]["raw"].as_str().unwrap();
    let target = format!("{NEW}/?page_id={}#top", lookup(&dst, &page["id"]));
    assert!(
        raw.contains(&target) && raw.contains(&format!("{BASE}/guidelines/")),
        "{raw}"
    );
    let html = data["content"]["rendered"].as_str().unwrap();
    for fragment in [
        image["source_url"]
            .as_str()
            .unwrap()
            .trim_start_matches(BASE),
        "Migrated lake",
        &target,
        "Open details",
    ] {
        assert!(html.contains(fragment), "{fragment}: {html}");
    }
    assert!(
        !html.contains("backup.png")
            && !html.contains(
                other["source_url"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches(BASE)
            )
    );
}
