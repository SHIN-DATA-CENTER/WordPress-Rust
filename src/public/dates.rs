//! Calendar archives are keyed by site-local civil dates, never UTC dates.
//! All aliases feed the same public listing as pretty archive URLs.
use super::{Ctx, Data, Fault, Result};
use chrono::{Datelike, Months, NaiveDate};

fn digits(text: &str, sizes: &[usize]) -> Result<()> {
    if sizes.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err(Fault::not_found())
    }
}

pub(super) fn range(c: &Ctx, q: &mut Data, parts: &[&str]) -> Result<()> {
    if !(1..=3).contains(&parts.len()) {
        return Err(Fault::not_found());
    }
    digits(parts[0], &[4])?;
    for number in &parts[1..] {
        digits(number, &[1, 2])?;
    }
    let number = |i: usize| {
        parts
            .get(i)
            .unwrap_or(&"1")
            .parse::<u32>()
            .map_err(|_| Fault::not_found())
    };
    let year = number(0)? as i32;
    if !(1..=9999).contains(&year) {
        return Err(Fault::not_found());
    }
    let start =
        NaiveDate::from_ymd_opt(year, number(1)?, number(2)?).ok_or_else(Fault::not_found)?;
    let end = match parts.len() {
        1 => start.checked_add_months(Months::new(12)),
        2 => start.checked_add_months(Months::new(1)),
        _ => start.succ_opt(),
    }
    .ok_or_else(Fault::not_found)?;
    // Only compact and pretty URLs for valid local dates reach this point.
    // A boundary outside the representable year range is open-ended.
    if start.year() > 1 || start.ordinal() > 1 {
        q.set("after", c.clock.zone.boundary(start, true)?);
    }
    if end.year() <= 9999 {
        q.set("before", c.clock.zone.boundary(end, false)?);
    }
    Ok(())
}

/// The compact wpr_week form field avoids JavaScript and permits only a
/// single numeric option. Ordinary list and pagination links use m and w.
pub(super) fn from_query(c: &Ctx, input: &Data, q: &mut Data) -> Result<Option<String>> {
    if !["m", "year", "monthnum", "day", "w", "wpr_week"]
        .iter()
        .any(|k| input.has(k))
    {
        return Ok(None);
    }
    if [
        "p",
        "page_id",
        "pagename",
        "name",
        "attachment_id",
        "cat",
        "category_name",
        "tag",
        "taxonomy",
        "term",
        "author",
        "post_format",
    ]
    .iter()
    .any(|key| input.has(key))
        || input.text("post_type", "post") != "post"
    {
        return Err(Fault::not_found());
    }
    let mut week = input.has("w").then(|| input.text("w", ""));
    let mut parts = Vec::with_capacity(3);
    if input.has("m") || input.has("wpr_week") {
        if ["year", "monthnum", "day"].iter().any(|k| input.has(k)) {
            return Err(Fault::not_found());
        }
        if input.has("wpr_week") {
            if input.has("m") || week.is_some() {
                return Err(Fault::not_found());
            }
            let token = input.text("wpr_week", "");
            digits(token, &[6])?;
            parts.push(&token[..4]);
            week = Some(&token[4..]);
        } else {
            let token = input.text("m", "");
            digits(token, &[4, 6, 8])?;
            parts.push(&token[..4]);
            if token.len() >= 6 {
                parts.push(&token[4..6]);
            }
            if token.len() == 8 {
                parts.push(&token[6..8]);
            }
        }
    } else {
        parts.push(input.text("year", ""));
        if input.has("monthnum") {
            parts.push(input.text("monthnum", ""));
        }
        if input.has("day") {
            if !input.has("monthnum") {
                return Err(Fault::not_found());
            }
            parts.push(input.text("day", ""));
        }
    }
    range(c, q, &parts)?;
    let mut label = parts
        .iter()
        .map(|v| format!("{v:0>2}"))
        .collect::<Vec<_>>()
        .join("/");
    q.set("wpr_archive_date", label.replace('/', ""));
    if let Some(raw) = week {
        digits(raw, &[1, 2])?;
        let n = raw.parse::<u8>().map_err(|_| Fault::not_found())?;
        if parts.len() != 1 || n > 53 {
            return Err(Fault::not_found());
        }
        q.set("wpr_archive_week", format!("{}{n:02}", parts[0]));
        label = if c.clock.japanese {
            format!("{label}年第{n}週")
        } else {
            format!("{label} · Week {n}")
        };
    }
    if input.has("s") {
        q.set("search", input.text("s", ""));
    }
    Ok(Some(label))
}
