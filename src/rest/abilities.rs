//! Authenticated discovery and immutable, typed implementations of selected
//! wp-abilities/v1 reads. No path is a callback name or a database key.
use super::{Ctx, Fault, HeaderValue, Http, Response, Result, Role, Value, json, ok};
use crate::{data::Data, users, web::collection};
use axum::http::{Method, StatusCode, header};

mod contract;
mod query;
use contract::Endpoint;
use query::Query;

pub(super) const NS: &str = "wp-abilities/v1";
pub(super) use contract::register;

const CATEGORIES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "site",
        "Site",
        "サイト",
        "Site information and settings.",
        "サイト情報と設定を取得します。",
    ),
    (
        "user",
        "User",
        "ユーザー",
        "User information and settings.",
        "ユーザー情報と設定を取得します。",
    ),
    (
        "content",
        "Content",
        "コンテンツ",
        "Posts and other content.",
        "投稿などのコンテンツを取得します。",
    ),
];

fn category(c: &Ctx, slug: &str, ja: bool, brief: bool) -> Result<Value> {
    let (_, en, jp, explanation, translated) = CATEGORIES
        .iter()
        .find(|entry| entry.0 == slug)
        .ok_or_else(|| {
            Fault(
                StatusCode::NOT_FOUND,
                "rest_ability_category_not_found",
                "Ability category not found.".into(),
            )
        })?;
    let base = format!("{}/wp-json/{NS}", c.base);
    let mut data = json!({"slug":slug,"label":if ja {jp}else{en},"_links":{
        "self":[{"href":format!("{base}/categories/{slug}")}],
        "collection":[{"href":format!("{base}/categories")}],
        "abilities":[{"href":format!("{base}/abilities?category={slug}")}]
    }});
    if !brief {
        data["description"] = json!(if ja { translated } else { explanation });
        data["meta"] = json!({});
    }
    Ok(data)
}

