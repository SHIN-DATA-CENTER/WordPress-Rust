//! Starts the actual CLI binary against a temporary directory, never an existing site.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use tempfile::tempdir;

fn cmd(dir: &Path) -> Command {
    let exe = format!("wordpress-rust{}", std::env::consts::EXE_SUFFIX);
    let mut c = Command::new(dir.join("runtime").join(exe));
    c.current_dir(dir)
        .env("PATH", "")
        .env("WP_DATA_DIR", dir.join("data"))
        .env("WP_ORIGIN", "http://127.0.0.1:8787")
        .env("WP_LISTEN", "127.0.0.1:0")
        .env_remove("WP_RECOVERY_OUTBOX")
        .env_remove("WP_SETUP_KEY")
        .env_remove("WP_ADMIN_PASSWORD")
        .env_remove("WP_SITE")
        .env_remove("WP_EMPTY");
    c
}
struct Live {
    child: Child,
    addr: String,
}
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Live {
    fn start(dir: &Path) -> Self {
        Self::serve(&mut cmd(dir))
    }
    fn serve(command: &mut Command) -> Self {
        let child = command.arg("serve").stdout(Stdio::piped()).spawn().unwrap();
        let mut live = Self {
            child,
            addr: String::new(),
        };
        let mut line = String::new();
        BufReader::new(live.child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        live.addr = line
            .strip_prefix("Listening on http://")
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .into();
        assert!(live.addr.starts_with("127.0.0.1:"));
        live
    }
    fn request(&self, verb: &str, path: &str, headers: &str, body: &str) -> (String, String) {
        let mut stream = TcpStream::connect(&self.addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(25)))
            .unwrap();
        write!(stream,"{verb} {path} HTTP/1.1\r\nHost: 127.0.0.1:8787\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}",body.len()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        (head.into(), body.into())
    }
}
#[test]
fn real_cli_install_login_publish_restart_and_backup() {
    let tmp = tempdir().unwrap();
    // The executable was built by this very test run. Verify the generated package
    // with the original trusted artifact before running outside the source checkout.
    for action in ["package-runtime", "verify-runtime"] {
        let result = Command::new(env!("CARGO_BIN_EXE_wordpress-rust"))
            .current_dir(tmp.path())
            .args([action, "runtime"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let pass = wordpress_rust::auth::random();
    let install = || {
        cmd(tmp.path())
            .arg("install")
            .env("WP_EMPTY", "1")
            .env("WP_TITLE", "Journal")
            .env("WP_ADMIN_USER", "writer")
            .env("WP_ADMIN_EMAIL", "writer@example.test")
            .env("WP_ADMIN_PASSWORD", &pass)
            .output()
            .unwrap()
    };
    let result = install();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        !install().status.success(),
        "A second install must not overwrite the site"
    );
    let server = Live::start(tmp.path());
    let (h, b) = server.request("GET", "/", "", "");
    assert!(
        h.starts_with("HTTP/1.1 200") && b.contains("Journal"),
        "{h} {b}"
    );
    let (h, b) = server.request(
        "POST",
        "/wp-login.php",
        "Content-Type: application/x-www-form-urlencoded\r\n",
        &format!("log=writer&pwd={pass}"),
    );
    assert!(h.starts_with("HTTP/1.1 303"), "{b}");
    let cookie = h
        .lines()
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"));
    let auth = format!("Cookie: {}\r\n", cookie.split(';').next().unwrap());
    let (h, b) = server.request("GET", "/wp-admin/", &auth, "");
    assert!(h.starts_with("HTTP/1.1 200") && b.contains("assets/admin.js"));
    let nonce = b
        .split("data-nonce=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    for asset in [
        "/wp-admin/editor.js",
        "/wp-admin/editor.css",
        "/wp-admin/editor-latex.js",
        "/assets/admin.js",
    ] {
        let (head, data) = server.request("GET", asset, &auth, "");
        assert!(
            head.starts_with("HTTP/1.1 200") && data.len() > 1024,
            "{asset}: {head}"
        );
    }
    assert!(
        server
            .request("GET", "/wp-config.php", "", "")
            .0
            .starts_with("HTTP/1.1 404")
    );
    let headers = format!("{auth}X-WP-Nonce: {nonce}\r\nContent-Type: application/json\r\n");
    let (h, b) = server.request(
        "POST",
        "/wp-json/wp/v2/posts",
        &headers,
        &json!({"title":"Native Rust","content":"A live request.","status":"publish"}).to_string(),
    );
    assert!(h.starts_with("HTTP/1.1 201"), "{h} {b}");
    let result: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(result["id"], 1);
    let (h, b) = server.request("GET", "/native-rust/", "", "");
    assert!(
        h.starts_with("HTTP/1.1 200") && b.contains("A live request."),
        "{h} {b}"
    );
    drop(server);
    for args in [
        ["theme", "install", "runtime/fieldnotes.wpr.json"],
        ["theme", "activate", "fieldnotes"],
    ] {
        let out = cmd(tmp.path()).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let outbox = tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(outbox.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let restarted = Live::serve(cmd(tmp.path()).env("WP_RECOVERY_OUTBOX", outbox.path()));
    let (headers, capture) = restarted.request(
        "POST",
        "/wp-login.php?action=lostpassword",
        "Content-Type: application/x-www-form-urlencoded\r\n",
        "user_login=writer",
    );
    assert!(
        headers.starts_with("HTTP/1.1 200")
            && capture.contains("No email is sent.")
            && !capture.contains("key=")
    );
    let mut files = std::fs::read_dir(outbox.path()).unwrap();
    let draft: Value =
        serde_json::from_slice(&std::fs::read(files.next().unwrap().unwrap().path()).unwrap())
            .unwrap();
    assert!(files.next().is_none());
    assert_eq!(draft["to"], "writer@example.test");
    let rp = draft["reset_url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://127.0.0.1:8787")
        .unwrap();
    let (head, form) = restarted.request("GET", rp, "", "");
    assert!(head.starts_with("HTTP/1.1 200") && form.contains("name=\"pass1\""));
    let (h, b) = restarted.request("GET", "/native-rust/", "", "");
    assert!(
        h.starts_with("HTTP/1.1 200")
            && b.contains("/assets/themes/fieldnotes/")
            && b.contains("A live request.")
    );
    let (h, b) = restarted.request("GET", "/wp-json/wp/v2/posts/1", "", "");
    assert!(h.starts_with("HTTP/1.1 200"), "{h} {b}");
    assert_eq!(
        serde_json::from_str::<Value>(&b).unwrap()["title"]["rendered"],
        "Native Rust"
    );
    let target = tmp.path().join("backup.sqlite");
    let backup = cmd(tmp.path()).arg("backup").arg(&target).output().unwrap();
    assert!(
        backup.status.success(),
        "{}",
        String::from_utf8_lossy(&backup.stderr)
    );
    assert!(
        !cmd(tmp.path())
            .arg("backup")
            .arg(&target)
            .output()
            .unwrap()
            .status
            .success()
    );
    let db = wordpress_rust::db::open(&target, false).unwrap();
    assert_eq!(
        wordpress_rust::posts::get(&db, "post", 1).unwrap().slug,
        "native-rust"
    );
}
