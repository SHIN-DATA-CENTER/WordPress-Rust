//! HTTP boundary. No document root, filesystem PHP handler, or proxy execution.
use crate::{
    admin,
    auth::{self, Actor, Role},
    data::{Data, Page},
    db,
    error::{Fault, Result},
    media, public, rest,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Semaphore;

#[derive(Clone)]
pub struct App {
    pub root: PathBuf,
    pub origin: String,
    pub setup_key: Option<String>,
    workers: Arc<Semaphore>,
    recovery: Option<Arc<crate::accounts::recovery::Outbox>>,
}
impl App {
    pub fn new(root: PathBuf, origin: &str, setup_key: Option<String>) -> Result<Self> {
        let parsed = url::Url::parse(origin).map_err(|_| Fault::bad("Invalid WP_ORIGIN."))?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || parsed.path() != "/"
        {
            return Err(Fault::bad(
                "WP_ORIGIN must contain only a scheme, host and optional port.",
            ));
        }
        if parsed.scheme() == "http"
            && !matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        {
            return Err(Fault::bad("Use HTTPS for non-loopback origins."));
        }
        if setup_key.as_ref().is_some_and(|x| x.len() < 32) {
            return Err(Fault::bad("WP_SETUP_KEY must be at least 32 bytes."));
        }
        Ok(Self {
            root,
            origin: parsed.origin().ascii_serialization(),
            setup_key,
            workers: Arc::new(Semaphore::new(4)),
            recovery: None,
        })
    }
    /// Optional local-only recovery mail capture for an installed test service.
    /// The directory must be dedicated, private, and separate from the site root.
    pub fn with_recovery_outbox(mut self, path: &std::path::Path) -> Result<Self> {
        self.recovery = Some(Arc::new(crate::accounts::recovery::Outbox::new(
            path, &self.root,
        )?));
        Ok(self)
    }
    pub fn router(self) -> Router {
        Router::new()
            .fallback(handle)
            .layer(DefaultBodyLimit::max(media::binary::LIMIT + 128 * 1024))
            .with_state(self)
    }
}
pub struct Ctx<'a> {
    pub root: &'a std::path::Path,
    pub db: &'a Connection,
    pub prefix: String,
    pub base: String,
    pub cookie: String,
    pub user: Option<Actor>,
    pub post_access: Option<i64>,
    pub registry: crate::extensions::Registry,
    pub clock: crate::clock::Clock,
}
impl Ctx<'_> {
    pub(crate) fn anonymous(&self) -> Self {
        Self {
            root: self.root,
            db: self.db,
            prefix: self.prefix.clone(),
            base: self.base.clone(),
            cookie: String::new(),
            user: None,
            post_access: None,
            registry: self.registry.clone(),
            clock: self.clock.clone(),
        }
    }
    pub fn actor(&self) -> Result<&Actor> {
        self.user.as_ref().ok_or_else(Fault::login)
    }
    pub fn require(&self, role: Role) -> Result<&Actor> {
        self.actor()?.require(role)
    }
    pub fn at_least(&self, role: Role) -> bool {
        self.user.as_ref().is_some_and(|u| u.role >= role)
    }
    pub fn opt(&self, k: &str, default: &str) -> Result<String> {
        db::opt(self.db, k, default)
    }
}
pub struct Http {
    pub method: Method,
    pub path: String,
    pub headers: HeaderMap,
    pub q: Data,
    pub body: Data,
    pub raw: Bytes,
    pub(crate) multipart: Option<media::binary::MultipartFile>,
}
impl Http {
    pub fn header(&self, k: &str) -> &str {
        self.headers
            .get(k)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
    }
    pub fn is_rest(&self) -> bool {
        self.path == "/wp-json" || self.path.starts_with("/wp-json/")
    }
    pub fn read(&self) -> bool {
        matches!(self.method, Method::GET | Method::HEAD | Method::OPTIONS)
    }
    pub fn is_delete(&self) -> bool {
        self.method == Method::DELETE
    }
    /// Only the browser session-management action also accepts the core
    /// AJAX field name. No query-string nonce is accepted for this action.
    pub(crate) fn session_action(&self) -> bool {
        self.method == Method::POST
            && self.path == "/wp-admin/admin-ajax.php"
            && self.body.text("action", self.q.text("action", "")) == "destroy-sessions"
    }
    pub fn nonce(&self) -> &str {
        let h = self.header("x-wp-nonce");
        if h.is_empty() && self.session_action() {
            self.body.text("nonce", self.body.text("_wpnonce", ""))
        } else if h.is_empty() {
            self.body.text("_wpnonce", self.q.text("_wpnonce", ""))
        } else {
            h
        }
    }
}
pub fn ok(v: Value) -> Response {
    Json(v).into_response()
}
pub fn created(v: Value) -> Response {
    let location = v
        .pointer("/_links/self/0/href")
        .and_then(Value::as_str)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .and_then(|s| HeaderValue::from_str(s).ok());
    let mut response = (StatusCode::CREATED, Json(v)).into_response();
    if let Some(value) = location {
        response.headers_mut().insert(header::LOCATION, value);
    }
    response
}
pub fn redirect(to: &str) -> Result<Response> {
    let mut resp = StatusCode::SEE_OTHER.into_response();
    resp.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(to).map_err(Fault::internal)?,
    );
    Ok(resp)
}
pub fn content(mime: &'static str, body: impl IntoResponse) -> Response {
    let mut response = body.into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    response
}
pub fn html(body: String) -> Response {
    content("text/html; charset=utf-8", body)
}
pub fn paged(q: &Data, page: Page, total: i64, items: Vec<Value>) -> Result<Response> {
    if page.n > 1 && page.n > page.pages(total) {
        return Err(Fault::bad("Requested page exceeds the number of pages."));
    }
    let mut response = ok(q.project(Value::Array(items))?);
    response
        .headers_mut()
        .insert("x-wp-total", HeaderValue::from(total as u64));
    response.headers_mut().insert(
        "x-wp-totalpages",
        HeaderValue::from(page.pages(total) as u64),
    );
    Ok(response)
}
pub fn collection(q: &Data, items: Vec<Value>) -> Result<Response> {
    let page = Page::new(q)?;
    let len = items.len() as i64;
    let items = items
        .into_iter()
        .skip(page.offset as usize)
        .take(page.size as usize)
        .collect();
    paged(q, page, len, items)
}
fn dispatch(app: &App, mut r: Http) -> Result<Response> {
    if !matches!(
        r.method,
        Method::GET
            | Method::HEAD
            | Method::OPTIONS
            | Method::POST
            | Method::PUT
            | Method::PATCH
            | Method::DELETE
    ) {
        return Err(Fault(
            StatusCode::METHOD_NOT_ALLOWED,
            "rest_no_route",
            "Method not supported.".into(),
        ));
    }
    if !r.read() {
        let origin = r.header("origin");
        if (!origin.is_empty() && origin != app.origin)
            || r.header("sec-fetch-site") == "cross-site"
        {
            return Err(Fault::denied());
        }
        let media_upload = r
            .path
            .trim_end_matches('/')
            .ends_with("/wp-json/wp/v2/media")
            || r.q.text("rest_route", "").trim_end_matches('/') == "/wp/v2/media";
        let binary_type = r.header("content-type").split(';').next().unwrap_or("");
        if media_upload && let Some(upload) = &r.multipart {
            r.body = upload.fields.clone();
        } else if !(media_upload && media::binary::allowed(binary_type).is_some()) {
            r.body = Data::parse(r.header("content-type"), &r.raw)?;
        }
    }
    let mut key = String::new();
    let mut prefix = String::new();
    if let Some(rest) = r.path.strip_prefix("/sites/") {
        let (site, inner) = rest.split_once('/').unwrap_or((rest, ""));
        if site.is_empty() {
            return Err(Fault::not_found());
        }
        key = site.to_owned();
        prefix = format!("/sites/{site}");
        r.path = format!("/{inner}");
    }
    if r.path == "/" && r.q.has("rest_route") {
        r.path = format!(
            "/wp-json/{}",
            r.q.text("rest_route", "").trim_start_matches('/')
        );
    }
    rest::transport::override_method(&mut r)?;
    let path = db::site_path(&app.root, &key)?;
    let base = format!("{}{prefix}", app.origin);
    let cookie = if key.is_empty() {
        "wpr_session".into()
    } else {
        format!("wpr_session_{key}")
    };
    if let Some(file) = r.path.strip_prefix("/assets/core-icons/") {
        if !r.read() {
            return Err(Fault::not_found());
        }
        let name = file.strip_suffix(".svg").ok_or_else(Fault::not_found)?;
        let svg = crate::icons::asset(name).ok_or_else(Fault::not_found)?;
        let mut response = content("image/svg+xml; charset=utf-8", svg);
        response.headers_mut().insert(
            "content-security-policy",
            HeaderValue::from_static("default-src 'none'; sandbox"),
        );
        return Ok(response);
    }
    if r.path == "/assets/style.css" && r.read() {
        return Ok(content(
            "text/css; charset=utf-8",
            include_str!("../assets/style.css"),
        ));
    }
    if r.path == "/assets/public-playlist.js" && r.read() {
        return Ok(content(
            "text/javascript; charset=utf-8",
            include_str!("../assets/public-playlist.js"),
        ));
    }
    if r.path == "/assets/public-tabs.js" && r.read() {
        return Ok(content(
            "text/javascript; charset=utf-8",
            include_str!("../assets/public-tabs.js"),
        ));
    }
    if r.path == "/assets/theme-runtime.js" && r.read() {
        return Ok(content(
            "text/javascript; charset=utf-8",
            include_str!("../assets/theme-runtime.js"),
        ));
    }
    if r.path == "/assets/admin.js" && r.read() {
        return Ok(content(
            "text/javascript; charset=utf-8",
            include_str!("../assets/admin.js"),
        ));
    }
    if !path.is_file() && key.is_empty() {
        let Some(setup) = app.setup_key.as_ref() else {
            return Err(Fault(
                StatusCode::SERVICE_UNAVAILABLE,
                "not_installed",
                "Install with the local CLI first.".into(),
            ));
        };
        if r.path != "/wp-admin/install.php" {
            return redirect("/wp-admin/install.php");
        }
        if r.read() {
            return Ok(admin::access::Screen::install(r.q.text("language", "en_US")).setup(false));
        }
        let result =
            if r.method != Method::POST || !auth::matches(setup, r.body.text("setup_key", "")) {
                Err(Fault::denied())
            } else {
                db::install(&path, &base, &r.body, r.body.text("password", ""))
            };
        match result {
            Ok(()) => return redirect("/wp-login.php"),
            Err(e) if admin::access::browser(&r) && e.0.is_client_error() => {
                let mut out =
                    admin::access::Screen::install(r.body.text("language", "en_US")).setup(true);
                *out.status_mut() = e.0;
                return Ok(out);
            }
            Err(e) => return Err(e),
        }
    }
    let db = db::open(&path, false)?;
    if !key.is_empty() {
        crate::network::guard(&db)?;
    }
    let user = crate::network::members::authenticate(&app.root, &key, &db, &r, &cookie)?;
    let c = Ctx {
        root: &app.root,
        db: &db,
        registry: crate::extensions::Registry::load(&db)?,
        clock: crate::clock::Clock::load(&db)?,
        post_access: crate::post_access::granted(&db, &cookie, r.header("cookie"))?,
        prefix,
        base,
        cookie,
        user,
    };
    if r.is_rest() {
        return rest::route(&c, &r);
    }
    match r.path.as_str() {
        "/wp-login.php" if r.q.text("action", "") == "postpass" => {
            crate::post_access::unlock(&c, &r)
        }
        "/wp-login.php" => crate::accounts::login_with_outbox(&c, &r, app.recovery.as_deref()),
        "/favicon.ico" if r.read() => media::branding::favicon(&c),
        "/wp-includes/images/smilies/mrgreen.png" if r.read() => Ok(content(
            "image/png",
            include_bytes!("../wp-includes/images/smilies/mrgreen.png").as_slice(),
        )),
        "/wp-includes/images/w-logo-gray-white-bg.png" if r.read() => Ok(content(
            "image/png",
            include_bytes!("../wp-includes/images/w-logo-gray-white-bg.png").as_slice(),
        )),
        p if p.starts_with("/assets/native-fonts/") && r.read() => {
            crate::fonts::asset(&p["/assets/native-fonts/".len()..])
        }
        "/assets/site-style.css" if r.read() => crate::styles::stylesheet(&c),
        p if p.starts_with("/assets/themes/") && r.read() => {
            crate::themes::asset(&c, &p["/assets/themes/".len()..])
        }
        "/wp-admin" | "/wp-admin/" | "/wp-admin/index.php" => admin::route(&c, &r),
        p if p.starts_with("/wp-admin/") => admin::route(&c, &r),
        p if p.starts_with("/wp-content/uploads/") && r.read() => {
            media::serve(&c, &p["/wp-content/uploads/".len()..], r.header("range"))
        }
        "/wp-comments-post.php" if r.method == Method::POST => crate::comments::submit_form(&c, &r),
        "/healthz" if r.read() => Ok(ok(json!({"status":"ok"}))),
        _ if r.read() => public::route(&c, &r),
        _ => Err(Fault::not_found()),
    }
}
async fn handle(
    State(app): State<App>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    raw: Bytes,
) -> Response {
    let is_head = method == Method::HEAD;
    let task = async {
        // A normal editor page starts several independent REST requests in parallel.
        let slot = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            app.workers.clone().acquire_owned(),
        )
        .await
        .map_err(|_| Fault::busy())?
        .map_err(|_| Fault::busy())?;
        let ctype = headers
            .get(header::CONTENT_TYPE)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let multipart = if method == Method::POST && ctype.starts_with("multipart/form-data") {
            Some(media::binary::multipart(raw.clone(), ctype).await?)
        } else {
            None
        };
        tokio::task::spawn_blocking(move || {
            let _guard = slot;
            let path = percent_encoding::percent_decode_str(uri.path())
                .decode_utf8()
                .map_err(|_| Fault::bad("Invalid path."))?
                .into_owned();
            if path.contains(['\\', '\0']) || path.len() > 4096 {
                return Err(Fault::bad("Invalid path."));
            }
            let q = Data::form(uri.query().unwrap_or("").as_bytes())?;
            let r = Http {
                method,
                path,
                headers,
                q,
                body: Data::default(),
                raw,
                multipart,
            };
            let envelope = rest::transport::wants_envelope(&r);
            let result = dispatch(&app, r);
            if envelope {
                Ok(rest::transport::envelope(
                    result.unwrap_or_else(IntoResponse::into_response),
                ))
            } else {
                result
            }
        })
        .await
        .map_err(Fault::internal)?
    }
    .await;
    let mut response = task.unwrap_or_else(IntoResponse::into_response);
    let headers = response.headers_mut();
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("private, no-store"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers
        .entry("referrer-policy")
        .or_insert(HeaderValue::from_static("same-origin"));
    headers.entry("content-security-policy").or_insert(HeaderValue::from_static("default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self' https:; media-src 'self'; font-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"));
    if is_head {
        *response.body_mut() = axum::body::Body::empty()
    }
    response
}
