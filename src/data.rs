//! Parse the common form, JSON and query shapes used by WordPress endpoints.
use crate::error::{Fault, Result};
use chrono::{DateTime, NaiveDateTime, Utc};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

#[derive(Default, Clone)]
pub struct Data(pub Map<String, Value>);

impl Data {
    pub fn form(bytes: &[u8]) -> Result<Self> {
        let mut data = Self::default();
        for (k, v) in url::form_urlencoded::parse(bytes) {
            let indexed = k
                .strip_suffix(']')
                .and_then(|raw| raw.rsplit_once('['))
                .filter(|(_, idx)| idx.bytes().all(|b| b.is_ascii_digit()));
            let array = indexed.is_some();
            let key = indexed.map_or(k.as_ref(), |(name, _)| name);
            if array {
                let slot = data.0.entry(key).or_insert(Value::Array(vec![]));
                slot.as_array_mut()
                    .ok_or_else(|| Fault::bad("Invalid list."))?
                    .push(Value::String(v.into_owned()));
            } else {
                data.0.insert(key.to_owned(), Value::String(v.into_owned()));
            }
            if data.0.len() > 256 {
                return Err(Fault::bad("Too many parameters."));
            }
        }
        Ok(data)
    }
    pub fn parse(ctype: &str, body: &[u8]) -> Result<Self> {
        if body.is_empty() {
            return Ok(Self::default());
        }
        match ctype.split(';').next().unwrap_or("").trim() {
            "application/json" => serde_json::from_slice(body)
                .map(Self)
                .map_err(|_| Fault::bad("Expected a JSON object.")),
            "application/x-www-form-urlencoded" => Self::form(body),
            _ => Err(Fault::bad("Use a JSON object or a URL encoded form.")),
        }
    }
    pub fn has(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }
    pub fn text<'a>(&'a self, k: &str, default: &'a str) -> &'a str {
        self.0
            .get(k)
            .and_then(|v| v.as_str().or_else(|| v.get("raw")?.as_str()))
            .unwrap_or(default)
    }
    pub fn required(&self, k: &str, max: usize) -> Result<&str> {
        let val = self.text(k, "").trim();
        if val.is_empty() || val.len() > max || val.contains('\0') {
            return Err(Fault::bad(format!("Invalid or missing {k}.")));
        }
        Ok(val)
    }
    pub fn number(&self, k: &str, default: i64) -> Result<i64> {
        match self.0.get(k) {
            None => Ok(default),
            Some(v) => v
                .as_i64()
                .or_else(|| v.as_str()?.parse().ok())
                .ok_or_else(|| Fault::bad(format!("Expected integer {k}."))),
        }
    }
    pub fn flag(&self, k: &str, default: bool) -> Result<bool> {
        match self.0.get(k) {
            None => Ok(default),
            Some(Value::Bool(x)) => Ok(*x),
            Some(v) => match v
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string())
                .as_str()
            {
                "true" | "1" | "on" => Ok(true),
                "false" | "0" | "off" | "" => Ok(false),
                _ => Err(Fault::bad(format!("Invalid boolean {k}."))),
            },
        }
    }
    pub fn list(&self, k: &str) -> Result<Vec<String>> {
        fn one(v: &Value) -> Result<String> {
            match v {
                Value::String(s) => Ok(s.trim().to_owned()),
                Value::Number(n) => Ok(n.to_string()),
                _ => Err(Fault::bad("Invalid item in list.")),
            }
        }
        let out = match self.0.get(k) {
            None => vec![],
            Some(Value::Array(a)) => a.iter().map(one).collect::<Result<Vec<_>>>()?,
            Some(v) => one(v)?
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        };
        if out.len() > 100 {
            return Err(Fault::bad("More than 100 items in list."));
        }
        Ok(out)
    }
    pub fn ids(&self, k: &str) -> Result<Vec<i64>> {
        let mut seen = HashSet::new();
        let mut ids = vec![];
        for s in self.list(k)? {
            let id = positive(&s)?;
            if seen.insert(id) {
                ids.push(id)
            }
        }
        Ok(ids)
    }
    pub fn set(&mut self, k: &str, v: impl Into<Value>) {
        self.0.insert(k.into(), v.into());
    }
    pub fn only(&self, k: &str, choices: &[&str], default: &str) -> Result<String> {
        let s = self.text(k, default);
        if !choices.contains(&s) {
            return Err(Fault::bad(format!("Invalid {k}.")));
        }
        Ok(s.to_owned())
    }
    /// Project top-level and nested fields using the REST API's _fields syntax.
    pub fn project(&self, mut value: Value) -> Result<Value> {
        if !self.has("_fields") {
            return Ok(value);
        }
        let fields = self.list("_fields")?;
        // Like rest_filter_response_fields, an empty parsed list disables filtering.
        if fields.is_empty() {
            return Ok(value);
        }
        fn project(v: &mut Value, fields: &[&str]) {
            if let Some(array) = v.as_array_mut() {
                for item in array {
                    project(item, fields)
                }
                return;
            }
            let Some(obj) = v.as_object_mut() else { return };
            let mut selected: HashMap<&str, Vec<&str>> = HashMap::new();
            for field in fields {
                let (root, leaf) = field.split_once('.').unwrap_or((field, ""));
                selected.entry(root).or_default().push(leaf);
            }
            obj.retain(|key, val| {
                let Some(parts) = selected.get(key.as_str()) else {
                    return false;
                };
                if !parts.contains(&"") {
                    project(val, parts)
                }
                true
            });
        }
        project(
            &mut value,
            &fields.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        Ok(value)
    }
}
pub fn positive(v: &str) -> Result<i64> {
    v.parse::<i64>()
        .ok()
        .filter(|x| *x > 0)
        .ok_or_else(|| Fault::bad("Invalid identifier."))
}
pub fn esc(v: &str) -> String {
    v.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub fn plain_html(value: &str) -> String {
    ammonia::Builder::new()
        .tags(HashSet::new())
        .clean(value)
        .to_string()
}
pub fn slug(s: &str) -> String {
    let mut v = String::new();
    let mut dash = false;
    for c in s.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '_' {
            if v.len() + c.len_utf8() + usize::from(dash) > 180 {
                break;
            }
            if dash {
                v.push('-');
                dash = false
            }
            v.push(c)
        } else {
            dash = !v.is_empty()
        }
    }
    v
}
pub fn now() -> String {
    Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}
