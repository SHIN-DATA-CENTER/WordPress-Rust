//! Post-list presentation. Re-evaluate access when expanding truncated loop
//! rows; never use saved remote URLs as substitutes for public attachments.
use super::{
    Block, Ctx, Post, Renderer, Result, Value,
    author::align,
    latest::{literal, text},
    media, number, posts, published_reference, tree, yes,
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Cache {
    // A draft preview can share an ID with the published post in a loop.
    source: HashMap<(i64, bool), Source>,
    bytes: usize,
}
struct Source {
    excerpt: String,
    first_image: Option<i64>,
}
const LIMIT: usize = 16 * 1024 * 1024;

fn first_image(nodes: &[Block]) -> Option<i64> {
    for node in nodes {
        let Block::Part { kind, attrs, inner } = node else {
            continue;
        };
        // Never chase pattern references, external markup, bindings, or
        // dynamic queries. These use a different post/media context.
        if kind == "image" && !attrs["metadata"]["bindings"].is_object() {
            let id = number(&attrs["id"], 0);
            if id > 0 {
                return Some(id);
            }
        } else if matches!(
            kind.as_str(),
            "group" | "columns" | "column" | "gallery" | "details" | "quote" | "post-content"
        ) && let Some(id) = first_image(inner)
        {
            return Some(id);
        }
    }
    None
}

fn target(a: &Value) -> &'static str {
    if a["linkTarget"] == "_blank" {
        " target=\"_blank\""
    } else {
        ""
    }
}

pub(super) fn title_link(url: &str, title: &str, a: &Value) -> String {
    format!(
        "<a href=\"{}\"{}>{}</a>",
        literal(url),
        target(a),
        literal(title)
    )
}

pub(super) fn read_more(c: &Ctx, p: &Post, a: &Value) -> Result<String> {
    if p.id <= 0 {
        return Ok(String::new());
    }
    let label = a["content"]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or(if c.clock.japanese {
            "続きを読む"
        } else {
            "Read more"
        });
    let accessible = if p.title.is_empty() {
        literal(label)
    } else {
        format!("{}: {}", literal(label), literal(&p.title))
    };
    Ok(format!(
        r#"<a class="wp-block-read-more" href="{}"{} aria-label="{accessible}">{}</a>"#,
        literal(&p.link(c)?),
        target(a),
        literal(label)
    ))
}

pub(super) fn terms(a: &Value, links: &[String], tax: &str) -> String {
    if links.is_empty() {
        return String::new();
    }
    let side = |key: &str| {
        a[key]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| {
                format!(
                    r#"<span class="wp-block-post-terms__{key}">{}</span>"#,
                    literal(s)
                )
            })
            .unwrap_or_default()
    };
    let sep = a["separator"].as_str().unwrap_or(", ");
    let sep = if sep.is_empty() { " " } else { sep };
    let sep = format!(
        r#"<span class="wp-block-post-terms__separator">{}</span>"#,
        literal(sep)
    );
    format!(
        r#"<div class="taxonomy-{} wp-block-post-terms{}">{}{}{}</div>"#,
        literal(tax),
        align(a),
        side("prefix"),
        links.join(&sep),
        side("suffix")
    )
}

pub(super) fn query_title(c: &Ctx, kind: &str, a: &Value) -> String {
    // A singular content renderer has no global archive or search context.
    // Do not infer either from a display attribute or a local search filter.
    if a["type"] != "post-type" {
        return String::new();
    }
    let ja = c.clock.japanese;
    let name = match kind {
        "post" => {
            if ja {
                "投稿"
            } else {
                "Post"
            }
        }
        "page" => {
            if ja {
                "固定ページ"
            } else {
                "Page"
            }
        }
        _ => match c.registry.types.get(kind) {
            Some(label) => label.as_str(),
            None => return String::new(),
        },
    };
    let name = literal(name);
    let label = if !a["showPrefix"].is_null() && !yes(&a["showPrefix"]) {
        name
    } else if ja {
        format!("投稿タイプ: 「{name}」")
    } else {
        format!("Post Type: “{name}”")
    };
    let level = number(&a["level"], 1).clamp(1, 6);
    format!(
        r#"<h{level} class="wp-block-query-title{}">{label}</h{level}>"#,
        align(a)
    )
}

