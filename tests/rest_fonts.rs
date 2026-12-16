//! Isolated site and pinned asset tests. No external fonts or PHP execution.
mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, data::Data, db, extensions};

async fn get(s: &Site, c: &Client, p: &str) -> Value {
    s.api(c, "GET", p, Value::Null).await.expect(200).json()
}
async fn catalog(s: &Site, c: &Client, index: usize) -> (Value, Vec<Value>) {
    let mut collection = get(s, c, "font-collections/bundled").await;
    let mut family = collection["font_families"][index]["font_family_settings"].take();
    let faces = family
        .as_object_mut()
        .unwrap()
        .remove("fontFace")
        .unwrap()
        .as_array()
        .unwrap()
        .clone();
    (family, faces)
}
async fn install(s: &Site, c: &Client, settings: &Value) -> i64 {
    let result = s
        .api(
            c,
            "POST",
            "font-families",
            json!({"theme_json_version":3,"font_family_settings":settings.to_string()}),
        )
        .await;
    let data = result.expect(201).json();
    assert_eq!(
        result.headers["location"],
        data["_links"]["self"][0]["href"].as_str().unwrap()
    );
    assert_eq!(data["font_family_settings"], *settings);
    assert_eq!(data["font_faces"], json!([]));
    data["id"].as_i64().unwrap()
}
async fn add(s: &Site, c: &Client, family: i64, face: &Value) -> i64 {
    let path = format!("font-families/{family}/font-faces");
    let created = s
        .api(
            c,
            "POST",
            &path,
            json!({"font_face_settings":face.to_string()}),
        )
        .await;
    let data = created.expect(201).json();
    assert_eq!(data["parent"], family);
    assert_eq!(data["font_face_settings"], *face);
    assert_eq!(
        created.headers["location"],
        data["_links"]["self"][0]["href"].as_str().unwrap()
    );
    data["id"].as_i64().unwrap()
}

#[tokio::test]
async fn bundled_collection_matches_all_pinned_woff2_assets_and_preserves_their_notices() {
    let s = Site::new(true);
    let a = s.admin().await;
    let pinned: Value = serde_json::from_str(include_str!(
        "../wp-content/themes/twentytwentyfour/theme.json"
    ))
    .unwrap();
    let installed = get(&s, &a, "font-families").await;
    assert_eq!(installed, json!([]));
    let catalog = get(&s, &a, "font-collections/bundled").await;
    assert_eq!(get(&s, &a, "font-collections").await, json!([catalog]));
    assert_eq!(catalog["font_families"].as_array().unwrap().len(), 2);
    let mut checked = 0;
    for (i, family) in catalog["font_families"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let spec = &family["font_family_settings"];
        let pin = &pinned["settings"]["typography"]["fontFamilies"][i];
        assert_eq!(spec["name"], pin["name"]);
        assert_eq!(spec["fontFamily"], pin["fontFamily"]);
        let slug = spec["slug"].as_str().unwrap();
        let license = family["wpr_license"]
            .as_str()
            .unwrap()
            .strip_prefix(BASE)
            .unwrap();
        let notice = s.visit(license).await;
        let raw = notice.expect(200).text();
        assert!(raw.contains("Copyright") && raw.contains("SIL Open Font License, Version 1.1"));
        assert_eq!(
            raw,
            std::fs::read_to_string(format!(
                "wp-content/themes/twentytwentyfour/assets/fonts/{slug}/LICENSE.txt"
            ))
            .unwrap()
        );
        for (j, settings) in spec["fontFace"].as_array().unwrap().iter().enumerate() {
            for key in ["fontFamily", "fontWeight", "fontStyle", "fontStretch"] {
                assert_eq!(settings[key], pin["fontFace"][j][key]);
            }
            let path = settings["src"][0]
                .as_str()
                .unwrap()
                .strip_prefix(BASE)
                .unwrap();
            let response = s.visit(path).await;
            response.expect(200);
            assert_eq!(response.headers["content-type"], "font/woff2");
            assert!(response.bytes.starts_with(b"wOF2"));
            let original = pin["fontFace"][j]["src"][0]
                .as_str()
                .unwrap()
                .strip_prefix("file:./assets/fonts/")
                .unwrap();
            assert!(original.starts_with(&format!("{slug}/")) && !original.contains(".."));
            assert_eq!(
                response.bytes,
                std::fs::read(format!(
                    "wp-content/themes/twentytwentyfour/assets/fonts/{original}"
                ))
                .unwrap()
            );
            let head = s
                .request(&Client::default(), "HEAD", path, &[], vec![])
                .await;
            assert!(head.expect(200).bytes.is_empty());
            checked += 1;
        }
    }
    assert_eq!(checked, 4);
    s.visit("/assets/native-fonts/unknown.woff2")
        .await
        .expect(404);
    s.api(&a, "GET", "font-collections/unknown", Value::Null)
        .await
        .expect(404);
}

