//! Native fragments. Editor-authored HTML never receives permission
//! to create forms or raw SVG. Only an inert marker from this render can be
//! replaced by a site-scoped form, pinned icon or rebuilt formula after sanitization.
use super::{Ctx, LazyLock, Regex, Value, esc, yes};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Fragments(BTreeMap<String, String>);

impl Fragments {
    pub(super) fn insert(&mut self, fragment: String) -> String {
        let key = crate::auth::random();
        let marker = format!(r#"<div class="wpr-control-{key}"></div>"#);
        self.0.insert(key, fragment);
        marker
    }

    pub(super) fn finish(self, html: String) -> String {
        if self.0.is_empty() {
            return html;
        }
        static CONTROL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"<div class="wpr-control-([0-9a-f]{64})"></div>"#).unwrap()
        });
        CONTROL
            .replace_all(&html, |cap: &regex::Captures| {
                self.0
                    .get(&cap[1])
                    .map_or_else(|| cap[0].to_owned(), Clone::clone)
            })
            .into_owned()
    }
}

pub(super) fn show_label(attrs: &Value) -> bool {
    !(attrs["showLabel"] == false || attrs["showLabel"] == "false" || attrs["showLabel"] == "0")
}

pub(crate) fn search(c: &Ctx, lang: &str, attrs: &Value) -> String {
    let (search, hint) = if lang == "ja" {
        ("検索", "記事を検索")
    } else {
        ("Search", "Find a story")
    };
    let text = |key: &str, default: &str| {
        let raw = attrs[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default);
        esc(&raw
            .chars()
            .filter(|ch| !ch.is_control())
            .take(160)
            .collect::<String>())
    };
    let label = text("label", search);
    let title = text("buttonText", search);
    let placeholder = text("placeholder", hint);
    let shown = show_label(attrs);
    let label_class = if shown {
        "wp-block-search__label"
    } else {
        "wp-block-search__label wpr-screen-reader"
    };
    let button = if attrs["buttonPosition"] == "no-button" {
        String::new()
    } else if yes(&attrs["buttonUseIcon"]) {
        format!(
            r#"<button class="wp-block-search__button" type="submit" aria-label="{title}"><span aria-hidden="true">🔍</span></button>"#
        )
    } else {
        format!(r#"<button class="wp-block-search__button" type="submit">{title}</button>"#)
    };
    // Never turn arbitrary source query parameters into form fields.
    let mut filter = String::new();
    if let Some(kind) = attrs["query"]["post_type"]
        .as_str()
        .filter(|s| c.registry.public(s))
    {
        filter = format!(
            r#"<input type="hidden" name="post_type" value="{}">"#,
            esc(kind)
        );
    }
    let aria = text("ariaLabel", "");
    let name = if aria.is_empty() {
        String::new()
    } else {
        format!(r#" aria-label="{aria}""#)
    };
    let fields = format!(
        r#"<label><span class="{label_class}">{label}</span><input class="wp-block-search__input" name="s" type="search" placeholder="{placeholder}" required></label>{filter}{button}"#
    );
    if attrs["tagName"] == "search" {
        format!(
            r#"<search class="wp-block-search"{name}><form method="get" action="{}/">{fields}</form></search>"#,
            c.prefix
        )
    } else {
        format!(
            r#"<form class="wp-block-search" method="get" action="{}/" role="search"{name}>{fields}</form>"#,
            c.prefix
        )
    }
}

/// Link to an account screen, not a form. This block does not include a
/// password field or session nonce in articles, feeds or REST representations.
pub(crate) fn account(c: &Ctx, lang: &str, post: Option<i64>) -> String {
    let signed_in = c.user.as_ref().is_some_and(|user| !user.application);
    let (state, label) = match (signed_in, lang) {
        (true, "ja") => ("logged-in", "ログアウト"),
        (false, "ja") => ("logged-out", "ログイン"),
        (true, _) => ("logged-in", "Log out"),
        (false, _) => ("logged-out", "Log in"),
    };
    let mut url = format!("{}/wp-login.php", c.prefix);
    if signed_in {
        url.push_str("?action=logout");
    }
    if let Some(id) = post.filter(|id| *id > 0) {
        url.push(if signed_in { '&' } else { '?' });
        url.push_str(&format!("wpr_return={id}"));
    }
    format!(
        r#"<div class="wp-block-loginout {state}"><a href="{}">{label}</a></div>"#,
        esc(&url)
    )
}
