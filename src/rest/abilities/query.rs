//! Bounded native queries for two specific ability names. Filtering and
//! authorization precede counting, ordering and paging. The query syntax never
//! accepts operator names, SQL fragments, arbitrary metadata or field aliases.
mod content;
mod schema;
mod users;

use super::{Ctx, Data, Fault, Result, Value, json};
use crate::{data::Page, query::Filter};
use axum::http::StatusCode;
use std::collections::BTreeSet;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Query {
    Users,
    Content,
}

const USER_DEFAULT: &[&str] = &["id", "name", "link", "slug", "avatar_urls"];
const CONTENT_DEFAULT: &[&str] = &["id", "type", "status", "date", "slug", "title.rendered"];
const STATUSES: &[&str] = &["publish", "draft", "pending", "private", "future"];
const TYPES: &[&str] = &["post", "page"];
const MAX_BYTES: usize = 8 * 1024 * 1024;

fn denied() -> Fault {
    Fault(
        StatusCode::FORBIDDEN,
        "rest_ability_cannot_execute",
        "You may not use these filters.".into(),
    )
}
fn invalid() -> Fault {
    Fault::bad("Invalid query input. See the named ability's input schema.")
}

fn strings(v: &Value) -> Result<Vec<String>> {
    let list = v
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 100)
        .ok_or_else(invalid)?;
    let mut seen = BTreeSet::new();
    list.iter()
        .map(|item| {
            let text = item
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 255
                        && *s == s.trim()
                        && !s.chars().any(char::is_control)
                })
                .ok_or_else(invalid)?;
            if !seen.insert(text) {
                return Err(invalid());
            }
            Ok(text.to_owned())
        })
        .collect()
}

fn number(value: &str, min: i64) -> Result<i64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    value
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= min)
        .ok_or_else(invalid)
}