impl Cache {
    fn load(&mut self, c: &Ctx, p: &Post, row: bool, images: bool) -> Result<Option<&Source>> {
        if !c.registry.public(&p.kind) || !p.unlocked(c) || row && p.protected {
            return Ok(None);
        }
        let key = (p.id, row);
        if self
            .source
            .get(&key)
            .is_none_or(|src| images && src.first_image.is_none())
        {
            if self.bytes >= LIMIT {
                return Ok(None);
            }
            let stored;
            let full = if row {
                let Some(item) = published_reference(c, &p.kind, p.id)? else {
                    return Ok(None);
                };
                stored = item;
                &stored
            } else {
                p
            };
            self.bytes += full.content.len() + full.excerpt.len();
            if self.bytes > LIMIT {
                return Ok(None);
            }
            let manual = !full.excerpt.trim().is_empty();
            let raw = if manual {
                full.excerpt.as_str()
            } else {
                posts::sections::teaser(&full.content)
            };
            let image = images.then(|| {
                tree(&full.content)
                    .ok()
                    .and_then(|nodes| first_image(&nodes))
                    .unwrap_or(0)
            });
            self.source.insert(
                key,
                Source {
                    excerpt: text::excerpt(raw, 501, c.clock.japanese).0,
                    first_image: image,
                },
            );
        }
        Ok(self.source.get(&key))
    }
}

impl Renderer<'_, '_> {
    pub(super) fn excerpt(&mut self, p: &Post, a: &Value, row: bool) -> Result<String> {
        if p.id <= 0 && p.status != "draft" {
            return Ok(String::new());
        }
        let c = self.c;
        let Some(source) = self.cards.load(c, p, row, false)? else {
            return Ok(String::new());
        };
        let n = number(&a["excerptLength"], 55).clamp(1, 500) as usize;
        // Reuse the sanitized visible-text prefix for repeated block instances.
        // The one extra unit cached above distinguishes exactly n from >n.
        let (summary, trimmed) = if c.clock.japanese {
            let mut it = source.excerpt.chars();
            (it.by_ref().take(n).collect::<String>(), it.next().is_some())
        } else {
            let mut it = source.excerpt.split_whitespace();
            (
                it.by_ref().take(n).collect::<Vec<_>>().join(" "),
                it.next().is_some(),
            )
        };
        let mut body = literal(&summary);
        if trimmed {
            body.push('…')
        }
        if let Some(label) = a["moreText"].as_str().filter(|t| !t.is_empty())
            && p.id > 0
        {
            if a["showMoreOnNewLine"].is_null() || yes(&a["showMoreOnNewLine"]) {
                body.push_str(r#"</p><p class="wp-block-post-excerpt__more-text">"#);
            } else if !summary.is_empty() {
                body.push(' ')
            }
            body.push_str(&format!(
                r#"<a class="wp-block-post-excerpt__more-link" href="{}">{}</a>"#,
                literal(&p.link(c)?),
                literal(label)
            ));
        }
        Ok(format!(
            r#"<div class="wp-block-post-excerpt{}"><p class="wp-block-post-excerpt__excerpt">{body}</p></div>"#,
            align(a)
        ))
    }

    pub(super) fn featured_card(&mut self, p: &Post, a: &Value, row: bool) -> Result<String> {
        let c = self.c;
        if p.id <= 0 || row && p.protected || !p.unlocked(c) {
            return Ok(String::new());
        }
        let selected = a["sizeSlug"].as_str().unwrap_or("full");
        let mut image = media::public_rendition(c.db, p.featured, selected)?;
        if image.is_none()
            && yes(&a["useFirstImageFromPost"])
            && let Some(source) = self.cards.load(c, p, row, true)?
            && let Some(id) = source.first_image
        {
            image = media::public_rendition(c.db, id, selected)?;
        }
        let Some(image) = image else {
            return Ok(String::new());
        };
        let mut tag = format!(
            r#"<img class="featured" loading="lazy" src="{}/wp-content/uploads/{}" width="{}" height="{}" alt="{}">"#,
            c.prefix,
            literal(&image.filename),
            image.width,
            image.height,
            literal(&image.alt)
        );
        if yes(&a["isLink"]) {
            let label = if p.title.trim().is_empty() {
                &image.alt
            } else {
                &p.title
            };
            tag = format!(
                r#"<a href="{}"{} aria-label="{}">{tag}</a>"#,
                literal(&p.link(c)?),
                target(a),
                literal(label)
            );
        }
        Ok(format!(
            r#"<figure class="wp-block-post-featured-image">{tag}</figure>"#
        ))
    }
}