#[tokio::test]
async fn install_select_restart_embed_remove_and_reinstall_are_distinct_explicit_steps() {
    let mut s = Site::new(false);
    let a = s.admin().await;
    let (inter, inter_faces) = catalog(&s, &a, 0).await;
    let (cardo, cardo_faces) = catalog(&s, &a, 1).await;
    let first = install(&s, &a, &inter).await;
    let second = install(&s, &a, &cardo).await;
    let checked = s
        .api(
            &a,
            "GET",
            "font-families?per_page=1&page=2&_fields=id",
            Value::Null,
        )
        .await;
    assert_eq!(checked.expect(200).json(), json!([{"id":second}]));
    assert_eq!(checked.headers["x-wp-total"], "2");
    assert_eq!(checked.headers["x-wp-totalpages"], "2");
    assert!(checked.headers["link"].to_str().unwrap().contains("prev"));
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":2,"wpr_body_font":first}),
    )
    .await
    .expect(400);
    let inter_id = add(&s, &a, first, &inter_faces[0]).await;
    let italic = add(&s, &a, second, &cardo_faces[1]).await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":4,"wpr_heading_font":second}),
    )
    .await
    .expect(400);
    let normal = add(&s, &a, second, &cardo_faces[0]).await;
    let data = get(&s, &a, &format!("font-families/{second}?_embed=font_faces")).await;
    assert_eq!(data["font_faces"], json!([italic, normal]));
    assert_eq!(
        data["_embedded"]["font_faces"][1]["font_face_settings"],
        cardo_faces[0]
    );
    assert_eq!(data["wpr_fonts_version"], 5);
    assert_eq!(
        get(
            &s,
            &a,
            &format!("font-families/{second}/font-faces/{italic}")
        )
        .await["parent"],
        second
    );
    s.api(
        &a,
        "GET",
        &format!("font-families/{first}/font-faces/{italic}"),
        Value::Null,
    )
    .await
    .expect(404);
    assert!(
        !s.visit("/assets/site-style.css")
            .await
            .expect(200)
            .text()
            .contains("@font-face")
    );
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":4,"wpr_body_font":first}),
    )
    .await
    .expect(409);
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":5,"wpr_body_font":first,"posts_per_page":0}),
    )
    .await
    .expect(400);
    assert_eq!(get(&s, &a, "settings").await["wpr_body_font"], 0);
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":5,"wpr_body_font":first,"wpr_heading_font":second}),
    )
    .await
    .expect(200);
    s.reset_server();
    let site = s.visit("/").await;
    assert!(site.expect(200).text().contains("/assets/site-style.css"));
    assert!(
        site.headers["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("font-src 'self'")
    );
    let css = s.visit("/assets/site-style.css").await.expect(200).text();
    assert_eq!(css.matches("@font-face").count(), 3);
    assert!(
        css.contains("WPR Inter") && css.contains("WPR Cardo") && css.contains("font-style:italic")
    );
    assert!(
        css.contains("url('/assets/native-fonts/inter-variable.woff2')") && !css.contains("https:")
    );
    let settings = get(&s, &a, "settings").await;
    assert_eq!(settings["wpr_fonts_version"], 6);
    assert_eq!(settings["wpr_body_font"], first);
    assert_eq!(settings["wpr_heading_font"], second);
    let family = format!("font-families/{first}");
    let face = format!("{family}/font-faces/{inter_id}");
    for resource in [&family, &face] {
        s.api(
            &a,
            "DELETE",
            &format!("{resource}?force=true&wpr_fonts_version=6"),
            Value::Null,
        )
        .await
        .expect(409);
    }
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":6,"wpr_heading_font":first}),
    )
    .await
    .expect(200);
    let css = s.visit("/assets/site-style.css").await.expect(200).text();
    assert_eq!(css.matches("@font-face").count(), 1);
    assert!(!css.contains("Cardo"));
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":7,"wpr_body_font":0,"wpr_heading_font":0}),
    )
    .await
    .expect(200);
    assert!(
        !s.visit("/assets/site-style.css")
            .await
            .expect(200)
            .text()
            .contains("@font-face")
    );
    for q in [
        "force=true",
        "wpr_fonts_version=8",
        "force=false&wpr_fonts_version=8",
    ] {
        s.api(&a, "DELETE", &format!("{face}?{q}"), Value::Null)
            .await
            .expect(400);
    }
    s.api(
        &a,
        "DELETE",
        &format!("{face}?force=true&wpr_fonts_version=7"),
        Value::Null,
    )
    .await
    .expect(409);
    s.api(
        &a,
        "DELETE",
        &format!("{face}?force=true&wpr_fonts_version=8"),
        Value::Null,
    )
    .await
    .expect(200);
    assert_eq!(get(&s, &a, &family).await["font_faces"], json!([]));
    let removed = s
        .api(
            &a,
            "DELETE",
            &format!("font-families/{second}?force=true&wpr_fonts_version=9"),
            Value::Null,
        )
        .await
        .expect(200)
        .json();
    assert_eq!(removed["previous"]["font_faces"], json!([italic, normal]));
    s.api(
        &a,
        "GET",
        &format!("font-families/{second}/font-faces"),
        Value::Null,
    )
    .await
    .expect(404);
    assert!(install(&s, &a, &cardo).await > normal);
}

