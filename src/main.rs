use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
    time::Duration,
};
use wordpress_rust::{
    data::Data,
    db,
    error::{Fault, Result},
    network::site_url,
    web::App,
};

const HELP: &str = "wordpress-rust [serve|install|site-list|network SUBCOMMAND|cron|check|site-health [--strict]|upgrade-db NEW_BACKUP_FILE|user SUBCOMMAND|plugin SUBCOMMAND|theme SUBCOMMAND|backup TARGET|export FILE|export-bundle NEW_DIR|verify-bundle DIR|import-bundle DIR [--dry-run]|import-mysql FILE [--prefix wp_] [--source-url URL | --blog-id N [--apply-blog PLAN_SHA256]] [--source-permalinks] [--uploads DIR] [--settings] [--dry-run]|import FILE [--dry-run] [--uploads DIR]|help]
Offline: version | package-runtime NEW_DIR | verify-runtime DIR
Network membership: network member list SITE | grant SITE PRIMARY_LOGIN ROLE | revoke SITE LOGIN
Network drill: network restore BACKUP_DIR NEW_CONTAINER [--dry-run | --apply PLAN_SHA256]
Network jobs: network cron [--dry-run | --run]
Network plugins: network plugin activate|deactivate ID --operator ADMIN_ID [--dry-run | --apply PLAN_SHA256 --accept-visibility-change]
Recovery: verify-backup FILE [--expect SHA256] | restore-backup FILE NEW_DATA_DIR [--dry-run | --apply PLAN_SHA256]
Themes: theme convert SOURCE [NEW_DIRECTORY] [--starter-patterns] [--starter-images] [--dry-run] | theme images SLUG SOURCE --author ADMIN_ID [--dry-run | --apply PLAN_SHA256] | theme review FILE | theme install FILE [--expect-revision SHA256] [--replace] | theme activate SLUG [--expect-revision SHA256] | theme history SLUG | theme rollback SLUG [--expect-revision SHA256 --restore-revision SHA256]
Native plugins: plugin list | plugin install FILE.json | plugin activate ID | plugin deactivate ID | plugin history ID | plugin update ID FILE.json [--dry-run | --apply PLAN_SHA256] | plugin rollback ID [--dry-run | --apply PLAN_SHA256]
Authors: user imported-authors SOURCE_URL | user reassign-import SOURCE_URL FROM_ID TO_ID [--include-nonpublic] [--dry-run | --apply PLAN_SHA256]
WXR split export: join-wxr NEW.xml PART1 PART2 [PART...] [--dry-run | --apply PLAN_SHA256]
Source: mysql-capture-query [--prefix wp_] (prints read-only SQL; does not connect)
Inventory: plugin-inventory wxr FILE [--check-blocks MANIFEST.json] | plugin-inventory mysql FILE [--prefix wp_] [--check-blocks MANIFEST.json]
Compare: audit-import wxr FILE [--uploads DIR] [--public-paths [--old-slugs]] [--strict] | audit-import mysql FILE [--prefix wp_] [--source-url URL | --blog-id N] [--source-permalinks] [--settings] [--uploads DIR] [--public-paths [--old-slugs]] [--strict]
Later replies: import-comments wxr|mysql FILE [--prefix wp_] [--source-url URL | --blog-id N] [--dry-run | --apply PLAN_SHA256]
Old paths: import-redirects wxr|mysql FILE [--prefix wp_] [--source-url URL | --blog-id N] [--old-slugs] [--remove] [--dry-run | --apply PLAN_SHA256]
Confirmed requests: privacy requests --operator ADMIN_ID
Privacy: privacy export USER_ID --operator ADMIN_ID NEW_DIRECTORY [--zip] [--request REQUEST_ID] [--dry-run | --apply PLAN_SHA256]
Comment identity: privacy anonymize-comments USER_ID --operator ADMIN_ID [--request REQUEST_ID] [--dry-run | --apply PLAN_SHA256]
Guest comments (private JSON on stdin): privacy export-guest --operator ADMIN_ID NEW_DIRECTORY [--zip] [--dry-run | --verified --apply PLAN_SHA256]
Guest identities (private JSON on stdin): privacy anonymize-guest --operator ADMIN_ID [--dry-run | --verified --apply PLAN_SHA256]
Pattern files: pattern export ID NEW_FILE.json | pattern import FILE.json --author ADMIN_ID [--dry-run | --apply PLAN_SHA256]
Widget drafts: import-widgets FILE --author ADMIN_ID [--prefix wp_] [--dry-run | --apply SHA256 [--allow-partial]]
wordpress-rust reconcile-attachments DIR [--prepare SOURCE_URL | --dry-run | --apply MANIFEST_SHA256]
Configuration: WP_DATA_DIR (var), WP_LISTEN (127.0.0.1:8787), WP_ORIGIN (http://127.0.0.1:8787).
Installation: set WP_TITLE, WP_ADMIN_USER, WP_ADMIN_EMAIL and WP_ADMIN_PASSWORD.
Optional: WP_LANGUAGE=en_US or ja, WP_SITE=slug for an isolated /sites/slug/ site, WP_EMPTY=1 for no samples.
Optional for serve only: WP_RECOVERY_OUTBOX, absolute private test directory for local reset drafts. No email delivery.
A first-install form is available only when WP_SETUP_KEY is set (minimum 32 bytes).";
fn var(k: &str, default: &str) -> String {
    env::var(k).unwrap_or_else(|_| default.to_owned())
}
fn check(path: &Path) -> Result<()> {
    let db = db::open(path, false)?;
    let answer: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if answer != "ok" || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(Fault::conflict("Database consistency check failed."));
    }
    println!("Database OK");
    Ok(())
}
async fn serve(app: App, listen: SocketAddr) -> Result<()> {
    if !listen.ip().is_loopback() {
        return Err(Fault::bad(
            "Only loopback listeners are supported. Use a separately configured reverse proxy.",
        ));
    }
    let socket = tokio::net::TcpListener::bind(listen).await?;
    let root = app.root.clone();
    let origin = app.origin.clone();
    let run = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let root = root.clone();
            let origin = origin.clone();
            match tokio::task::spawn_blocking(move || {
                wordpress_rust::network::scheduled(&root, &origin)
            })
            .await
            {
                Ok(Ok(())) => {}
                Ok(Err(_)) => eprintln!("Scheduled job incomplete. Check network cron --dry-run."),
                Err(_) => eprintln!("Scheduled worker stopped before completion."),
            }
        }
    });
    println!(
        "Listening on http://{}; public origin {}",
        socket.local_addr()?,
        app.origin
    );
    axum::serve(socket, app.router())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    run.abort();
    Ok(())
}
async fn execute() -> Result<()> {
    let mut args = env::args().skip(1).peekable();
    let command = args.next().unwrap_or_else(|| "serve".into());
    if matches!(command.as_str(), "help" | "-h" | "--help") {
        println!("{HELP}");
        return Ok(());
    }
    if matches!(command.as_str(), "verify-backup" | "restore-backup") {
        return wordpress_rust::snapshot::offline(&command, &args.collect::<Vec<_>>());
    }
    if command == "join-wxr" {
        return wordpress_rust::wxr::join::command(&args.collect::<Vec<_>>());
    }
    if command == "mysql-capture-query" {
        print!(
            "{}",
            wordpress_rust::mysql::capture_query(&args.collect::<Vec<_>>())?
        );
        return Ok(());
    }
    if command == "plugin-inventory" {
        return wordpress_rust::plugin_inventory::command(&args.collect::<Vec<_>>());
    }
    if command == "verify-bundle" {
        let dir = args
            .next()
            .ok_or_else(|| Fault::bad("Use verify-bundle DIR."))?;
        if args.next().is_some() {
            return Err(Fault::bad("Use verify-bundle DIR."));
        }
        let report = wordpress_rust::wxr::verify_bundle(Path::new(&dir))?;
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(Fault::internal)?
        );
        return Ok(());
    }
    if command == "theme" && args.peek().is_some_and(|x| x == "convert") {
        args.next();
        return wordpress_rust::theme_convert::command(&args.collect::<Vec<_>>());
    }
    if command == "theme" && args.peek().is_some_and(|x| x == "review") {
        args.next();
        let file = args
            .next()
            .ok_or_else(|| Fault::bad("Use theme review FILE."))?;
        if args.next().is_some() {
            return Err(Fault::bad("Use theme review FILE."));
        }
        let package = wordpress_rust::themes::Package::from_review_file(Path::new(&file))?;
        println!(
            "{}",
            serde_json::to_string_pretty(&package.review()?).map_err(Fault::internal)?
        );
        return Ok(());
    }
    if command == "theme" && args.peek().is_some_and(|x| x == "check") {
        args.next();
        let file = args
            .next()
            .ok_or_else(|| Fault::bad("Use theme check FILE."))?;
        if args.next().is_some() {
            return Err(Fault::bad("Use theme check FILE."));
        }
        let pkg = wordpress_rust::themes::Package::from_file(Path::new(&file))?;
        println!("Valid v1 package {} {}", pkg.slug, pkg.version);
        return Ok(());
    }
    if matches!(
        command.as_str(),
        "version" | "--version" | "-V" | "package-runtime" | "verify-runtime"
    ) {
        return wordpress_rust::runtime::command(&command, &args.collect::<Vec<_>>());
    }
    let root = PathBuf::from(var("WP_DATA_DIR", "var"));
    let listen: SocketAddr = var("WP_LISTEN", "127.0.0.1:8787")
        .parse()
        .map_err(|_| Fault::bad("Invalid WP_LISTEN."))?;
    let origin = var("WP_ORIGIN", &format!("http://{listen}"));
    let app = App::new(root.clone(), &origin, env::var("WP_SETUP_KEY").ok())?;
    let key = var("WP_SITE", "");
    let path = db::site_path(&root, &key)?;
    let url = site_url(&app.origin, &key);
    match command.as_str() {
        "serve" => {
            let app = match env::var_os("WP_RECOVERY_OUTBOX") {
                Some(path) => app.with_recovery_outbox(std::path::Path::new(&path))?,
                None => app,
            };
            serve(app, listen).await?;
        }
        "install" => {
            let mut d = Data::default();
            d.set("title", var("WP_TITLE", "My site"));
            d.set("user", var("WP_ADMIN_USER", "admin"));
            d.set("email", var("WP_ADMIN_EMAIL", ""));
            d.set("empty", var("WP_EMPTY", "0"));
            d.set("language", var("WP_LANGUAGE", "en_US"));
            db::install(&path, &url, &d, &var("WP_ADMIN_PASSWORD", ""))?;
            println!("Installed {url}/")
        }
        "network" => {
            if !key.is_empty() {
                return Err(Fault::bad("Clear WP_SITE before using network commands."));
            }
            wordpress_rust::network::command(&root, &app.origin, &args.collect::<Vec<_>>())?
        }
        "site-list" => {
            for (name, path) in db::all_sites(&root)? {
                let db = db::open(&path, false)?;
                println!(
                    "{}\t{}",
                    site_url(&app.origin, &name),
                    db::opt(&db, "blogname", "")?
                )
            }
        }
        "cron" => println!(
            "Published {} scheduled posts.",
            db::cron(&db::open(&path, false)?)?
        ),
        "user" => wordpress_rust::accounts::command(
            &db::open(&path, false)?,
            &url,
            &args.collect::<Vec<_>>(),
        )?,
        "plugin" => wordpress_rust::extensions::command(
            &db::open(&path, false)?,
            &args.collect::<Vec<_>>(),
        )?,
        "theme" => {
            wordpress_rust::themes::command(&db::open(&path, false)?, &args.collect::<Vec<_>>())?
        }
        "export-bundle" => {
            let dir = args
                .next()
                .ok_or_else(|| Fault::bad("Use export-bundle NEW_DIR."))?;
            if args.next().is_some() {
                return Err(Fault::bad("Use export-bundle NEW_DIR."));
            }
            let report = wordpress_rust::wxr::export_bundle(
                &db::open(&path, false)?,
                &url,
                Path::new(&dir),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(Fault::internal)?
            );
        }
        "import-bundle" => {
            let usage = "Use import-bundle DIR [--dry-run].";
            let dir = args.next().ok_or_else(|| Fault::bad(usage))?;
            let dry = match args.next().as_deref() {
                None => false,
                Some("--dry-run") => true,
                _ => return Err(Fault::bad(usage)),
            };
            if args.next().is_some() {
                return Err(Fault::bad(usage));
            }
            let report = wordpress_rust::wxr::import_bundle(
                &db::open(&path, false)?,
                &url,
                Path::new(&dir),
                dry,
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(Fault::internal)?
            );
        }
        "reconcile-attachments" => wordpress_rust::attachment_recovery::command(
            &db::open(&path, false)?,
            &args.collect::<Vec<_>>(),
        )?,
        "export" => {
            let out = args.next().ok_or_else(|| Fault::bad("Use export FILE."))?;
            if args.next().is_some() {
                return Err(Fault::bad("Unexpected export argument."));
            }
            wordpress_rust::wxr::export_file(&db::open(&path, false)?, &url, Path::new(&out))?;
            println!("WXR 1.2 exported (content only, not a database backup).");
        }
        "audit-import" => {
            wordpress_rust::wxr::audit::command(&path, &url, &args.collect::<Vec<_>>())?
        }
        "import-comments" => wordpress_rust::wxr::discussion::command(
            &db::open(&path, false)?,
            &url,
            &args.collect::<Vec<_>>(),
        )?,
        "import-redirects" => wordpress_rust::legacy_links::command(
            &db::open(&path, false)?,
            &url,
            &root,
            &args.collect::<Vec<_>>(),
        )?,
        "privacy" => wordpress_rust::users::privacy::command(
            db::open(&path, false)?,
            &url,
            &root,
            &args.collect::<Vec<_>>(),
        )?,
        "pattern" => wordpress_rust::pattern_files::command(
            &db::open(&path, false)?,
            &url,
            &root,
            &args.collect::<Vec<_>>(),
        )?,
        "import-widgets" => wordpress_rust::mysql::widgets::command(
            &db::open(&path, false)?,
            &url,
            &root,
            &args.collect::<Vec<_>>(),
        )?,
        "import-mysql" => wordpress_rust::mysql::command(
            &db::open(&path, false)?,
            &url,
            &args.collect::<Vec<_>>(),
        )?,
        "import" => {
            let file = args
                .next()
                .ok_or_else(|| Fault::bad("Use import FILE [--dry-run] [--uploads DIR]."))?;
            let mut dry = false;
            let mut uploads = None;
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--dry-run" => dry = true,
                    "--uploads" => {
                        uploads = Some(PathBuf::from(
                            args.next()
                                .ok_or_else(|| Fault::bad("Expected uploads directory."))?,
                        ))
                    }
                    _ => return Err(Fault::bad("Unknown import flag.")),
                }
            }
            let report = wordpress_rust::wxr::read_file(
                &db::open(&path, false)?,
                &url,
                Path::new(&file),
                uploads.as_deref(),
                dry,
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(Fault::internal)?
            );
        }
        "upgrade-db" => {
            let backup = args
                .next()
                .ok_or_else(|| Fault::bad("Expected a new pre-upgrade backup path."))?;
            if args.next().is_some() {
                return Err(Fault::bad("Unexpected upgrade argument."));
            }
            db::upgrade(&path, Path::new(&backup))?;
            check(&path)?;
            println!(
                "Schema upgraded to version {}. Keep the verified prior database private.",
                db::SCHEMA_VERSION
            );
        }
        "check" => check(&path)?,
        "site-health" => wordpress_rust::health::command(
            db::open(&path, false)?,
            &url,
            &args.collect::<Vec<_>>(),
        )?,
        "backup" => wordpress_rust::snapshot::backup(&path, &args.collect::<Vec<_>>())?,
        _ => return Err(Fault::bad(HELP)),
    }
    Ok(())
}
#[tokio::main(worker_threads = 2)]
async fn main() {
    if let Err(e) = execute().await {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
