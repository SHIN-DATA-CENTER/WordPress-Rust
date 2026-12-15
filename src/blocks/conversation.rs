//! Trusted placement for the core Comments family. Only a singular request
//! can replace markers, after saved HTML and shortcodes have been sanitized.
use super::{Block, number, yes};
use crate::{
    comments::{self, Discussion},
    data::esc,
    error::Result,
    posts::Post,
    web::Ctx,
};
use regex::Regex;
use serde_json::Value;
use std::{collections::HashMap, mem, sync::LazyLock};

#[derive(Clone, Copy)]
struct Title {
    level: i64,
    align: &'static str,
    post: bool,
    count: bool,
}
impl Title {
    fn read(attrs: &Value) -> Self {
        let level = number(&attrs["level"], 2);
        Self {
            level: if (1..=6).contains(&level) { level } else { 2 },
            align: super::author::align(attrs),
            post: attrs.get("showPostTitle").is_none_or(yes),
            count: attrs.get("showCommentsCount").is_none_or(yes),
        }
    }
    fn display(self, p: &Post, count: i64, ja: bool) -> String {
        if count <= 0 {
            return String::new();
        }
        let title = esc(&p.title).replace('[', "&#91;").replace(']', "&#93;");
        let label = if ja {
            let prefix = if self.post {
                format!("「{title}」への")
            } else {
                String::new()
            };
            if self.count {
                format!("{prefix}{count}件のコメント")
            } else {
                format!("{prefix}コメント")
            }
        } else {
            let noun = match (self.count, count) {
                (true, 1) => "One response".to_owned(),
                (true, n) => format!("{n} responses"),
                (false, 1) => "Response".to_owned(),
                (false, _) => "Responses".to_owned(),
            };
            if self.post {
                format!("{noun} to “{title}”")
            } else {
                noun
            }
        };
        let level = self.level;
        format!(
            r#"<h{level} class="wp-block-comments-title{}">{label}</h{level}>"#,
            self.align
        )
    }
}

/// Standalone text-only title, also safe for post content and editing previews.
pub(super) fn heading(c: &Ctx, p: &Post, a: &Value) -> Result<String> {
    if p.id <= 0 || p.status != "publish" || p.protected || !c.registry.public(&p.kind) {
        return Ok(String::new());
    }
    Ok(Title::read(a).display(p, comments::approved_count(c.db, p.id)?, c.clock.japanese))
}

#[derive(Clone, Copy)]
enum Piece {
    Title(Title),
    Rows,
    Nav,
    Form,
}
impl Piece {
    fn read(kind: &str, attrs: &Value) -> Option<Self> {
        match kind {
            "comments-title" => Some(Self::Title(Title::read(attrs))),
            "comment-template" => Some(Self::Rows),
            "comments-pagination" => Some(Self::Nav),
            "post-comments-form" => Some(Self::Form),
            _ => None,
        }
    }
}

struct Layout {
    tag: Option<&'static str>,
    parts: Vec<Piece>,
}
impl Layout {
    fn read(kind: &str, attrs: &Value, inner: &[Block]) -> Option<Self> {
        if kind != "comments" {
            return Some(Self {
                tag: None,
                parts: vec![Piece::read(kind, attrs)?],
            });
        }
        let tag = match attrs["tagName"].as_str() {
            Some("section") => "section",
            Some("aside") => "aside",
            _ => "div",
        };
        // Only core component order is imported. No arbitrary layout HTML,
        // saved reply URL, user ID or nested form is copied into this region.
        fn collect(parts: &mut Vec<Piece>, children: &[Block], depth: usize) {
            if depth > 8 {
                return;
            }
            for child in children {
                if parts.len() >= 16 {
                    break;
                }
                if let Block::Part { kind, attrs, inner } = child {
                    if let Some(piece) = Piece::read(kind, attrs) {
                        parts.push(piece);
                    } else if matches!(
                        kind.as_str(),
                        "group" | "columns" | "column" | "row" | "stack"
                    ) {
                        collect(parts, inner, depth + 1);
                    }
                }
            }
        }
        let mut parts = vec![];
        collect(&mut parts, inner, 0);
        if parts.is_empty() {
            parts = vec![Piece::Rows, Piece::Nav, Piece::Form];
        }
        Some(Self {
            tag: Some(tag),
            parts,
        })
    }
}

