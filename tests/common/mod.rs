#![allow(dead_code)]
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request},
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use wordpress_rust::{data::Data, db, web::App};
pub const BASE: &str = "http://127.0.0.1:8787";

pub struct Site {
    pub temp: TempDir,
    pub router: Router,
    pub password: String,
}
#[derive(Clone, Default)]
pub struct Client {
    pub cookie: String,
    pub nonce: String,
    pub basic: String,
}
pub struct Reply {
    pub status: u16,
    pub headers: HeaderMap,
    pub bytes: Vec<u8>,
}
impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8(self.bytes.clone()).unwrap()
    }
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes)
            .unwrap_or_else(|_| panic!("Unexpected response {}: {}", self.status, self.text()))
    }
    pub fn expect(&self, status: u16) -> &Self {
        assert_eq!(
            self.status,
            status,
            "{}",
            String::from_utf8_lossy(&self.bytes)
        );
        self
    }
}
impl Site {
    pub fn new(empty: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let password = wordpress_rust::auth::random();
        let mut data = Data::default();
        data.set("title", "Testing & Notes");
        data.set("user", "admin");
        data.set("email", "admin@example.test");
        data.set("empty", empty);
        db::install(&temp.path().join("main.sqlite"), BASE, &data, &password).unwrap();
        let router = App::new(temp.path().to_owned(), BASE, None)
            .unwrap()
            .router();
        Self {
            temp,
            router,
            password,
        }
    }
    pub fn db(&self) -> rusqlite::Connection {
        db::open(&self.temp.path().join("main.sqlite"), false).unwrap()
    }
    pub fn reset_server(&mut self) {
        self.router = App::new(self.temp.path().to_owned(), BASE, None)
            .unwrap()
            .router()
    }
    pub async fn request(
        &self,
        actor: &Client,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Reply {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:8787");
        if !actor.cookie.is_empty() {
            b = b.header("cookie", &actor.cookie)
        }
        if !actor.nonce.is_empty() {
            b = b.header("x-wp-nonce", &actor.nonce)
        }
        if !actor.basic.is_empty() {
            b = b.header("authorization", &actor.basic)
        }
        for &(k, v) in headers {
            b = b.header(k, v)
        }
        let response = self
            .router
            .clone()
            .oneshot(b.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, 24 * 1024 * 1024).await.unwrap().to_vec();
        Reply {
            status: parts.status.as_u16(),
            headers: parts.headers,
            bytes,
        }
    }
    pub async fn visit(&self, url: &str) -> Reply {
        self.request(&Client::default(), "GET", url, &[], vec![])
            .await
    }
    pub async fn api(&self, actor: &Client, method: &str, route: &str, data: Value) -> Reply {
        let path = format!("/wp-json/wp/v2/{route}");
        self.request(
            actor,
            method,
            &path,
            &[("content-type", "application/json")],
            if data.is_null() {
                vec![]
            } else {
                serde_json::to_vec(&data).unwrap()
            },
        )
        .await
    }
    pub async fn login(&self, username: &str, password: &str) -> Client {
        let r = self
            .request(
                &Client::default(),
                "POST",
                "/wp-login.php",
                &[("content-type", "application/json")],
                json!({"log":username,"pwd":password})
                    .to_string()
                    .into_bytes(),
            )
            .await;
        r.expect(303);
        let cookie = r.headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .into();
        let mut client = Client {
            cookie,
            ..Default::default()
        };
        client.nonce = self
            .request(
                &client,
                "GET",
                "/wp-admin/admin-ajax.php?action=rest-nonce",
                &[],
                vec![],
            )
            .await
            .expect(200)
            .text();
        assert_eq!(client.nonce.len(), 64);
        client
    }
    pub async fn admin(&self) -> Client {
        self.login("admin", &self.password).await
    }
}
