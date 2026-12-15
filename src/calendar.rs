//! Server-side core/calendar. The timezone applies to both month bounds
//! and the set of days with published posts.
use crate::{
    data::{date, esc, now},
    error::{Fault, Result},
    web::Ctx,
};
use chrono::{Datelike, Months, NaiveDate};
use rusqlite::OptionalExtension;
use serde_json::Value;
use std::{collections::BTreeSet, fmt::Write};

fn neighbor(c: &Ctx, limit: &str, before: bool) -> Result<String> {
    let sql = if before {
        "SELECT post_date FROM wp_posts WHERE post_type='post' AND post_status='publish' AND post_date<? ORDER BY post_date DESC LIMIT 1"
    } else {
        "SELECT post_date FROM wp_posts WHERE post_type='post' AND post_status='publish' AND post_date>=? ORDER BY post_date ASC LIMIT 1"
    };
    let Some(value) =
        c.db.query_row(sql, [limit], |r| r.get::<_, String>(0))
            .optional()?
    else {
        return Ok(String::new());
    };
    let moment = c.clock.zone.local(&value)?;
    let name = if c.clock.japanese {
        moment.format("%Y年%-m月").to_string()
    } else {
        moment.format("%b %Y").to_string()
    };
    let rel = if before { "prev" } else { "next" };
    let label = if before {
        format!("« {name}")
    } else {
        format!("{name} »")
    };
    Ok(format!(
        r#"<a href="{}/{}/" rel="{rel}">{label}</a>"#,
        esc(&c.base),
        moment.format("%Y/%m")
    ))
}

pub fn render(c: &Ctx, a: &Value) -> Result<String> {
    let today = c.clock.zone.local(&now())?.date_naive();
    let rules = c.opt("permalink_structure", "")?;
    let month = if rules.contains("%year%") && rules.contains("%monthnum%") {
        let attr = |key: &str| a[key].as_i64().or_else(|| a[key].as_str()?.parse().ok());
        attr("year")
            .zip(attr("month"))
            .filter(|(y, m)| (2..=9998).contains(y) && (1..=12).contains(m))
            .and_then(|(y, m)| NaiveDate::from_ymd_opt(y as i32, m as u32, 1))
    } else {
        None
    };
    let start = month.unwrap_or_else(|| today.with_day(1).unwrap());
    let end = start
        .checked_add_months(Months::new(1))
        .ok_or_else(Fault::not_found)?;
    let left = date(&c.clock.zone.boundary(start, false)?)?;
    let right = date(&c.clock.zone.boundary(end, false)?)?;
    let mut stmt=c.db.prepare("SELECT DISTINCT substr(wpr_local_date(post_date),9,2) FROM wp_posts WHERE post_type='post' AND post_status='publish' AND post_date>=? AND post_date<?")?;
    let marked = stmt
        .query_map([&left, &right], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<BTreeSet<_>>>()?;
    let prev = neighbor(c, &left, true)?;
    let next = neighbor(c, &right, false)?;
    if marked.is_empty() && prev.is_empty() && next.is_empty() {
        return Ok(String::new());
    }
    let first = c
        .opt("start_of_week", "1")?
        .parse::<u32>()
        .ok()
        .filter(|n| *n < 7)
        .unwrap_or(1);
    let padding = (start.weekday().num_days_from_sunday() + 7 - first) % 7;
    let days = (end - start).num_days() as u32;
    let labels = if c.clock.japanese {
        ["日", "月", "火", "水", "木", "金", "土"]
    } else {
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    };
    let heading = start.format(if c.clock.japanese {
        "%Y年%-m月"
    } else {
        "%B %Y"
    });
    let mut s = format!(
        r#"<div class="wp-block-calendar"><table class="wp-calendar-table"><caption>{heading}</caption><thead><tr>"#
    );
    for i in 0..7 {
        write!(
            s,
            r#"<th scope="col">{}</th>"#,
            labels[((first + i) % 7) as usize]
        )
        .unwrap();
    }
    s.push_str("</tr></thead><tbody>");
    for week in 0..(days + padding).div_ceil(7) {
        s.push_str("<tr>");
        for i in 0..7 {
            let cell = week * 7 + i;
            if cell < padding || cell >= days + padding {
                s.push_str(r#"<td class="pad"></td>"#);
                continue;
            }
            let day = cell - padding + 1;
            let current = if start.with_day(day) == Some(today) {
                r#" aria-current="date""#
            } else {
                ""
            };
            write!(s, "<td{current}>").unwrap();
            if marked.contains(&format!("{day:02}")) {
                write!(
                    s,
                    r#"<a href="{}/{}/{day:02}/">{day}</a>"#,
                    esc(&c.base),
                    start.format("%Y/%m")
                )
                .unwrap();
            } else {
                write!(s, "{day}").unwrap();
            }
            s.push_str("</td>");
        }
        s.push_str("</tr>");
    }
    write!(
        s,
        r#"</tbody></table><div class="wp-calendar-nav">{prev} {next}</div></div>"#
    )
    .unwrap();
    Ok(s)
}