#[derive(Default)]
pub(crate) struct Slots(HashMap<String, Layout>);
impl Slots {
    pub(super) fn marker(&mut self, kind: &str, attrs: &Value, inner: &[Block]) -> String {
        let Some(layout) = Layout::read(kind, attrs, inner) else {
            return String::new();
        };
        let key = crate::auth::random();
        self.0.insert(key.clone(), layout);
        format!(r#"<div class="wpr-comments-{key}"></div>"#)
    }
    pub(super) fn extend(&mut self, slots: Self) {
        self.0.extend(slots.0);
    }
}

struct Output<'a> {
    article: &'a Post,
    ja: bool,
    count: i64,
    pending: Discussion,
    titled: bool,
    anchor: bool,
    custom_title: bool,
}

impl Output<'_> {
    fn part(&mut self, piece: Piece) -> String {
        match piece {
            Piece::Title(title) if !mem::replace(&mut self.titled, true) => {
                title.display(self.article, self.count, self.ja)
            }
            Piece::Title(_) => String::new(),
            Piece::Rows => {
                let rows = mem::take(&mut self.pending.rows);
                if rows.is_empty() {
                    return rows;
                }
                let heading = if !self.titled && !self.custom_title {
                    self.titled = true;
                    if self.ja {
                        "<h2>コメント</h2>"
                    } else {
                        "<h2>Comments</h2>"
                    }
                } else {
                    ""
                };
                format!(r#"<section class="comments">{heading}{rows}</section>"#)
            }
            Piece::Nav => mem::take(&mut self.pending.nav),
            Piece::Form => mem::take(&mut self.pending.form),
        }
    }

    fn section(&mut self, layout: Layout) -> String {
        let only_form = matches!(layout.parts.as_slice(), [Piece::Form]);
        let mut html = String::new();
        for piece in layout.parts {
            let part = self.part(piece);
            if part.is_empty() {
                continue;
            }
            let class = match piece {
                Piece::Rows => "wp-block-comment-template",
                Piece::Nav => "wp-block-comments-pagination",
                Piece::Form => "wp-block-post-comments-form",
                Piece::Title(_) => {
                    html.push_str(&part);
                    continue;
                }
            };
            html.push_str(&format!(r#"<div class="{class}">{part}</div>"#));
        }
        if html.is_empty() {
            return html;
        }
        let id = if !self.anchor && (!only_form || self.pending.rows.is_empty()) {
            self.anchor = true;
            r#" id="comments""#
        } else {
            ""
        };
        let tag = layout.tag.unwrap_or("div");
        let class = if layout.tag.is_some() {
            r#" class="wp-block-comments""#
        } else {
            ""
        };
        format!("<{tag}{id}{class}>{html}</{tag}>")
    }
}

impl Slots {
    pub(crate) fn place(
        mut self,
        c: &Ctx,
        p: &Post,
        body: String,
        discussion: Discussion,
    ) -> Result<(String, String)> {
        static MARKER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"<div class="wpr-comments-([0-9a-f]{64})"></div>"#).unwrap()
        });
        if self.0.is_empty() {
            return Ok((body, discussion.native(c)));
        }
        // A removed marker (malformed block input, a discarded element or
        // render budget fallback) must not suppress the native discussion.
        let custom_title = !discussion.rows.is_empty()
            && MARKER.captures_iter(&body).any(|m| {
                self.0.get(&m[1]).is_some_and(|layout| {
                    layout
                        .parts
                        .iter()
                        .any(|part| matches!(part, Piece::Title(_)))
                })
            });
        let count = if custom_title {
            comments::approved_count(c.db, p.id)?
        } else {
            0
        };
        let mut out = Output {
            article: p,
            ja: c.clock.japanese,
            count,
            pending: discussion,
            titled: false,
            anchor: false,
            custom_title,
        };
        let body = MARKER
            .replace_all(&body, |m: &regex::Captures| {
                self.0
                    .remove(&m[1])
                    .map_or_else(|| m[0].to_owned(), |layout| out.section(layout))
            })
            .into_owned();
        let fallback = out.section(Layout {
            tag: None,
            parts: vec![Piece::Rows, Piece::Nav, Piece::Form],
        });
        Ok((body, fallback))
    }
}
