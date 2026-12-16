//! One explicitly scoped smoke probe per pinned controller *file*.
//! Do not interpret this as complete route or behavior parity.
mod common;
use common::{Client, Site};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

const DOC: &str = include_str!("../docs/REST-CONTROLLERS.md");
fn controllers() -> BTreeSet<String> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("wp-includes/rest-api/endpoints");
    fs::read_dir(directory)
        .unwrap()
        .filter_map(|entry| {
            let file = entry.unwrap();
            if !file.file_type().unwrap().is_file() {
                return None;
            }
            let name = file.file_name();
            let slug = name
                .to_str()?
                .strip_prefix("class-wp-rest-")?
                .strip_suffix("-controller.php")?;
            let source = fs::read_to_string(file.path())
                .unwrap()
                .to_ascii_lowercase();
            assert!(
                source.contains(&format!(
                    "class wp_rest_{}_controller",
                    slug.replace('-', "_")
                )),
                "{slug}"
            );
            Some(slug.to_owned())
        })
        .collect()
}

#[tokio::test]
async fn measured_reads_have_an_explicit_source_denominator_and_no_silent_omissions() {
    let files = controllers();
    assert_eq!(
        files.len(),
        48,
        "Review the pinned WordPress release before changing the denominator."
    );
    let site = Site::new(true);
    let admin = site.admin().await;
    let guest = Client::default();
    let article = site
        .api(
            &admin,
            "POST",
            "posts",
            json!({"title":"Inventory","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    site.api(
        &admin,
        "POST",
        "navigation",
        json!({"title":"Fixture menu","status":"publish","content":"<!-- wp:page-list /-->"}),
    )
    .await
    .expect(201);
    let catalog = site
        .api(&admin, "GET", "font-collections/bundled", Value::Null)
        .await
        .expect(200)
        .json();
    let mut settings = catalog["font_families"][0]["font_family_settings"].clone();
    let faces = settings
        .as_object_mut()
        .unwrap()
        .remove("fontFace")
        .unwrap();
    let font = site
        .api(
            &admin,
            "POST",
            "font-families",
            json!({"font_family_settings":settings.to_string()}),
        )
        .await
        .expect(201)
        .json()["id"]
        .as_i64()
        .unwrap();
    site.api(
        &admin,
        "POST",
        &format!("font-families/{font}/font-faces"),
        json!({"font_face_settings":faces[0].to_string()}),
    )
    .await
    .expect(201);
    let style = site
        .api(&admin, "GET", "global-styles/themes/paper", Value::Null)
        .await
        .expect(200)
        .json();
    let root = site
        .request(&admin, "GET", "/wp-json/", &[], vec![])
        .await
        .expect(200)
        .json();
    let routes = root["routes"].as_object().unwrap();
    let mut names = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut errors = Vec::new();
    let mut covered = 0;
    for line in DOC.lines().filter(|s| s.starts_with("| `")) {
        let cells: Vec<_> = line
            .trim_matches('|')
            .split('|')
            .map(|s| s.trim().trim_matches('`'))
            .collect();
        let [controller, template, anonymous, shape] = cells.as_slice() else {
            panic!("{line}")
        };
        assert!(
            names.insert((*controller).to_owned()),
            "duplicate controller {controller}"
        );
        assert!(
            paths.insert((*template).to_owned()),
            "duplicate path {template}"
        );
        if *anonymous == "gap" {
            let family = format!("/{}", template.split("/{").next().unwrap());
            assert!(
                !routes
                    .keys()
                    .any(|key| key == &family || key.starts_with(&format!("{family}/"))),
                "{controller}: replace the gap with a real probe"
            );
            continue;
        }
        covered += 1;
        let expected = anonymous.parse::<u16>().unwrap();
        let concrete = template
            .replace("{font}", &font.to_string())
            .replace("{style}", &style["id"].as_i64().unwrap().to_string())
            .replace("{post}", &article["id"].as_i64().unwrap().to_string());
        assert!(!concrete.contains(['{', '}']));
        let path = format!("/wp-json/{concrete}");
        let options = site.request(&admin, "OPTIONS", &path, &[], vec![]).await;
        if options.status != 200
            || !options.json()["methods"]
                .as_array()
                .is_some_and(|list| list.contains(&json!("GET")))
        {
            errors.push(format!(
                "{controller}: GET not discoverable (OPTIONS {})",
                options.status
            ));
        }
        for (who, role, code) in [(&admin, "admin", 200), (&guest, "anonymous", expected)] {
            let response = site.request(who, "GET", &path, &[], vec![]).await;
            let head = site.request(who, "HEAD", &path, &[], vec![]).await;
            if response.status != code || head.status != code || !head.bytes.is_empty() {
                errors.push(format!(
                    "{controller}: {role} GET {}, HEAD {} ({} bytes), expected {code}",
                    response.status,
                    head.status,
                    head.bytes.len()
                ));
                continue;
            }
            if code != 200 {
                continue;
            }
            if *shape == "zip" {
                if response
                    .headers
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    != Some("application/zip")
                    || !response.bytes.starts_with(b"PK\x03\x04")
                    || response.headers.get("content-length") != head.headers.get("content-length")
                {
                    errors.push(format!(
                        "{controller}: expected a ZIP file and matching HEAD metadata"
                    ));
                }
                continue;
            }
            let value = response.json();
            let valid = if *shape == "list" {
                value.is_array()
            } else {
                value.get(*shape).is_some_and(|v| !v.is_null())
            };
            if !valid {
                errors.push(format!(
                    "{controller}: {role} expected {shape}, keys {:?}",
                    value.as_object().map(|v| v.keys().collect::<Vec<_>>())
                ));
            }
        }
    }
    assert_eq!(files, names);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    let count = format!("{covered} of {} selected controller probes", files.len());
    assert!(DOC.contains(&count));
    println!("{count}; this is not a REST or core completion percentage.");
}
