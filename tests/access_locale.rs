mod common;
use common::{BASE, Client, Site};
use serde_json::json;
use std::process::Command;
use wordpress_rust::{accounts, auth, data::Data, db, web::App};

const HTML: &[(&str, &str)] = &[
    ("accept", "text/html,application/xhtml+xml"),
    ("content-type", "application/x-www-form-urlencoded"),
];

fn fields(values: &[(&str, &str)]) -> Vec<u8> {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(values.iter().copied())
        .finish()
        .into_bytes()
}

#[tokio::test]
async fn first_install_form_persists_selected_site_language_only_after_valid_setup() {
    let temp = tempfile::tempdir().unwrap();
    let key = auth::random();
    let router = App::new(temp.path().to_owned(), BASE, Some(key.clone()))
        .unwrap()
        .router();
    let s = Site {
        temp,
        router,
        password: auth::random(),
    };
    let form = s.visit("/wp-admin/install.php?language=ja").await;
    let body = form.expect(200).text();
    for pattern in [
        "<html lang=\"ja\"",
        "サイトのセットアップ",
        "type=\"hidden\" name=\"language\" value=\"ja\"",
        "name=\"setup_key\"",
        "name=\"language\"",
    ] {
        assert!(body.contains(pattern), "{pattern}");
    }
    assert!(!body.contains(&key));
    let install = |secret: &str, language: &str| {
        fields(&[
            ("setup_key", secret),
            ("title", "新しいサイト"),
            ("language", language),
            ("user", "admin"),
            ("email", "a@example.test"),
            ("password", &s.password),
        ])
    };
    let guest = Client::default();
    for (body, expected) in [
        (install("invalid", "ja"), 403),
        (install(&key, "fr_FR"), 400),
    ] {
        let response = s
            .request(&guest, "POST", "/wp-admin/install.php", HTML, body)
            .await;
        let html = response.expect(expected).text();
        assert!(html.contains("role=\"alert\""));
        assert!(!html.contains(&key) && !html.contains(&s.password));
        assert!(!s.temp.path().join("main.sqlite").exists());
    }
    let response = s
        .request(
            &guest,
            "POST",
            "/wp-admin/install.php",
            HTML,
            install(&key, "ja"),
        )
        .await;
    assert_eq!(response.expect(303).headers["location"], "/wp-login.php");
    assert_eq!(db::opt(&s.db(), "WPLANG", "").unwrap(), "ja");
    let login = s.visit("/wp-login.php").await;
    assert_eq!(login.expect(200).headers["content-language"], "ja");
    assert!(login.text().contains("ユーザー名またはメールアドレス"));
    let admin = s.admin().await;
    let ui = s.request(&admin, "GET", "/wp-admin/", HTML, vec![]).await;
    assert!(ui.expect(200).text().contains("lang=\"ja\""));
}

#[test]
fn local_cli_accepts_japanese_and_rejects_unknown_languages_before_creating_a_site() {
    let temp = tempfile::tempdir().unwrap();
    let install = |language: &str| {
        Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
            .arg("install")
            .env("WP_ORIGIN", BASE)
            .env("WP_DATA_DIR", temp.path())
            .env("WP_SITE", "")
            .env("WP_LANGUAGE", language)
            .env("WP_ADMIN_USER", "operator")
            .env("WP_ADMIN_PASSWORD", auth::random())
            .env("WP_ADMIN_EMAIL", "operator@example.test")
            .env("WP_TITLE", "日記")
            .output()
            .unwrap()
    };
    let file = temp.path().join("main.sqlite");
    assert!(!install("other").status.success());
    assert!(!file.exists());
    assert!(install("ja").status.success());
    let db = db::open(&file, false).unwrap();
    assert_eq!(db::opt(&db, "WPLANG", "").unwrap(), "ja");
}

#[tokio::test]
async fn language_switch_keeps_local_return_and_separates_session_profile_and_site_language() {
    let s = Site::new(false);
    let screen = s.visit("/wp-login.php?wpr_return=1&wp_lang=ja").await;
    let html = screen.expect(200).text();
    assert!(
        html.contains("name=\"wp_lang\"")
            && html.contains("日本語")
            && html.contains("ログイン状態を保存する")
    );
    assert!(html.contains("name=\"wpr_return\" value=\"1\""));
    let preference = screen.headers["set-cookie"].to_str().unwrap();
    assert!(preference.starts_with("wp_lang=ja; Path=/wp-login.php; HttpOnly; SameSite=Lax"));
    assert!(!preference.contains("Max-Age"));
    let guest = Client {
        cookie: "wp_lang=ja".into(),
        ..Client::default()
    };
    let forgotten = s
        .request(
            &guest,
            "GET",
            "/wp-login.php?action=lostpassword",
            HTML,
            vec![],
        )
        .await;
    assert!(
        forgotten
            .expect(200)
            .text()
            .contains("メールは送信されません")
    );
    assert_eq!(forgotten.headers["referrer-policy"], "no-referrer");
    let en = s
        .request(&guest, "GET", "/wp-login.php?wp_lang=en_US", HTML, vec![])
        .await;
    assert!(en.expect(200).text().contains("Username or email"));
    assert_eq!(en.headers["content-language"], "en");
    let invalid = s
        .request(
            &guest,
            "GET",
            "/wp-login.php?wp_lang=not_supported",
            HTML,
            vec![],
        )
        .await;
    assert_eq!(invalid.expect(200).headers["content-language"], "ja");
    assert!(!invalid.headers.contains_key("set-cookie"));
    let payload = fields(&[("log", "admin"), ("pwd", &s.password), ("wpr_return", "1")]);
    let login = s
        .request(&guest, "POST", "/wp-login.php", HTML, payload)
        .await;
    assert_eq!(login.expect(303).headers["location"], "/?p=1");
    assert!(
        login.headers["set-cookie"]
            .to_str()
            .unwrap()
            .starts_with("wpr_session=")
    );
    assert_eq!(db::opt(&s.db(), "WPLANG", "").unwrap(), "en_US");
    let admin = s.admin().await;
    let route = s
        .request(
            &admin,
            "GET",
            "/wp-login.php?action=logout&wp_lang=ja",
            HTML,
            vec![],
        )
        .await;
    assert!(route.expect(200).text().contains("ログアウトする"));
    let dashboard = s.request(&admin, "GET", "/wp-admin/", HTML, vec![]).await;
    assert!(dashboard.expect(200).text().contains("lang=\"en\""));
}

