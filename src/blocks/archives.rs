//! Only offer local published destinations. The dropdown submits IDs /
//! calendar keys, never URLs and never an inline JavaScript handler.
use super::{Ctx, Data, Result, Value, esc, link, posts, yes};
use chrono::{Datelike, Duration, NaiveDate};
use std::fmt::Write;

struct Entry {
    href: String,
    value: String,
    label: String,
}

fn posts_by(c: &Ctx, alpha: bool) -> Result<Vec<Entry>> {
    let mut filter = Data::default();
    filter.set("per_page", 100);
    if alpha {
        filter.set("orderby", "title");
        filter.set("order", "asc");
    }
    let mut items = Vec::new();
    for post in posts::listing_preview(c, "post", &filter)?.1 {
        items.push(Entry {
            href: post.link(c)?,
            value: post.id.to_string(),
            label: if post.title.trim().is_empty() {
                if c.clock.japanese {
                    "（無題）"
                } else {
                    "(no title)"
                }
                .to_string()
            } else {
                post.title
            },
        });
    }
    Ok(items)
}

fn dated(c: &Ctx, kind: &str, count: bool) -> Result<Vec<Entry>> {
    let column = match kind {
        "yearly" => "substr(wpr_local_date(post_date),1,4)",
        "weekly" => "wpr_archive_week(post_date)",
        "daily" => "wpr_local_date(post_date)",
        _ => "substr(wpr_local_date(post_date),1,7)",
    };
    let mut stmt = c.db.prepare(&format!(
        "SELECT {column}, MAX(post_date), COUNT(*) FROM wp_posts
         WHERE post_type='post' AND post_status='publish'
         GROUP BY 1 ORDER BY MAX(post_date) DESC LIMIT 120"
    ))?;
    let mut results = stmt.query([])?;
    let mut items = Vec::new();
    let jp = c.clock.japanese;
    while let Some(row) = results.next()? {
        let key: String = row.get(0)?;
        let utc: String = row.get(1)?;
        let local = c.clock.zone.local(&utc)?.date_naive();
        let mut label = match kind {
            "yearly" => local.format(if jp { "%Y年" } else { "%Y" }).to_string(),
            "weekly" => {
                let offset =
                    (local.weekday().num_days_from_sunday() + 7 - c.clock.start_of_week) % 7;
                let start = local - Duration::days(i64::from(offset));
                let format = |d: NaiveDate| -> Result<String> {
                    if !(1..=9999).contains(&d.year()) {
                        return Ok(d.to_string());
                    }
                    let midnight = c.clock.zone.boundary(d, false)?;
                    c.clock.date(&c.clock.zone.to_utc(&midnight)?)
                };
                format!(
                    "{} – {}",
                    format(start)?,
                    format(start + Duration::days(6))?
                )
            }
            "daily" => c.clock.date(&utc)?,
            _ => local
                .format(if jp { "%Y年%-m月" } else { "%B %Y" })
                .to_string(),
        };
        if count {
            let n: i64 = row.get(2)?;
            write!(label, " ({n})").unwrap();
        }
        let href = if kind == "weekly" {
            let (year, week) = key.split_at(4);
            format!(
                "{}/?m={year}&w={}",
                c.base,
                week.strip_prefix('0').unwrap_or(week)
            )
        } else {
            format!("{}/{}/", c.base, key.replace('-', "/"))
        };
        items.push(Entry {
            href,
            value: key.replace('-', ""),
            label,
        });
    }
    Ok(items)
}

pub(super) fn render(c: &Ctx, attrs: &Value, dropdown: bool) -> Result<String> {
    let kind = attrs["type"].as_str().unwrap_or("monthly");
    let entries = match kind {
        "postbypost" | "alpha" => posts_by(c, kind == "alpha")?,
        _ => dated(c, kind, yes(&attrs["showPostCounts"]))?,
    };
    if entries.is_empty() {
        return Ok(String::new());
    }
    if !dropdown {
        let mut out = String::from(r#"<ul class="wp-block-archives wp-block-archives-list">"#);
        for item in entries {
            write!(out, "<li>{}</li>", link(&item.href, &item.label)).unwrap();
        }
        out.push_str("</ul>");
        return Ok(out);
    }
    let (title, submit) = if c.clock.japanese {
        ("アーカイブ", "表示")
    } else {
        ("Archives", "View")
    };
    let (name, en, ja) = match kind {
        "yearly" => ("m", "Select Year", "年を選択"),
        "weekly" => ("wpr_week", "Select Week", "週を選択"),
        "daily" => ("m", "Select Day", "日を選択"),
        "postbypost" | "alpha" => ("p", "Select Post", "投稿を選択"),
        _ => ("m", "Select Month", "月を選択"),
    };
    let placeholder = if c.clock.japanese { ja } else { en };
    let label_class = if super::controls::show_label(attrs) {
        "wp-block-archives__label"
    } else {
        "wp-block-archives__label wpr-screen-reader"
    };
    let mut out = format!(
        r#"<form class="wp-block-archives wp-block-archives-dropdown" action="{}/" method="get"><label><span class="{label_class}">{title}</span><select name="{name}" required><option value="">{placeholder}</option>"#,
        esc(&c.prefix)
    );
    for item in entries {
        write!(
            out,
            r#"<option value="{}">{}</option>"#,
            esc(&item.value),
            esc(&item.label)
        )
        .unwrap();
    }
    write!(
        out,
        r#"</select></label><button type="submit">{submit}</button></form>"#
    )
    .unwrap();
    Ok(out)
}
