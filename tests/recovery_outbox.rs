//! Recovery is completely local. Use disposable accounts and isolated folders.
mod common;
use common::{BASE, Client, Site};
use serde_json::{Value, json};
use std::{fs, path::Path};
use tempfile::{TempDir, tempdir};
use wordpress_rust::{accounts, auth, data::Data, db, web::App};

const LOST: &str = "/wp-login.php?action=lostpassword";
const POST: &[(&str, &str)] = &[
    ("content-type", "application/json"),
    ("x-forwarded-host", "ignored.example.test"),
];

fn capture(site: &mut Site) -> TempDir {
    let dir = tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }
    site.router = App::new(site.temp.path().to_owned(), BASE, None)
        .unwrap()
        .with_recovery_outbox(dir.path())
        .unwrap()
        .router();
    dir
}
fn count(path: &Path) -> usize {
    fs::read_dir(path).unwrap().count()
}
fn draft(dir: &TempDir) -> Value {
    assert_eq!(count(dir.path()), 1);
    let file = fs::read_dir(dir.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let name = file.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("reset-") && name.ends_with(".json") && !name.contains("admin"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o077, 0);
    }
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}
fn path(mail: &Value) -> &str {
    mail["reset_url"]
        .as_str()
        .unwrap()
        .strip_prefix(BASE)
        .unwrap()
}
async fn request(site: &Site, at: &str, who: &str) -> String {
    let form=json!({"user_login":who,"to":"ignored@example.test","redirect_to":"https://ignored.example.test/"}).to_string().into_bytes();
    let r = site
        .request(&Client::default(), "POST", at, POST, form)
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.headers["referrer-policy"], "no-referrer");
    assert!(!r.text().contains("key=") && !r.text().contains("@example.test"));
    r.text()
}

