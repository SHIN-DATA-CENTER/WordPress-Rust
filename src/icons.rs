//! The same immutable, public-only 7.2 catalog backs REST and core/icon.
//! No SVG can enter through a post attribute, upload, theme or network lookup.
use crate::data::esc;
use serde_json::Value;
use std::sync::LazyLock;

pub(crate) static PUBLIC: LazyLock<Vec<Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/icons.json")))
        .expect("pinned WordPress icon catalog")
});

pub(crate) fn find(name: &str) -> Option<&'static Value> {
    PUBLIC.iter().find(|icon| icon["name"] == name)
}

/// Render the same static shape as a self-hosted thumbnail, with no inline
/// styles or request-supplied attributes. Unknown names never reach the disk.
pub(crate) fn asset(slug: &str) -> Option<String> {
    let icon = find(&format!("core/{slug}"))?;
    Some(
        icon["content"]
            .as_str()?
            .replace("style=\"fill: none\"", "fill=\"none\""),
    )
}

pub(crate) fn render(attrs: &Value) -> Option<String> {
    let icon = find(attrs["icon"].as_str()?)?;
    let svg = icon["content"].as_str()?.trim();
    let (_, paths) = svg.strip_suffix("</svg>")?.split_once('>')?;
    let label = attrs["ariaLabel"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(256)
        .collect::<String>();
    let alt = if label.is_empty() {
        "aria-hidden=\"true\" focusable=\"false\"".to_owned()
    } else {
        format!(r#"role="img" aria-label="{}""#, esc(&label))
    };
    let alignment = match attrs["align"].as_str() {
        Some("left") => " alignleft",
        Some("right") => " alignright",
        Some("center") => " aligncenter",
        _ => "",
    };
    let size = attrs["style"]["dimensions"]["width"]
        .as_str()
        .and_then(|v| v.strip_suffix("px"))
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|n| (1..=512).contains(n))
        .unwrap_or(24);
    let factor = |v: &Value| {
        if v == true || matches!(v.as_str(), Some("true" | "1")) {
            -1
        } else {
            1
        }
    };
    let x = factor(&attrs["flipHorizontal"]);
    let y = factor(&attrs["flipVertical"]);
    let raw = &attrs["rotation"];
    let rotation = raw
        .as_f64()
        .or_else(|| raw.as_str()?.parse().ok())
        .filter(|v| v.is_finite())
        .map_or(0, |v| (v % 360.) as i32);
    // Use presentation attributes and a bounded group transform instead of
    // injecting the source block's CSS. The catalog shares a 24x24 view box.
    let shape = if (rotation, x, y) == (0, 1, 1) {
        paths.to_owned()
    } else {
        format!(
            r#"<g transform="translate(12 12) rotate({rotation}) scale({x} {y}) translate(-12 -12)">{paths}</g>"#
        )
    };
    Some(format!(
        r#"<div class="wp-block-icon{alignment}"><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="{size}" height="{size}" fill="none" stroke="currentColor" stroke-width="1.5" {alt}>{shape}</svg></div>"#
    ))
}
