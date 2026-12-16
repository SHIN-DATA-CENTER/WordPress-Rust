//! Small, typed theme.json-style overrides. No raw CSS is persisted or served.
use crate::{
    auth::{self, Role},
    db,
    error::{Fault, Result},
    layouts::{self, Change},
    themes,
    web::{Ctx, Http, collection, content, ok},
};
use axum::response::Response;
use serde_json::{Value, json};
use std::fmt::Write as _;

const KEY: &str = "global-styles";
const COLOR: &[&str] = &[
    "/styles/color/background",
    "/styles/color/text",
    "/styles/elements/link/color/text",
];
const DIMENSIONS: &[(&str, u16, u16)] = &[
    ("/styles/typography/fontSize", 12, 32),
    ("/settings/layout/contentSize", 320, 1800),
    ("/settings/layout/wideSize", 480, 2400),
];
fn stable_id(theme: &str) -> Result<i64> {
    // A stable, JS-safe native identifier; never an upstream post ID.
    i64::from_str_radix(&auth::digest(&format!("global-styles:{theme}"))[..12], 16)
        .map_err(Fault::internal)
}
fn validate(node: &Value, path: &str) -> Result<()> {
    if COLOR.contains(&path) {
        if node.as_str().is_some_and(|s| {
            s.len() == 7
                && s.starts_with('#')
                && s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        }) {
            return Ok(());
        }
        return Err(Fault::bad("Use six-digit hex colors, e.g. #145168."));
    }
    if let Some((_, min, max)) = DIMENSIONS.iter().find(|(k, _, _)| *k == path) {
        if node
            .as_str()
            .and_then(|s| s.strip_suffix("px"))
            .filter(|s| s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u16>().ok())
            .is_some_and(|size| (*min..=*max).contains(&size))
        {
            return Ok(());
        }
        return Err(Fault::bad(format!("Use a size from {min}px to {max}px.")));
    }
    if !matches!(
        path,
        "" | "/styles"
            | "/styles/color"
            | "/styles/elements"
            | "/styles/elements/link"
            | "/styles/elements/link/color"
            | "/styles/typography"
            | "/settings"
            | "/settings/layout"
    ) {
        return Err(Fault::bad("Unsupported theme style property."));
    }
    for (key, value) in node
        .as_object()
        .ok_or_else(|| Fault::bad("Expected a style object."))?
    {
        if key.is_empty() || !key.bytes().all(|v| v.is_ascii_alphabetic()) {
            return Err(Fault::bad("Invalid style key."));
        }
        validate(value, &format!("{path}/{key}"))?;
    }
    Ok(())
}
fn check(next: &Value) -> Result<()> {
    validate(next, "")?;
    let size = |index: usize| {
        next.pointer(DIMENSIONS[index].0)?
            .as_str()?
            .strip_suffix("px")?
            .parse::<u16>()
            .ok()
    };
    if let (Some(narrow), Some(wide)) = (size(1), size(2))
        && narrow > wide
    {
        return Err(Fault::bad("Content size must not exceed wide size."));
    }

    Ok(())
}
pub(crate) fn from_wordpress(raw: &str) -> Result<String> {
    let mut value: Value =
        serde_json::from_str(raw).map_err(|_| Fault::bad("Invalid global styles JSON."))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| Fault::bad("Expected a theme.json object."))?;
    if let Some(version) = object.remove("version")
        && !matches!(version.as_i64(), Some(1..=3))
    {
        return Err(Fault::bad("Unsupported theme.json version."));
    }
    object.remove("isGlobalStylesUserThemeJSON");
    object.remove("$schema");
    if !object.contains_key("styles") && !object.contains_key("settings") {
        return Err(Fault::bad("No supported settings or styles."));
    }
    object.entry("styles").or_insert(json!({}));
    object.entry("settings").or_insert(json!({}));
    check(&value)?;
    if css(&value).is_empty() {
        return Err(Fault::bad("No supported global styles."));
    }
    Ok(value.to_string())
}
/// Canonical saved native style JSON only; the more permissive upstream
/// import parser may normalize or discard metadata, which is inappropriate
/// for a byte-preserving transfer between native editors.
pub(crate) fn transfer(raw: &str) -> Result<String> {
    let value: Value =
        serde_json::from_str(raw).map_err(|_| Fault::bad("Invalid native style data."))?;
    let canonical = value.to_string();
    if !value["styles"].is_object() || !value["settings"].is_object() || canonical != raw {
        return Err(Fault::bad("Expected the canonical native style object."));
    }
    check(&value)?;
    Ok(css(&value))
}
fn model(change: &Change) -> Result<Value> {
    let value = match &change.raw {
        None => json!({"styles":{},"settings":{}}),
        Some(raw) => serde_json::from_str(raw).map_err(|_| Fault::bad("Invalid global styles."))?,
    };
    validate(&value, "")?;
    Ok(value)
}
pub(crate) fn for_export(c: &Ctx, theme: &str) -> Result<Value> {
    let change = layouts::selected(c.db, theme, KEY)?;
    let v = model(&change)?;
    check(&v)?;
    if !v["styles"].is_object() || !v["settings"].is_object() {
        return Err(Fault::conflict("Incomplete global styles."));
    }
    Ok(v)
}
fn merge(current: &mut Value, changes: &Value, level: usize) -> Result<()> {
    if level > 6 {
        return Err(Fault::bad("Style nesting limit exceeded."));
    }
    if let Some(items) = changes.as_object() {
        if !current.is_object() {
            *current = json!({});
        }
        let map = current
            .as_object_mut()
            .ok_or_else(|| Fault::bad("Expected an object."))?;
        for (key, new) in items {
            if new.is_null() {
                map.remove(key);
            } else {
                merge(
                    map.entry(key.clone()).or_insert(Value::Null),
                    new,
                    level + 1,
                )?;
            }
        }
    } else {
        *current = changes.clone();
    }
    Ok(())
}
fn describe(change: &Change, theme: &str) -> Result<Value> {
    let mut v = model(change)?;
    v["id"] = json!(stable_id(theme)?);
    v["theme"] = json!(theme);
    v["version"] = json!(change.version);
    v["modified"] = change.date();
    v["source"] = json!(if change.raw.is_some() {
        "custom"
    } else {
        "theme"
    });
    Ok(v)
}
fn css(v: &Value) -> String {
    let mut s = String::new();
    if let Some(color) = v.pointer(COLOR[0]).and_then(Value::as_str) {
        writeln!(s, "body.site{{--paper:{color};background-color:{color}}}").unwrap();
    }
    if let Some(color) = v.pointer(COLOR[1]).and_then(Value::as_str) {
        writeln!(s, "body.site{{--ink:{color};color:{color}}}").unwrap();
    }
    if let Some(color) = v.pointer(COLOR[2]).and_then(Value::as_str) {
        writeln!(
            s,
            "body.site{{--accent:{color}}}body.site a:not(.button){{color:{color}}}"
        )
        .unwrap();
    }
    if let Some(size) = v.pointer(DIMENSIONS[0].0).and_then(Value::as_str) {
        writeln!(
            s,
            "body.site,body.site .prose,body.site .summary{{font-size:{size}}}"
        )
        .unwrap();
    }
    if let Some(size) = v.pointer(DIMENSIONS[1].0).and_then(Value::as_str) {
        writeln!(s, "body.site .single,body.site .prose{{max-width:{size}}}").unwrap();
    }
    if let Some(size) = v.pointer(DIMENSIONS[2].0).and_then(Value::as_str) {
        writeln!(
            s,
            "body.site main,body.site .mast,body.site .foot{{max-width:{size}}}"
        )
        .unwrap();
    }
    s
}
pub fn stylesheet(c: &Ctx) -> Result<Response> {
    let theme = themes::active(c.db)?.slug;
    let data = model(&layouts::selected(c.db, &theme, KEY)?)?;
    let mut stylesheet = css(&data);
    stylesheet.push_str(&crate::fonts::css(c));
    Ok(content("text/css; charset=utf-8", stylesheet))
}
pub fn link(c: &Ctx, theme: &str) -> Result<String> {
    if layouts::selected(c.db, theme, KEY)?.raw.is_none() && crate::fonts::css(c).is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        r#"<link rel="stylesheet" href="{}/assets/site-style.css">"#,
        c.prefix
    ))
}
pub fn route(c: &Ctx, r: &Http, parts: &[&str]) -> Result<Response> {
    c.require(Role::Administrator)?;
    let theme = themes::active(c.db)?.slug;
    let ident = stable_id(&theme)?.to_string();
    if let ["themes", slug] = parts
        && r.read()
        && *slug == theme
    {
        return Ok(ok(r.q.project(describe(
            &layouts::selected(c.db, &theme, KEY)?,
            &theme,
        )?)?));
    }
    let Some((id, tail)) = parts.split_first() else {
        return Err(Fault::not_found());
    };
    if **id != ident {
        return Err(Fault::not_found());
    }
    if r.read() {
        return match tail {
            [] => Ok(ok(r.q.project(describe(
                &layouts::selected(c.db, &theme, KEY)?,
                &theme,
            )?)?)),
            ["revisions"] | ["revisions", _] => {
                let items = layouts::history(c.db, &theme, KEY)?
                    .iter()
                    .map(|change| {
                        let mut item = describe(change, &theme)?;
                        item["id"] = json!(change.version);
                        item["author"] = json!(change.author);
                        item["parent"] = json!(stable_id(&theme)?);
                        Ok(item)
                    })
                    .collect::<Result<Vec<_>>>()?;
                if let Some(id) = tail.get(1) {
                    let wanted = crate::data::positive(id)?;
                    let item = items
                        .into_iter()
                        .find(|v| v["id"] == wanted)
                        .ok_or_else(Fault::not_found)?;
                    return Ok(ok(r.q.project(item)?));
                }
                collection(&r.q, items)
            }
            _ => Err(Fault::not_found()),
        };
    }
    db::atomic(c.db, || {
        let current = layouts::selected(c.db, &theme, KEY)?;
        let raw = match tail {
            [] if r.body.flag("reset", false)? => None,
            [] => {
                if !r.body.has("styles") && !r.body.has("settings") {
                    return Err(Fault::bad("Supply styles or settings."));
                }
                let mut next = model(&current)?;
                for name in ["styles", "settings"] {
                    if let Some(patch) = r.body.0.get(name) {
                        if !patch.is_object() {
                            return Err(Fault::bad("Use an object of style changes."));
                        }
                        merge(&mut next[name], patch, 0)?;
                    }
                }
                check(&next)?;
                Some(next.to_string())
            }
            ["revisions", rev, "restore"] => {
                let rev = crate::data::positive(rev)?;
                let old = layouts::history(c.db, &theme, KEY)?
                    .into_iter()
                    .find(|v| v.version == rev)
                    .ok_or_else(Fault::not_found)?;
                model(&old)?;
                old.raw
            }
            _ => return Err(Fault::not_found()),
        };
        let saved = layouts::save(c, r, &theme, KEY, raw)?;
        Ok(ok(describe(&saved, &theme)?))
    })
}