// Keep option names out of this list: these are exposed REST aliases.
// Values outside these four reviewed groups must not cascade from settings().
const GROUPS: &[(&str, &[&str])] = &[
    (
        "general",
        &[
            "title",
            "description",
            "url",
            "email",
            "timezone",
            "date_format",
            "time_format",
            "start_of_week",
            "language",
        ],
    ),
    (
        "writing",
        &["use_smilies", "default_category", "default_post_format"],
    ),
    (
        "reading",
        &[
            "posts_per_page",
            "show_on_front",
            "page_on_front",
            "page_for_posts",
            "page_for_privacy_policy",
        ],
    ),
    (
        "discussion",
        &["default_comment_status", "default_ping_status"],
    ),
];
const USER_KEYS: &[(&str, &str)] = &[
    ("id", "id"),
    ("display_name", "name"),
    ("user_nicename", "slug"),
    ("user_login", "username"),
    ("roles", "roles"),
    ("locale", "locale"),
    ("first_name", "first_name"),
    ("last_name", "last_name"),
    ("nickname", "nickname"),
    ("description", "description"),
    ("user_url", "url"),
];
const SITE_KEYS: &[&str] = &[
    "name",
    "description",
    "url",
    "wpurl",
    "admin_email",
    "charset",
    "language",
    "version",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ability {
    Site,
    User,
    Settings,
    Environment,
    Query(Query),
}
const ALL: &[Ability] = &[
    Ability::Site,
    Ability::User,
    Ability::Settings,
    Ability::Environment,
    Ability::Query(Query::Content),
    Ability::Query(Query::Users),
];

impl Ability {
    fn name(self) -> &'static str {
        match self {
            Self::Site => "core/get-site-info",
            Self::User => "core/get-user-info",
            Self::Settings => "core/settings-get",
            Self::Environment => "core/get-environment-info",
            Self::Query(Query::Users) => "core/users-query",
            Self::Query(Query::Content) => "core/content-query",
        }
    }
    fn find(name: &str) -> Result<Self> {
        ALL.iter()
            .copied()
            .find(|item| item.name() == name)
            .ok_or_else(|| {
                Fault(
                    StatusCode::NOT_FOUND,
                    "rest_ability_not_found",
                    "Ability not found.".into(),
                )
            })
    }
    fn category(self) -> &'static str {
        match self {
            Self::User | Self::Query(Query::Users) => "user",
            Self::Query(Query::Content) => "content",
            Self::Site | Self::Settings | Self::Environment => "site",
        }
    }
    fn allowed(self, c: &Ctx) -> bool {
        if self == Self::Environment {
            return super::diagnostics::environment_allowed(c);
        }
        c.at_least(if matches!(self, Self::User | Self::Query(_)) {
            Role::Subscriber
        } else {
            Role::Administrator
        })
    }
    fn properties(self) -> Value {
        let mut out = json!({});
        match self {
            Self::Site => {
                for &key in SITE_KEYS {
                    out[key] = json!({"type":"string"});
                }
            }
            Self::User => {
                for &(key, _) in USER_KEYS {
                    out[key] = match key {
                        "id" => json!({"type":"integer"}),
                        "roles" => json!({"type":"array","items":{"type":"string"}}),
                        _ => json!({"type":"string"}),
                    }
                }
            }
            Self::Query(query) => return query.properties(),
            Self::Environment => return super::diagnostics::environment_schema(),
            Self::Settings => {
                let schema = super::settings_schema::fields();
                for (_, keys) in GROUPS {
                    for &key in *keys {
                        out[key] = schema[key].clone();
                    }
                }
            }
        }
        out
    }
    fn schemas(self) -> (Value, Value) {
        if let Self::Query(query) = self {
            return query.schemas();
        }
        let props = self.properties();
        let keys = props
            .as_object()
            .expect("static properties")
            .keys()
            .collect::<Vec<_>>();
        let mut input = json!({"type":"object","default":{},"additionalProperties":false,
            "properties":{"fields":{"type":"array","items":{"type":"string","enum":keys},"uniqueItems":true,"maxItems":32}}});
        if self == Self::Settings {
            input["properties"]["group"] =
                json!({"type":"string","enum":GROUPS.iter().map(|g|g.0).collect::<Vec<_>>()});
        }
        (
            input,
            json!({"type":"object","properties":props,"additionalProperties":false}),
        )
    }
    fn describe(self, c: &Ctx, ja: bool, brief: bool) -> Value {
        let (label, description) = match (self, ja) {
            (Self::Query(Query::Content), false) => (
                "Query Content",
                "List readable posts or pages using exact-match filters.",
            ),
            (Self::Query(Query::Content), true) => (
                "コンテンツの検索",
                "閲覧できる投稿または固定ページを条件で絞り込みます。",
            ),
            (Self::Query(Query::Users), false) => (
                "Query Users",
                "List visible users and filter by account or publication.",
            ),
            (Self::Query(Query::Users), true) => (
                "ユーザーの検索",
                "閲覧できるユーザーをアカウントや公開状況で絞り込みます。",
            ),
            (Self::Environment, false) => (
                "Get Environment Info",
                "Read the declared environment and native server versions. No PHP runtime.",
            ),
            (Self::Environment, true) => (
                "実行環境の取得",
                "設定された環境名と Rust 版・データベースのバージョンを取得します。PHP は使用しません。",
            ),
            (Self::Site, false) => (
                "Get Site Information",
                "Read site identity, locale and native version.",
            ),
            (Self::Site, true) => (
                "サイト情報の取得",
                "サイト情報、言語、Rust 版のバージョンを取得します。",
            ),
            (Self::User, false) => ("Get User Information", "Read the current user's profile."),
            (Self::User, true) => (
                "ユーザー情報の取得",
                "ログイン中のユーザーのプロフィールを取得します。",
            ),
            (Self::Settings, false) => (
                "Get Settings",
                "Read exposed settings, optionally filtered by group and fields.",
            ),
            (Self::Settings, true) => (
                "設定の取得",
                "取得できる設定をグループや項目名で絞り込めます。",
            ),
        };
        let base = format!("{}/wp-json/{NS}/abilities", c.base);
        let name = self.name();
        let mut data = json!({"name":name,"label":label,"category":self.category(),"_links":{
            "self":[{"href":format!("{base}/{name}")}],"collection":[{"href":base}],
            "wp:action-run":[{"href":format!("{base}/{name}/run")}]
        }});
        if !brief {
            let (input, output) = self.schemas();
            data["description"] = json!(description);
            data["required_capabilities"] = match self {
                Self::User | Self::Query(_) => json!([]),
                Self::Environment => json!(["view_site_health_checks"]),
                Self::Site | Self::Settings => json!(["manage_options"]),
            };
            data["input_schema"] = input;
            data["output_schema"] = output;
            data["meta"] = json!({"annotations":{"readonly":true,"destructive":false,"idempotent":true},"public":true,"show_in_rest":true});
        }
        data
    }
    fn read(self, c: &Ctx, q: &Data) -> Result<Value> {
        if let Self::Query(query) = self {
            return query.read(c, q);
        }
        let props = self.properties();
        let mut group = None;
        let mut fields = Vec::new();
        for (name, value) in &q.0 {
            match name.as_str() {
                "input[group]" if self == Self::Settings => {
                    let selected = value
                        .as_str()
                        .and_then(|s| GROUPS.iter().find(|g| g.0 == s))
                        .ok_or_else(|| Fault::bad("Unknown settings group."))?;
                    group = Some(selected.1);
                }
                "input[fields]" => {
                    let names = value
                        .as_array()
                        .filter(|a| a.len() <= 32)
                        .ok_or_else(|| Fault::bad("Use input[fields][] for at most 32 fields."))?;
                    for field in names {
                        let key = field
                            .as_str()
                            .filter(|k| props.get(k).is_some())
                            .ok_or_else(|| Fault::bad("Unknown ability field."))?;
                        if fields.contains(&key) {
                            return Err(Fault::bad("Duplicate ability field."));
                        }
                        fields.push(key);
                    }
                }
                key if key == "input" || key.starts_with("input[") => {
                    return Err(Fault::bad("Unsupported ability input."));
                }
                _ => {}
            }
        }
        let mut out = match self {
            Self::User => {
                let profile = users::get(c.db, c.actor()?.id)?.json(c, true)?;
                let mut selected = json!({});
                for &(key, source) in USER_KEYS {
                    selected[key] = profile[source].clone();
                }
                selected
            }
            Self::Site => json!({
                "name":c.opt("blogname","")?,"description":c.opt("blogdescription","")?,
                "url":c.base,"wpurl":c.base,"admin_email":c.opt("admin_email","")?,
                "charset":"UTF-8","language":c.opt("WPLANG","en_US")?.replace('_',"-"),
                "version":concat!("wordpress-rust ",env!("CARGO_PKG_VERSION"))
            }),
            Self::Settings => super::settings(c)?,
            Self::Environment => super::diagnostics::environment(c)?,
            Self::Query(_) => unreachable!("queries use a separate parser"),
        };
        // A positive projection for every operation, including empty filters.
        out.as_object_mut().expect("native object").retain(|k, v| {
            props.get(k).is_some()
                && !v.is_null()
                && group.is_none_or(|names| names.contains(&k.as_str()))
                && (fields.is_empty() || fields.contains(&k.as_str()))
        });
        Ok(out)
    }
}