#[tokio::test]
async fn registration_reset_and_browser_errors_never_replay_entered_fields_into_a_language_selector()
 {
    let s = Site::new(true);
    let admin = s.admin().await;
    s.api(
        &admin,
        "POST",
        "settings",
        json!({"language":"ja","users_can_register":true}),
    )
    .await
    .expect(200);
    let guest = Client::default();
    let registration = s.visit("/wp-login.php?action=register").await;
    assert!(registration.expect(200).text().contains("アカウントを作成"));
    let form = fields(&[("log", "admin"), ("pwd", "synthetic-invalid-input")]);
    let failure = s
        .request(&guest, "POST", "/wp-login.php", HTML, form.clone())
        .await;
    let html = failure.expect(401).text();
    assert!(
        html.contains("ログインできません")
            && html.contains("role=\"alert\"")
            && !html.contains("synthetic-invalid-input")
    );
    let machine = s
        .request(
            &guest,
            "POST",
            "/wp-login.php",
            &[("content-type", "application/x-www-form-urlencoded")],
            form,
        )
        .await;
    assert_eq!(machine.expect(401).json()["code"], "rest_not_logged_in");
    let key = accounts::issue_reset(&s.db(), "admin").unwrap();
    let route = format!("/wp-login.php?action=rp&login=admin&key={key}");
    let reset = s.visit(&route).await;
    assert_eq!(reset.expect(200).headers["referrer-policy"], "no-referrer");
    let body = reset.text();
    assert!(body.contains("新しいパスワード") && !body.contains("language-switcher"));
    assert_eq!(body.matches(&key).count(), 1);
    let mismatch = fields(&[
        ("login", "admin"),
        ("key", &key),
        ("pass1", "sample-first-value"),
        ("pass2", "sample-second-value"),
    ]);
    let retry = s
        .request(
            &guest,
            "POST",
            "/wp-login.php?action=resetpass",
            HTML,
            mismatch,
        )
        .await;
    let body = retry.expect(400).text();
    assert!(
        body.contains("同じパスワード")
            && !body.contains(&key)
            && !body.contains("sample-first-value")
    );
    let password = auth::random();
    let recovery = fields(&[
        ("login", "admin"),
        ("key", &key),
        ("pass1", &password),
        ("pass2", &password),
    ]);
    let done = s
        .request(
            &guest,
            "POST",
            "/wp-login.php?action=resetpass",
            HTML,
            recovery,
        )
        .await;
    assert_eq!(
        done.expect(303).headers["location"],
        "/wp-login.php?reset=success"
    );
    let invalid = s.request(&guest, "GET", &route, HTML, vec![]).await;
    assert!(invalid.expect(403).text().contains("有効期限") && !invalid.text().contains(&key));
    assert!(
        s.visit("/wp-login.php?reset=success")
            .await
            .expect(200)
            .text()
            .contains("新しいパスワードでログイン")
    );
}

#[tokio::test]
async fn subsite_language_cookie_and_form_actions_are_scoped_to_the_subsite_login() {
    let s = Site::new(true);
    let path = db::site_path(s.temp.path(), "journal").unwrap();
    let mut opts = Data::default();
    opts.set("user", "owner");
    opts.set("title", "Journal");
    opts.set("email", "owner@example.test");
    opts.set("language", "ja");
    db::install(&path, &format!("{BASE}/sites/journal"), &opts, &s.password).unwrap();
    let sub = s.visit("/sites/journal/wp-login.php?wp_lang=en_US").await;
    assert!(
        sub.expect(200).headers["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Path=/sites/journal/wp-login.php;")
    );
    assert_eq!(
        sub.text()
            .matches("action=\"/sites/journal/wp-login.php\"")
            .count(),
        2
    );
    assert!(
        s.visit("/sites/journal/wp-login.php")
            .await
            .expect(200)
            .text()
            .contains("ログイン")
    );
    assert!(
        s.visit("/wp-login.php")
            .await
            .expect(200)
            .text()
            .contains("Welcome back")
    );
}