#[tokio::test]
async fn only_exact_local_metadata_is_eligible_and_requests_never_load_supplied_sources() {
    let s = Site::new(true);
    let a = s.admin().await;
    let password = auth::random();
    s.api(&a,"POST","users",json!({"username":"writingdesk","roles":["editor"],"password":password,"email":"desk@example.test"})).await.expect(201);
    let editor = s.login("writingdesk", &password).await;
    for who in [&Client::default(), &editor] {
        let expected = if who.cookie.is_empty() { 401 } else { 403 };
        for path in [
            "font-collections",
            "font-collections/bundled",
            "font-families",
            "font-families/1",
            "font-families/1/font-faces",
            "font-families/1/font-faces/2",
        ] {
            s.api(who, "GET", path, Value::Null).await.expect(expected);
            let opt = s.api(who, "OPTIONS", path, Value::Null).await;
            assert!(!opt.expect(200).headers.contains_key("allow"));
        }
    }
    let (inter, variants) = catalog(&s, &a, 0).await;
    let (_, others) = catalog(&s, &a, 1).await;
    let request = json!({"font_family_settings":inter.to_string()});
    s.api(&editor, "POST", "font-families", request.clone())
        .await
        .expect(403);
    for body in [
        json!({}),
        json!({"font_family_settings":inter}),
        json!({"font_family_settings":"{}"}),
        json!({"theme_json_version":2,"font_family_settings":inter.to_string()}),
        json!({"font_family_settings":inter.to_string(),"files":["not accepted"]}),
    ] {
        s.api(&a, "POST", "font-families", body).await.expect(400);
    }
    let id = install(&s, &a, &inter).await;
    s.api(&a, "POST", "font-families", request)
        .await
        .expect(409);
    let path = format!("font-families/{id}/font-faces");
    let mut other = variants[0].clone();
    other["src"] = json!(["https://fonts.example.test/font.woff2"]);
    let mut invalid_style = variants[0].clone();
    invalid_style["fontWeight"] = json!("unsupported weight");
    for face in [other, invalid_style, others[0].clone()] {
        s.api(
            &a,
            "POST",
            &path,
            json!({"font_face_settings":face.to_string()}),
        )
        .await
        .expect(400);
    }
    assert_eq!(get(&s, &a, &path).await, json!([]));
    add(&s, &a, id, &variants[0]).await;
    s.api(
        &a,
        "POST",
        &path,
        json!({"font_face_settings":variants[0].to_string()}),
    )
    .await
    .expect(409);
    s.api(&a, "POST", "settings", json!({"wpr_body_font":id}))
        .await
        .expect(400);
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_body_font":id,"wpr_fonts_version":2}),
    )
    .await
    .expect(200);
    let stored = db::opt(&s.db(), "_wpr_font_library_v1", "").unwrap();
    assert!(!stored.contains(BASE) && !stored.contains("src") && !stored.contains("https:"));
    db::set(
        &s.db(),
        "_wpr_font_library_v1",
        &stored.replace("inter-variable.woff2", "unexpected-file.woff2"),
    )
    .unwrap();
    s.api(&a, "GET", "font-families", Value::Null)
        .await
        .expect(409);
    let css = s.visit("/assets/site-style.css").await.expect(200).text();
    assert!(!css.contains("@font-face"));
    assert!(s.visit("/").await.expect(200).text().contains("<html"));
}