#[tokio::test]
async fn private_capture_is_opt_in_same_response_for_unknowns_one_draft_and_one_use() {
    let mut site = Site::new(true);
    let db = site.db();
    assert!(
        !request(&site, LOST, "admin")
            .await
            .contains("local reset draft")
    );
    let dir = capture(&mut site);
    let page = site.visit(LOST).await;
    assert!(page.expect(200).text().contains("name=\"user_login\""));
    assert_eq!(count(dir.path()), 0);
    let standard = request(&site, LOST, "unknown").await;
    assert!(standard.contains("If eligible"));
    assert_eq!(count(dir.path()), 0);
    let alias = "/wp-login.php?action=retrievepassword";
    assert_eq!(
        standard,
        request(&site, alias, " ADMIN@example.test ").await
    );
    assert_eq!(standard, request(&site, LOST, "admin").await);
    let mail = draft(&dir);
    assert_eq!(mail["to"], "admin@example.test");
    assert_eq!(mail["local_only"], true);
    assert_eq!(mail["subject"], "Reset your password");
    let url = path(&mail);
    let key = url
        .strip_prefix("/wp-login.php?action=rp&login=admin&key=")
        .unwrap();
    assert_eq!(key.len(), 64);
    let hash: String = db
        .query_row(
            "SELECT meta_value FROM wp_usermeta WHERE meta_key='_wpr_reset_hash'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hash, auth::digest(key));
    let now: i64 = db
        .query_row("SELECT unixepoch()", [], |r| r.get(0))
        .unwrap();
    assert!((850..=900).contains(&(mail["expires_unix"].as_i64().unwrap() - now)));
    assert_eq!(site.visit(url).await.status, 200);
    let password = auth::random();
    let data = json!({"login":"admin","key":key,"pass1":password,"pass2":password})
        .to_string()
        .into_bytes();
    let response = site
        .request(
            &Client::default(),
            "POST",
            "/wp-login.php?action=resetpass",
            POST,
            data,
        )
        .await;
    assert_eq!(response.status, 303);
    assert_eq!(site.visit(url).await.status, 403);
    let _ = site.login("admin", &password).await;
}

#[tokio::test]
async fn the_operator_keeps_priority_and_changing_the_address_voids_earlier_links() {
    let mut site = Site::new(true);
    let dir = capture(&mut site);
    let db = site.db();
    let admin = site.admin().await;
    let secret = accounts::issue_reset(&db, "admin").unwrap();
    request(&site, LOST, "admin").await;
    assert_eq!(count(dir.path()), 0);
    let url = format!("/wp-login.php?action=rp&login=admin&key={secret}");
    assert_eq!(site.visit(&url).await.status, 200);
    site.api(
        &admin,
        "POST",
        "users/me",
        json!({"email":"updated@example.test","current_password":site.password}),
    )
    .await
    .expect(200);
    assert_eq!(site.visit(&url).await.status, 403);
    request(&site, LOST, "admin@example.test").await;
    assert_eq!(count(dir.path()), 0);
    request(&site, LOST, "admin").await;
    let mail = draft(&dir);
    assert_eq!(mail["to"], "updated@example.test");
    assert_eq!(site.visit(path(&mail)).await.status, 200);
    let replacement = accounts::issue_reset(&db, "admin").unwrap();
    assert!(!path(&mail).ends_with(&replacement));
    assert_eq!(site.visit(path(&mail)).await.status, 403);
}

#[tokio::test]
async fn reserved_identities_ambiguity_and_folder_limits_do_not_create_new_tokens() {
    let mut site = Site::new(true);
    let dir = capture(&mut site);
    let db = site.db();
    db.execute_batch("INSERT INTO wp_users(user_login,user_pass,user_email,user_nicename,display_name,role)
        VALUES('author','!disabled-wxr','import@example.test','old','Old','subscriber');
        INSERT INTO wp_users(user_login,user_pass,user_email,user_nicename,display_name,role)
        SELECT 'admin@example.test',user_pass,'alias@example.test','another','Another','subscriber' FROM wp_users WHERE ID=1;
        INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(1,'_wpr_network_operator','1');").unwrap();
    let public = request(&site, LOST, "").await;
    for who in [
        "admin",
        "admin@example.test",
        "author",
        "import@example.test",
    ] {
        assert_eq!(public, request(&site, LOST, who).await);
    }
    assert_eq!(count(dir.path()), 0);
    for i in 0..64 {
        fs::write(dir.path().join(format!("placeholder{i}")), []).unwrap();
    }
    assert_eq!(public, request(&site, LOST, "alias@example.test").await);
    assert_eq!(count(dir.path()), 64);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM wp_usermeta WHERE meta_key='_wpr_reset_hash'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn subsite_links_are_bound_to_the_site_and_disabled_for_archive() {
    let mut site = Site::new(true);
    let dir = capture(&mut site);
    let mut opts = Data::default();
    opts.set("title", "Subsite");
    opts.set("language", "ja");
    opts.set("user", "admin");
    opts.set("email", "sub@example.test");
    opts.set("empty", true);
    let target = db::site_path(site.temp.path(), "journal").unwrap();
    db::install(
        &target,
        &format!("{BASE}/sites/journal"),
        &opts,
        &auth::random(),
    )
    .unwrap();
    let form = format!("/sites/journal{LOST}");
    let html = site.visit(&form).await.expect(200).text();
    assert!(html.contains("再設定をリクエスト") && html.contains(&form));
    assert!(
        request(&site, &form, "admin")
            .await
            .contains("メールは送信されません")
    );
    let mail = draft(&dir);
    assert_eq!(mail["subject"], "パスワードの再設定");
    assert_eq!(mail["to"], "sub@example.test");
    let url = path(&mail);
    assert_eq!(site.visit(url).await.status, 200);
    assert_eq!(
        site.visit(url.strip_prefix("/sites/journal").unwrap())
            .await
            .status,
        403
    );
    let db = db::open(&target, false).unwrap();
    db::set(&db, "_wpr_network_archived", "1").unwrap();
    assert_eq!(site.visit(&form).await.status, 410);
}

#[test]
fn the_outbox_must_be_separate_existing_local_storage() {
    let site = Site::new(true);
    let app = App::new(site.temp.path().to_owned(), BASE, None).unwrap();
    let inner = site.temp.path().join("outbox");
    fs::create_dir(&inner).unwrap();
    for path in [
        site.temp.path(),
        inner.as_path(),
        Path::new("relative"),
        &site.temp.path().join("absent"),
    ] {
        assert!(app.clone().with_recovery_outbox(path).is_err());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let other = tempdir().unwrap();
        fs::set_permissions(other.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(app.clone().with_recovery_outbox(other.path()).is_err());
        fs::set_permissions(other.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let alias = site.temp.path().join("alias");
        symlink(other.path(), &alias).unwrap();
        assert!(app.with_recovery_outbox(&alias).is_err());
    }
}

#[tokio::test]
async fn simultaneous_requests_share_one_draft_and_a_failed_write_is_retryable() {
    let mut site = Site::new(true);
    let dir = capture(&mut site);
    let db = site.db();
    db.execute_batch("CREATE TRIGGER fixture_before_until BEFORE INSERT ON wp_usermeta WHEN NEW.meta_key='_wpr_reset_until'
        BEGIN SELECT RAISE(ABORT,'synthetic interruption'); END;").unwrap();
    let page = request(&site, LOST, "admin").await;
    assert_eq!(count(dir.path()), 0);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM wp_usermeta WHERE meta_key='_wpr_reset_hash'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    db.execute("DROP TRIGGER fixture_before_until", []).unwrap();
    let (a, b) = tokio::join!(
        request(&site, LOST, "admin"),
        request(&site, LOST, "admin@example.test")
    );
    assert_eq!(a, page);
    assert_eq!(b, page);
    let mail = draft(&dir);
    assert_eq!(site.visit(path(&mail)).await.status, 200);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM wp_usermeta WHERE meta_key='_wpr_reset_hash'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[tokio::test]
async fn active_capture_limit_is_per_site_and_drops_expired_keys_from_the_count() {
    let mut site = Site::new(true);
    let dir = capture(&mut site);
    let db = site.db();
    for n in 0..12 {
        let login = format!("reader{n}");
        db.execute(
            "INSERT INTO wp_users(user_login,user_pass,user_email,user_nicename,display_name,role)
            SELECT ?1,user_pass,?1||'@example.test',?1,?1,'subscriber' FROM wp_users WHERE ID=1",
            [&login],
        )
        .unwrap();
        accounts::issue_reset(&db, &login).unwrap();
    }
    let page = request(&site, LOST, "admin").await;
    assert_eq!(count(dir.path()), 0);
    db.execute(
        "UPDATE wp_usermeta SET meta_value='0' WHERE user_id=2 AND meta_key='_wpr_reset_until'",
        [],
    )
    .unwrap();
    assert_eq!(page, request(&site, LOST, "admin").await);
    assert_eq!(draft(&dir)["to"], "admin@example.test");
}
