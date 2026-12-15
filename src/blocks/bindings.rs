//! Explicit, allowlisted fields matching the distribution's
//! wp-includes/block-bindings.php and block-bindings/post-data.php.
//! Missing or unsupported bindings retain the sanitized saved content.
mod overrides;
mod saved;
use super::{Block, Ctx, Post, Result, Value, esc, menus, number};
use chrono::SecondsFormat;
pub(super) use overrides::Overrides;
use rusqlite::{OptionalExtension, params};

fn safe(text: &str) -> String {
    // Article shortcodes are evaluated after block expansion.
    esc(text).replace('[', "&#91;").replace(']', "&#93;")
}

fn field<'a>(a: &'a Value, attribute: &str) -> (&'a str, &'a str) {
    let binding = &a["metadata"]["bindings"][attribute];
    let source = binding["source"].as_str().unwrap_or("");
    let field = if source == "core/post-meta" {
        binding["args"]["key"].as_str()
    } else {
        binding["args"]["field"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| binding["args"]["key"].as_str())
    };
    (source, field.unwrap_or(""))
}

// Navigation has an explicit object ID, not the containing post's ID.
// Resolve a supported dynamic link before the legacy kind or saved URL.
// Import remapping uses this exact same classification.
pub(super) fn nav_kind(attrs: &serde_json::Map<String, Value>) -> &str {
    if let Some(meta) = attrs.get("metadata") {
        let binding = &meta["bindings"]["url"];
        let args = &binding["args"];
        if args["field"].as_str().or_else(|| args["key"].as_str()) == Some("link") {
            match binding["source"].as_str() {
                Some("core/post-data") => return "post-type",
                Some("core/term-data") => return "taxonomy",
                _ => {}
            }
        }
    }
    attrs
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("custom")
}