const META_FILTERS: &[(&str, bool)] = &[
    ("meta[annotations][readonly]", true),
    ("meta[annotations][destructive]", false),
    ("meta[annotations][idempotent]", true),
    ("meta[public]", true),
    ("meta[show_in_rest]", true),
];
pub(super) fn link_key(key: &str) -> bool {
    matches!(key, "category" | "namespace" | "has_required_capabilities")
        || META_FILTERS.iter().any(|(k, _)| *k == key)
}
fn list(c: &Ctx, q: &Data, ja: bool, brief: bool) -> Result<Vec<Value>> {
    let permitted = q.flag("has_required_capabilities", false)?;
    let mut metadata_match = true;
    for key in q.0.keys() {
        if key == "meta" || key.starts_with("meta[") {
            let (_, value) = META_FILTERS
                .iter()
                .find(|(k, _)| *k == key)
                .ok_or_else(|| Fault::bad("Unsupported ability metadata filter."))?;
            metadata_match &= q.flag(key, false)? == *value;
        }
    }
    let filter = |name: &str| -> Result<String> {
        let raw =
            q.0.get(name)
                .map_or(Some(""), Value::as_str)
                .ok_or_else(|| Fault::bad("Expected one name."))?;
        if raw.len() > 100
            || !raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err(Fault::bad("Invalid filter name."));
        }
        Ok(raw.to_ascii_lowercase())
    };
    let ns = filter("namespace")?;
    let cat = filter("category")?;
    Ok(ALL
        .iter()
        .copied()
        .filter(|a| {
            metadata_match
                && (!permitted || a.allowed(c))
                && (cat.is_empty() || cat == a.category())
                && (ns.is_empty() || a.name().split_once('/').is_some_and(|(n, _)| n == ns))
        })
        .map(|a| a.describe(c, ja, brief))
        .collect())
}

