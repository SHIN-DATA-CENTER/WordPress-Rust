//! Administrative diagnostics. These local checks neither contact a public
//! host nor inspect arbitrary files, request headers, secrets or environment.
use super::{Ctx, Fault, HeaderValue, Http, Response, Result, Role, Value, json, ok};
use axum::http::{Method, header};

pub(super) const NS: &str = "wp-site-health/v1";
const TESTS: &[&str] = &["https-status", "authorization-header"];

// Scope the environment metadata to a primary-site administrator. Subsite
// administrators do not administer the shared runtime.
pub(super) fn environment_allowed(c: &Ctx) -> bool {
    c.prefix.is_empty() && c.at_least(Role::Administrator)
}

const TYPES: &[&str] = &["local", "development", "staging", "production"];
fn classification(raw: Option<&str>) -> &'static str {
    TYPES
        .iter()
        .copied()
        .find(|item| Some(*item) == raw)
        .unwrap_or("production")
}
pub(super) fn environment_schema() -> Value {
    json!({"environment":{"type":"string","enum":TYPES},
        "php_version":{"type":"string","description":"Always empty. This server does not execute PHP.","enum":[""]},
        "db_server_info":{"type":"string"},"wp_version":{"type":"string"}})
}
pub(super) fn environment(c: &Ctx) -> Result<Value> {
    if !environment_allowed(c) {
        return Err(Fault::denied());
    }
    // Same classification fallback as wp_get_environment_type. Never return
    // an unrecognized value. It is a label, not proof of deployment or TLS.
    let name = std::env::var("WP_ENVIRONMENT_TYPE").ok();
    let database: String =
        c.db.query_row("SELECT sqlite_version()", [], |r| r.get(0))?;
    Ok(
        json!({"environment":classification(name.as_deref()),"php_version":"",
        "wp_version":concat!("wordpress-rust ",env!("CARGO_PKG_VERSION")),"db_server_info":format!("SQLite {database}")}),
    )
}

fn descriptor(help: bool) -> Value {
    let mut out =
        json!({"namespace":NS,"methods":["GET"],"endpoints":[{"methods":["GET"],"args":{}}]});
    if help {
        let mut fields = json!({});
        for field in ["test", "label", "description", "actions"] {
            fields[field] = json!({"type":"string","readonly":true});
        }
        fields["status"] =
            json!({"type":"string","enum":["good","recommended","critical"],"readonly":true});
        fields["badge"] = json!({"type":"object","readonly":true,"properties":{
            "label":{"type":"string","readonly":true},
            "color":{"type":"string","enum":["blue","orange","red","green","purple","gray"],"readonly":true}
        }});
        out["schema"] = json!({"$schema":"http://json-schema.org/draft-04/schema#","title":"wp-site-health-test","type":"object","properties":fields});
    }
    out
}
pub(super) fn register(routes: &mut Value, help: bool) {
    for test in TESTS {
        routes[format!("/{NS}/tests/{test}")] = descriptor(help);
    }
}

fn inspect(c: &Ctx, test: &str) -> Result<Value> {
    let actor = c.require(Role::Administrator)?;
    let ja = crate::users::locale(c.db, actor.id)? == "ja";
    let tr = |en: &'static str, jp: &'static str| if ja { jp } else { en };
    let (status, label, description) = match test {
        "https-status" => {
            let snapshot = c.db.unchecked_transaction()?;
            let home = c.opt("home", "")?;
            let site = c.opt("siteurl", "")?;
            snapshot.commit()?;
            if home.trim_end_matches('/') != c.base || site.trim_end_matches('/') != c.base {
                (
                    "critical",
                    tr(
                        "Site addresses do not match the configured origin",
                        "サイトのアドレスが公開設定と一致しません",
                    ),
                    tr(
                        "Check the home and installation URLs against this site's configured address.",
                        "ホーム URL とインストール先 URL をサイトの公開設定と照合してください。",
                    ),
                )
            } else if c.base.starts_with("https://") {
                (
                    "good",
                    tr(
                        "The site is configured for HTTPS",
                        "サイトのアドレスは HTTPS です",
                    ),
                    tr(
                        "The configured addresses use HTTPS. This does not test a certificate, proxy or live TLS connection.",
                        "設定は HTTPS で一致しています。証明書、プロキシ、実際の TLS 接続は検査していません。",
                    ),
                )
            } else {
                (
                    "recommended",
                    tr(
                        "Local HTTP is configured",
                        "ローカル接続に HTTP を使用しています",
                    ),
                    tr(
                        "Use HTTPS for any public deployment. This test checks the configured site addresses only.",
                        "公開時は HTTPS を使用してください。この検査の対象は設定済みのサイトアドレスのみです。",
                    ),
                )
            }
        }
        "authorization-header" if actor.application => (
            "good",
            tr(
                "Application authentication reached this site",
                "アプリケーション認証がこのサイトに届きました",
            ),
            tr(
                "The server authenticated this request with an application password.",
                "このリクエストはアプリケーションパスワードで認証されました。",
            ),
        ),
        "authorization-header" => (
            "recommended",
            tr(
                "Header authentication was not tested",
                "認証ヘッダーは未確認です",
            ),
            tr(
                "This request used a browser session. To check header forwarding, repeat it with an application password over HTTPS.",
                "ブラウザーのセッションを使用中です。ヘッダーの転送を確認するには HTTPS でアプリケーションパスワードを使用してください。",
            ),
        ),
        _ => return Err(Fault::not_found()),
    };
    Ok(
        json!({"test":test.replace('-',"_"),"status":status,"label":label,
        "badge":{"label":tr("Security","セキュリティ"),"color":"blue"},
        "description":format!("<p>{description}</p>"),"actions":""}),
    )
}

pub(super) fn route(c: &Ctx, r: &Http, test: &str) -> Result<Response> {
    if !r.read() || !TESTS.contains(&test) {
        return Err(Fault::not_found());
    }
    let data = if r.method == Method::OPTIONS {
        descriptor(true)
    } else {
        inspect(c, test)?
    };
    let mut response = ok(r.q.project(data)?);
    if c.at_least(Role::Administrator) {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classification_is_never_the_raw_value_of_an_unknown_variable() {
        for name in TYPES {
            assert_eq!(classification(Some(name)), *name);
        }
        for invalid in [None, Some(""), Some("Development"), Some("example.invalid")] {
            assert_eq!(classification(invalid), "production");
        }
    }
}