struct Bind<'a, 'b> {
    c: &'a Ctx<'b>,
    p: &'a Post,
    a: &'a Value,
    overrides: &'a Overrides,
}
impl Bind<'_, '_> {
    fn value(&self, attribute: &str) -> Result<Option<String>> {
        if let Some(value) = self.overrides.value(self.a, attribute) {
            return Ok(Some(value.to_owned()));
        }
        let (source, key) = field(self.a, attribute);
        let p = self.p;
        if key.is_empty()
            || key.len() > 128
            || p.id <= 0
            || !p.visible(self.c)
            || !p.unlocked(self.c)
        {
            return Ok(None);
        }
        let date = |text: &str| -> Result<Option<String>> {
            Ok(Some(
                self.c
                    .clock
                    .zone
                    .local(text)?
                    .to_rfc3339_opts(SecondsFormat::Secs, false),
            ))
        };
        match (source, key) {
            ("core/post-meta", key) => self.c.registry.bind(self.c, p, key),
            ("core/post-data", "link") => Ok(Some(p.link(self.c)?)),
            ("core/post-data", "date") => date(&p.date),
            ("core/post-data", "modified") if p.modified > p.date => date(&p.modified),
            ("core/post-data", "modified") => Ok(Some(String::new())),
            _ => Ok(None),
        }
    }
    fn text(&self, kind: &str) -> Result<Option<String>> {
        let Some(value) = self.value("content")? else {
            return Ok(None);
        };
        let tag = match kind {
            "heading" => format!("h{}", number(&self.a["level"], 2).clamp(1, 6)),
            "list-item" => "li".to_owned(),
            _ => "p".to_owned(),
        };
        Ok(Some(format!(
            r#"<{tag} class="wp-block-{kind}">{}</{tag}>"#,
            safe(&value)
        )))
    }
    fn button(&self, inner: &[Block]) -> Result<Option<String>> {
        if self.a["tagName"] == "button" {
            return Ok(None);
        }
        let url = self.value("url")?;
        let text = self.value("text")?;
        let target = self.value("linkTarget")?;
        if url.is_none() && text.is_none() && target.is_none() {
            return Ok(None);
        }
        let Some(saved) = saved::read(inner) else {
            return Ok(None);
        };
        let fallback = |field: &str| self.a[field].as_str().unwrap_or_default();
        let href = url
            .as_deref()
            .or(saved.href.as_deref())
            .unwrap_or_else(|| fallback("url"));
        let label = text.as_deref().unwrap_or_else(|| {
            if saved.text.trim().is_empty() {
                fallback("text")
            } else {
                &saved.text
            }
        });
        if label.trim().is_empty() || !menus::custom(href) {
            return Ok(None);
        }
        let new_tab = target
            .as_deref()
            .or(saved.target.as_deref())
            .unwrap_or_else(|| fallback("linkTarget"))
            == "_blank";
        let target = if new_tab { r#" target="_blank""# } else { "" };
        Ok(Some(format!(
            r#"<div class="wp-block-button"><a class="wp-block-button__link wp-element-button" href="{}"{target}>{}</a></div>"#,
            safe(href),
            safe(label)
        )))
    }
    fn image(&self, inner: &[Block]) -> Result<Option<String>> {
        let id = self.value("id")?;
        let url = self.value("url")?;
        let alt = self.value("alt")?;
        let title = self.value("title")?;
        let caption = self.value("caption")?;
        if [&id, &url, &alt, &title, &caption]
            .iter()
            .all(|v| v.is_none())
        {
            return Ok(None);
        }
        let Some(old) = saved::read(inner) else {
            return Ok(None);
        };
        // A bound image ID selects only a published local image. Never use
        // an unrelated same-numbered local object for imported metadata.
        let media = if let Some(raw) = id {
            let Some(key) = raw.parse::<i64>().ok().filter(|n| *n > 0) else {
                return Ok(None);
            };
            let owner = if self.overrides.value(self.a, "id").is_some() {
                self.overrides.owner
            } else {
                self.p.id
            };
            let Some(image) = image_at(self.c, owner, key)? else {
                return Ok(None);
            };
            Some(image)
        } else {
            None
        };
        let fallback = |field: &str| self.a[field].as_str().unwrap_or_default();
        let source = media
            .as_ref()
            .map(|m| m.url.as_str())
            .or(url.as_deref())
            .or(old.src.as_deref())
            .unwrap_or_else(|| fallback("url"));
        if !menus::custom(source)
            || !(source.starts_with('/')
                || source.to_ascii_lowercase().starts_with("https://")
                || source.starts_with(&format!("{}/", self.c.base)))
        {
            return Ok(None);
        }
        let alternative = alt
            .as_deref()
            .or_else(|| media.as_ref().map(|m| m.alt.as_str()))
            .or(old.alt.as_deref())
            .unwrap_or_else(|| fallback("alt"));
        let title = title
            .as_deref()
            .or(old.title.as_deref())
            .unwrap_or_else(|| fallback("title"));
        let title = if title.is_empty() {
            String::new()
        } else {
            format!(r#" title="{}""#, safe(title))
        };
        let dimensions = media.as_ref().map_or_else(String::new, |m| {
            format!(r#" width="{}" height="{}""#, m.width, m.height)
        });
        let caption = caption.as_deref().unwrap_or_else(|| {
            if old.caption.is_empty() {
                fallback("caption")
            } else {
                &old.caption
            }
        });
        let caption = if caption.is_empty() {
            String::new()
        } else {
            format!(
                r#"<figcaption class="wp-element-caption">{}</figcaption>"#,
                safe(caption)
            )
        };
        Ok(Some(format!(
            r#"<figure class="wp-block-image"><img loading="lazy" src="{}" alt="{}"{title}{dimensions}>{caption}</figure>"#,
            safe(source),
            safe(alternative)
        )))
    }
}

struct Image {
    url: String,
    alt: String,
    width: i64,
    height: i64,
}

fn image_at(c: &Ctx, owner: i64, id: i64) -> Result<Option<Image>> {
    let mapping = c.db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='wxr_objects')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    let mut local = id;
    if mapping {
        let mapped: Option<Option<i64>> =
            c.db.query_row(
                "SELECT target.local_id FROM wxr_objects owner LEFT JOIN wxr_objects target
             ON target.source=owner.source AND target.kind='post' AND target.external_id=?1
             WHERE owner.kind='post' AND owner.local_id=?2",
                params![id.to_string(), owner],
                |row| row.get(0),
            )
            .optional()?;
        match mapped {
            Some(Some(value)) => local = value,
            Some(None) => return Ok(None),
            None => {}
        }
    }
    Ok(c.db.query_row(
        "SELECT m.filename,m.alt_text,m.width,m.height FROM media m
         JOIN wp_posts p ON p.ID=m.attachment
         WHERE m.attachment=? AND m.width>0 AND m.height>0 AND p.post_type='attachment'
         AND p.post_status='inherit' AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)",
        [local],|row|Ok(Image{
            url:format!("{}/wp-content/uploads/{}",c.prefix,row.get::<_,String>(0)?),
            alt:row.get(1)?,width:row.get(2)?,height:row.get(3)?
        })
    ).optional()?)
}

pub(super) fn render(
    c: &Ctx,
    p: &Post,
    k: &str,
    a: &Value,
    inner: &[Block],
    overrides: &Overrides,
) -> Result<Option<String>> {
    let b = Bind { c, p, a, overrides };
    match k {
        "paragraph" | "heading" | "list-item" => b.text(k),
        "button" => b.button(inner),
        "image" => b.image(inner),
        _ => Ok(None),
    }
}

pub(super) fn datetime(
    c: &Ctx,
    p: &Post,
    a: &Value,
    overrides: &Overrides,
) -> Result<Option<String>> {
    Bind { c, p, a, overrides }.value("datetime")
}