struct Request {
    where_: Data,
    fields: Data,
    page: Page,
    specific: bool,
}
impl Request {
    fn parse(kind: Query, q: &Data) -> Result<Self> {
        let mut where_ = Data::default();
        let mut fields = None;
        let mut pagination = Data::default();
        for (key, v) in &q.0 {
            let text = || v.as_str().ok_or_else(invalid);
            match key.as_str() {
                "input[fields]" => {
                    let values = strings(v)?;
                    let known = kind.paths();
                    if values.len() > known.len() || values.iter().any(|k| !known.contains(k)) {
                        return Err(invalid());
                    }
                    fields = Some(values);
                }
                "input[pagination][page]" => pagination.set("page", number(text()?, 1)?),
                "input[pagination][per_page]" => pagination.set("per_page", number(text()?, 1)?),
                "input[where][ids]" => {
                    let ids = strings(v)?
                        .into_iter()
                        .map(|s| number(&s, 1))
                        .collect::<Result<Vec<_>>>()?;
                    if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
                        return Err(invalid());
                    }
                    where_.set("include", json!(ids));
                }
                "input[where][slugs]" => {
                    let mut slugs = strings(v)?;
                    if kind == Query::Content {
                        for s in &mut slugs {
                            *s = crate::data::slug(s);
                            if s.is_empty() {
                                return Err(invalid());
                            }
                        }
                    }
                    where_.set("slug", json!(slugs));
                }
                "input[where][roles]" if kind == Query::Users => {
                    let roles = strings(v)?;
                    if roles.iter().any(|s| {
                        !crate::users::collection::ROLES
                            .iter()
                            .any(|role| role.as_str() == s)
                    }) {
                        return Err(invalid());
                    }
                    where_.set("roles", json!(roles));
                }
                "input[where][usernames]" if kind == Query::Users => {
                    where_.set("usernames", json!(strings(v)?))
                }
                "input[where][has_published_posts]" if kind == Query::Users => {
                    if matches!(v.as_str(), Some("true" | "1")) {
                        where_.set("has_published_posts", true);
                    } else {
                        let names = strings(v)?;
                        if names.iter().any(|s| !TYPES.contains(&s.as_str())) {
                            return Err(invalid());
                        }
                        where_.set("has_published_posts", json!(names));
                    }
                }
                "input[where][type]" if kind == Query::Content => {
                    if !TYPES.contains(&text()?) {
                        return Err(invalid());
                    }
                    where_.set("type", text()?);
                }
                "input[where][author][id]" if kind == Query::Content => {
                    where_.set("author", number(text()?, 1)?)
                }
                "input[where][author][slug]" if kind == Query::Content => {
                    let s = text()?;
                    if s.trim().is_empty() || s.len() > 255 {
                        return Err(invalid());
                    }
                    where_.set("author_slug", s);
                }
                "input[where][parent]" if kind == Query::Content => {
                    where_.set("parent", number(text()?, 0)?)
                }
                "input[where][status]" if kind == Query::Content => {
                    let statuses = strings(v)?;
                    if statuses.iter().any(|s| !STATUSES.contains(&s.as_str())) {
                        return Err(invalid());
                    }
                    where_.set("status", json!(statuses));
                }
                k if k == "input" || k.starts_with("input[") => return Err(invalid()),
                _ => {}
            }
        }
        if kind == Query::Content
            && (!where_.has("type") || where_.has("parent") && where_.text("type", "") != "page")
        {
            return Err(invalid());
        }
        let specific = where_.has("include") || where_.has("slug") || where_.has("usernames");
        if specific && !pagination.has("per_page") {
            pagination.set("per_page", 100);
        }
        let mut names = fields.unwrap_or_else(|| {
            let defaults = if kind == Query::Users {
                USER_DEFAULT
            } else {
                CONTENT_DEFAULT
            };
            defaults.iter().map(|s| s.to_string()).collect()
        });
        if !names.iter().any(|s| s == "id") {
            names.push("id".into());
        }
        let mut fields = Data::default();
        fields.set("_fields", json!(names));
        Ok(Self {
            where_,
            fields,
            page: Page::new(&pagination)?,
            specific,
        })
    }
    fn select(&self) -> Result<Filter> {
        let mut f = Filter::default();
        f.ids(&self.where_, "ID")?;
        Ok(f)
    }
}
fn date(c: &Ctx, raw: &str) -> Value {
    match c.clock.zone.local(raw) {
        Ok(local) => json!({"site":local.to_rfc3339(),"gmt":local.to_utc().to_rfc3339()}),
        Err(_) => json!({"site":null,"gmt":null}),
    }
}
impl Query {
    pub(super) fn read(self, c: &Ctx, q: &Data) -> Result<Value> {
        let req = Request::parse(self, q)?;
        let (total, ids) = match self {
            Self::Content => content::select(c, &req)?,
            Self::Users => users::select(c, &req)?,
        };
        let pages = req.page.pages(total);
        if total > 0 && req.page.n > pages {
            return Err(Fault(
                StatusCode::NOT_FOUND,
                match self {
                    Self::Content => "content_invalid_page_number",
                    Self::Users => "users_invalid_page_number",
                },
                "Page exceeds the available results.".into(),
            ));
        }
        let mut items = Vec::with_capacity(ids.len());
        let mut bytes = 0;
        for id in ids {
            let item = match self {
                Self::Content => content::render(c, &req, id)?,
                Self::Users => users::render(c, &req, id)?,
            };
            let mut item = req.fields.project(item)?;
            // Omit nested containers when none of the selected children were readable.
            if self == Self::Content {
                for name in ["title", "excerpt", "content"] {
                    if item[name].as_object().is_some_and(|m| m.is_empty()) {
                        item.as_object_mut().unwrap().remove(name);
                    }
                }
            }
            bytes += serde_json::to_vec(&item).map_err(Fault::internal)?.len();
            if bytes > MAX_BYTES {
                return Err(Fault::bad("Use fewer fields or a smaller page."));
            }
            items.push(item);
        }
        Ok(json!({"items":items,"pagination":{"total":total,"total_pages":pages}}))
    }
}
