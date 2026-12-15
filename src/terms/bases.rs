//! Literal, site-local category and tag prefixes. No pattern evaluation.
//! Defaults remain aliases so pre-migration links keep working.
use super::{Connection, Fault, Result, db, path_name, slug};
use crate::extensions::Registry;
use percent_encoding::percent_decode_str;

pub(crate) const KEYS: [&str; 2] = ["category_base", "tag_base"];

fn root(path: &str) -> &str {
    path.split('/').next().unwrap_or("")
}

pub(crate) fn normalize(key: &str, input: &str) -> Result<String> {
    if input.is_empty() {
        return Ok(String::new());
    }
    let invalid = || {
        Fault::bad(
            "Use one to four local slug segments for a category or tag base, or leave it blank.",
        )
    };
    if input.len() > 720 || input.contains("//") {
        return Err(invalid());
    }
    let mut parts = vec![];
    for value in input.trim_matches('/').split('/') {
        let part = percent_decode_str(value)
            .decode_utf8()
            .map_err(|_| invalid())?;
        if part.is_empty() || slug(&part) != part || parts.len() == 4 {
            return Err(invalid());
        }
        parts.push(part);
    }
    let result = parts.join("/");
    if result.len() > 240 {
        return Err(invalid());
    }
    if matches!(
        (key, result.as_str()),
        ("category_base", "category") | ("tag_base", "tag")
    ) {
        return Ok(String::new());
    }
    let first = root(&result);
    if first.starts_with("wp-")
        || first.bytes().all(|c| c.is_ascii_digit())
        || matches!(
            first,
            "sites"
                | "assets"
                | "feed"
                | "tag"
                | "category"
                | "page"
                | "comments"
                | "comment"
                | "author"
                | "search"
                | "healthz"
                | "rss"
                | "rss2"
                | "atom"
                | "rdf"
        )
        || parts.iter().any(|v| v.as_ref() == "feed")
    {
        return Err(invalid());
    }
    Ok(result)
}

fn configured(db: &Connection, key: &str) -> Result<String> {
    let value = db::opt(db, key, "")?;
    Ok(normalize(key, &value).unwrap_or_default())
}

pub(super) fn prefix(db: &Connection, tax: &str) -> String {
    let key = match tax {
        "category" => "category_base",
        "post_tag" => "tag_base",
        _ => return path_name(tax).to_owned(),
    };
    configured(db, key)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| path_name(tax).into())
}

pub(super) fn custom<'a>(
    db: &Connection,
    path: &'a str,
) -> Result<Option<(&'static str, &'a str)>> {
    for (key, tax) in [("category_base", "category"), ("tag_base", "post_tag")] {
        let base = configured(db, key)?;
        if !base.is_empty()
            && let Some(tail) = path
                .strip_prefix(&base)
                .and_then(|rest| rest.strip_prefix('/'))
        {
            return Ok(Some((tax, tail)));
        }
    }
    Ok(None)
}

pub(crate) fn reserved_roots(db: &Connection) -> Result<[String; 2]> {
    Ok([
        root(&configured(db, KEYS[0])?).into(),
        root(&configured(db, KEYS[1])?).into(),
    ])
}

fn starts_with_path(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|s| s.starts_with('/'))
}

/// Validate the final set, not field-by-field: swapping two bases in one
/// settings request must not fail because of transient intermediate state.
pub(crate) fn validate(
    db: &Connection,
    registry: &Registry,
    category: Option<&str>,
    tag: Option<&str>,
    permalink: Option<&str>,
) -> Result<()> {
    let fetch = |key: &str, override_value: Option<&str>| -> Result<String> {
        match override_value {
            Some(value) => Ok(value.into()),
            None => db::opt(db, key, ""),
        }
    };
    let cat = fetch(KEYS[0], category)?;
    let tag = fetch(KEYS[1], tag)?;
    let post = fetch("permalink_structure", permalink)?;
    if !cat.is_empty()
        && !tag.is_empty()
        && (starts_with_path(&cat, &tag) || starts_with_path(&tag, &cat))
    {
        return Err(Fault::conflict("Category and tag bases must not overlap."));
    }
    for base in [cat, tag] {
        if base.is_empty() {
            continue;
        }
        let first = root(&base);
        if registry.reserved(first) || starts_with_path(post.trim_matches('/'),&base) ||
            db.query_row("SELECT EXISTS(SELECT 1 FROM wp_posts WHERE post_name=? AND (post_type='post' OR (post_type='page' AND post_parent=0)))",
            [first],|r|r.get::<_,bool>(0))? {
            return Err(Fault::conflict("The archive base conflicts with a post, root page, permalink prefix or extension."));
        }
    }
    Ok(())
}