#[tokio::test]
async fn a_site_never_activates_fonts_for_another_site_or_shadows_prior_extensions() {
    let s = Site::new(true);
    let a = s.admin().await;
    let (family, faces) = catalog(&s, &a, 0).await;
    let id = install(&s, &a, &family).await;
    add(&s, &a, id, &faces[0]).await;
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":2,"wpr_body_font":id}),
    )
    .await
    .expect(200);
    let mut data = Data::default();
    data.set("title", "Local site");
    data.set("user", "local");
    data.set("email", "local@example.test");
    let sub = db::site_path(s.temp.path(), "child").unwrap();
    db::install(&sub, &format!("{BASE}/sites/child"), &data, &auth::random()).unwrap();
    let stylesheet = "/sites/child/assets/site-style.css";
    assert!(
        !s.visit(stylesheet)
            .await
            .expect(200)
            .text()
            .contains("@font-face")
    );
    let child = db::open(&sub, false).unwrap();
    db::set(
        &child,
        "_wpr_font_library_v1",
        &db::opt(&s.db(), "_wpr_font_library_v1", "").unwrap(),
    )
    .unwrap();
    let css = s.visit(stylesheet).await.expect(200).text();
    assert!(css.contains("url('/sites/child/assets/native-fonts/inter-variable.woff2')"));
    s.visit("/sites/child/assets/native-fonts/inter-variable.woff2")
        .await
        .expect(200);
    for ep in ["font-collections", "font-families"] {
        db::set(&s.db(), "_wpr_plugins_v1", "[]").unwrap();
        let manifest = json!({"api_version":1,"id":"original","name":"Original","version":"1.0.0","post_types":{(ep):"Historical types"}});
        assert_eq!(
            extensions::install(&s.db(), &serde_json::to_vec(&manifest).unwrap())
                .unwrap_err()
                .0
                .as_u16(),
            409
        );
        for active in [false, true] {
            db::set(
                &s.db(),
                "_wpr_plugins_v1",
                &json!([{"active":active,"manifest":manifest}]).to_string(),
            )
            .unwrap();
            assert!(
                get(&s, &a, "settings")
                    .await
                    .get("wpr_fonts_version")
                    .is_none()
            );
            let routes = get(&s, &a, "?context=help").await;
            assert!(
                routes["routes"]
                    .get("/wp/v2/font-collections/(?P<slug>[a-z0-9-]+)")
                    .is_none()
            );
            assert_eq!(
                routes["routes"].get(format!("/wp/v2/{ep}")).is_some(),
                active
            );
            assert!(
                !s.visit("/assets/site-style.css")
                    .await
                    .expect(200)
                    .text()
                    .contains("@font-face")
            );
        }
    }
}

#[tokio::test]
async fn the_appearance_panel_can_install_a_whole_local_family_as_one_transaction() {
    let s = Site::new(true);
    let a = s.admin().await;
    let (cardo, variants) = catalog(&s, &a, 1).await;
    let body = json!({"font_family_settings":cardo.to_string(),"wpr_install_faces":true});
    s.api(&a, "POST", "font-families", body.clone())
        .await
        .expect(400);
    assert_eq!(get(&s, &a, "font-families").await, json!([]));
    let mut body = body;
    body["wpr_fonts_version"] = json!(0);
    let record = s
        .api(&a, "POST", "font-families", body.clone())
        .await
        .expect(201)
        .json();
    let id = record["id"].as_i64().unwrap();
    let version = record["wpr_fonts_version"].as_i64().unwrap();
    assert_eq!(
        record["font_faces"].as_array().unwrap().len(),
        variants.len()
    );
    let all = get(&s, &a, &format!("font-families/{id}/font-faces")).await;
    for (i, face) in all.as_array().unwrap().iter().enumerate() {
        assert_eq!(face["font_face_settings"], variants[i]);
    }
    s.api(&a, "POST", "font-families", body).await.expect(409);
    assert_eq!(get(&s, &a, "settings").await["wpr_body_font"], 0);
    s.api(
        &a,
        "POST",
        "settings",
        json!({"wpr_fonts_version":version,"wpr_body_font":id}),
    )
    .await
    .expect(200);
    let css = s.visit("/assets/site-style.css").await.expect(200).text();
    assert_eq!(css.matches("@font-face").count(), 3);
    assert_eq!(css.matches("font-weight:700").count(), 1);
    assert_eq!(css.matches("font-style:italic").count(), 1);
}