pub fn date(v: &str) -> Result<String> {
    if let Ok(ts) = DateTime::parse_from_rfc3339(v) {
        return Ok(ts
            .with_timezone(&Utc)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string());
    }
    let stamp = NaiveDateTime::parse_from_str(&v.replace('T', " "), "%Y-%m-%d %H:%M:%S")
        .map_err(|_| Fault::bad("Invalid date/time."))?;
    Ok(stamp.format("%Y-%m-%d %H:%M:%S").to_string())
}
pub fn iso(v: &str) -> String {
    v.replace(' ', "T")
}
pub fn rfc2822(v: &str) -> Result<String> {
    Ok(NaiveDateTime::parse_from_str(v, "%Y-%m-%d %H:%M:%S")
        .map_err(Fault::internal)?
        .and_utc()
        .to_rfc2822())
}
pub fn email(s: &str) -> bool {
    let Some((a, b)) = s.split_once('@') else {
        return false;
    };
    !a.is_empty()
        && b.contains('.')
        && !b.contains('@')
        && !b.starts_with('.')
        && !b.ends_with('.')
        && s.len() <= 254
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}
pub fn link(s: &str) -> Result<&str> {
    if s.is_empty() {
        return Ok(s);
    }
    let u = url::Url::parse(s).map_err(|_| Fault::bad("Invalid URL."))?;
    if !matches!(u.scheme(), "http" | "https") || !u.username().is_empty() || u.password().is_some()
    {
        return Err(Fault::bad("Invalid URL."));
    }
    Ok(s)
}
#[derive(Clone, Copy)]
pub struct Page {
    pub n: i64,
    pub size: i64,
    pub offset: i64,
}
impl Page {
    pub fn new(q: &Data) -> Result<Self> {
        let n = q.number("page", 1)?;
        let size = q.number("per_page", 10)?;
        if !(1..=1_000_000).contains(&n) || !(1..=100).contains(&size) {
            return Err(Fault::bad("Invalid pagination."));
        }
        let offset = q.number("offset", (n - 1) * size)?;
        if !(0..=100_000_000).contains(&offset) {
            return Err(Fault::bad("Invalid offset."));
        }
        Ok(Self { n, size, offset })
    }
    pub fn pages(&self, total: i64) -> i64 {
        (total + self.size - 1) / self.size
    }
}