fn execute(c: &Ctx, r: &Http, ability: Ability) -> Result<Response> {
    if !ability.allowed(c) {
        return Err(Fault(
            if c.user.is_some() {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::UNAUTHORIZED
            },
            "rest_ability_cannot_execute",
            "You may not execute this ability.".into(),
        ));
    }
    let snapshot = c.db.unchecked_transaction()?;
    let data = ability.read(c, &r.q)?;
    snapshot.commit()?;
    Ok(ok(r.q.project(data)?))
}
fn lookup(c: &Ctx, r: &Http, ep: Endpoint, name: &str) -> Result<Response> {
    let actor = c.actor()?;
    let brief = r.q.only("context", &["view", "edit", "embed"], "view")? == "embed";
    let ja = users::locale(c.db, actor.id)? == "ja";
    let items = match ep {
        Endpoint::Categories => CATEGORIES
            .iter()
            .map(|cat| category(c, cat.0, ja, brief))
            .collect::<Result<Vec<_>>>()?,
        Endpoint::Abilities => list(c, &r.q, ja, brief)?,
        Endpoint::Category => return Ok(ok(r.q.project(category(c, name, ja, brief)?)?)),
        Endpoint::Ability => {
            return Ok(ok(r
                .q
                .project(Ability::find(name)?.describe(c, ja, brief))?));
        }
        Endpoint::Run => return Err(Fault::not_found()),
    };
    let mut q = r.q.clone();
    if !q.has("per_page") {
        q.set("per_page", 50);
    }
    collection(&q, items)
}

pub(super) fn route(c: &Ctx, r: &Http, tail: &str) -> Result<Response> {
    let (ep, name) = Endpoint::parse(tail)?;
    let run = if ep == Endpoint::Run {
        Some(Ability::find(name)?)
    } else {
        None
    };
    let allowed = run.map_or(c.user.is_some(), |a| a.allowed(c));
    let mut response = if r.method == Method::OPTIONS {
        ok(r.q.project(ep.descriptor(true))?)
    } else if let Some(ability) = run {
        if !r.read() {
            return Err(Fault(
                StatusCode::METHOD_NOT_ALLOWED,
                "rest_ability_invalid_method",
                "Read-only abilities require GET.".into(),
            ));
        }
        execute(c, r, ability)?
    } else if r.read() {
        lookup(c, r, ep, name)?
    } else {
        return Err(Fault::not_found());
    };
    if allowed {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
    }
    Ok(response)
}
