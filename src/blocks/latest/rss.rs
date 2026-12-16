//! Read this site's public article feeds without fetching or reparsing XML.
use super::{Renderer, Result, Value, date, literal, number, text, title, yes};

fn classes(a: &Value) -> String {
    let mut classes = "wp-block-rss".to_owned();
    if a["blockLayout"] == "grid" {
        let cols = number(&a["columns"], 2).clamp(2, 6);
        classes.push_str(&format!(" is-grid columns-{cols}"));
    }
    for (key, name) in [
        ("displayDate", " has-dates"),
        ("displayAuthor", " has-authors"),
        ("displayExcerpt", " has-excerpts"),
    ] {
        if yes(&a[key]) {
            classes.push_str(name);
        }
    }
    classes
}

impl Renderer<'_, '_> {
    pub(in crate::blocks) fn rss(&mut self, a: &Value) -> Result<()> {
        let Some(url) = a["feedURL"].as_str() else {
            return Ok(());
        };
        if self.recent_feeds == 0 {
            return Ok(());
        }
        self.recent_feeds -= 1;
        let count = number(&a["itemsToShow"], 5).clamp(1, 20) as usize;
        let items = match crate::public::feeds::block_rows(self.c, url, count) {
            Err(e) if e.0.is_client_error() => return Ok(()),
            other => other?,
        };
        if items.is_empty() {
            return Ok(());
        }
        let c = self.c;
        let ja = c.clock.japanese;
        let length = number(&a["excerptLength"], 55).clamp(1, 500) as usize;
        let target = if yes(&a["openInNewTab"]) {
            r#" target="_blank" rel="noopener noreferrer""#
        } else {
            ""
        };
        self.add(&format!(r#"<ul class="{}">"#, classes(a)))?;
        for item in items {
            self.spend_recent()?;
            let link = literal(&item.link(c)?);
            let title = title(&item.title, ja);
            self.add(&format!(r#"<li class="wp-block-rss__item"><div class="wp-block-rss__item-title"><a href="{link}"{target}>{title}</a></div>"#))?;
            if yes(&a["displayDate"]) {
                self.add(&date(c, &item.date, "wp-block-rss__item-publish-date")?)?;
            }
            if yes(&a["displayAuthor"]) {
                let user = crate::users::get(c.db, item.author)?;
                if !user.name.trim().is_empty() {
                    let prefix = if ja { "投稿者: " } else { "by " };
                    self.add(&format!(
                        r#"<span class="wp-block-rss__item-author">{prefix}{}</span>"#,
                        literal(&user.name)
                    ))?;
                }
            }
            if yes(&a["displayExcerpt"]) {
                let (text, short) = text::excerpt(&item.summary(), length, ja);
                if !text.is_empty() {
                    let tail = if short { " […]" } else { "" };
                    self.add(&format!(
                        r#"<div class="wp-block-rss__item-excerpt">{}{tail}</div>"#,
                        literal(&text)
                    ))?;
                }
            }
            self.add("</li>")?;
        }
        self.add("</ul>")
    }
}
