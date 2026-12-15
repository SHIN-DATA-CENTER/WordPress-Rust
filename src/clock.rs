//! SQLite stores UTC. Parse naive wall times only with the selected site
//! timezone, and never guess one of two instants in a fall-back transition.
use crate::{
    data::{self, Data},
    db,
    error::{Fault, Result},
};
use chrono::{
    DateTime, Datelike, Duration, FixedOffset, LocalResult, NaiveDate, NaiveDateTime, Offset,
    SecondsFormat, TimeZone, Utc,
};
use chrono_tz::Tz;
use rusqlite::Connection;

const STAMP: &str = "%Y-%m-%d %H:%M:%S";
#[derive(Clone, Copy, Debug)]
pub enum Zone {
    Region(Tz),
    Offset(FixedOffset),
}

impl Zone {
    pub fn parse(s: &str) -> Result<Self> {
        let bad = || {
            Fault::bad(
                "Use an IANA timezone such as Asia/Tokyo, UTC, or a signed offset such as +05:45.",
            )
        };
        if let Ok(tz) = s.parse::<Tz>() {
            return Ok(Self::Region(tz));
        }
        let bytes = s.as_bytes();
        if bytes.len() != 6
            || !matches!(bytes[0], b'+' | b'-')
            || bytes[3] != b':'
            || !bytes[1..3]
                .iter()
                .chain(&bytes[4..])
                .all(u8::is_ascii_digit)
        {
            return Err(bad());
        }
        let hours: i32 = s[1..3].parse().map_err(|_| bad())?;
        let minutes: i32 = s[4..].parse().map_err(|_| bad())?;
        if minutes >= 60 || hours * 60 + minutes > 14 * 60 {
            return Err(bad());
        }
        let sign = if bytes[0] == b'-' { -1 } else { 1 };
        Ok(Self::Offset(
            FixedOffset::east_opt(sign * (hours * 3600 + minutes * 60)).ok_or_else(bad)?,
        ))
    }

    pub fn from_options(city: &str, hours: &str) -> Result<Self> {
        if !city.is_empty() {
            return Self::parse(city);
        }
        let minutes = hours
            .parse::<f64>()
            .map_err(|_| Fault::bad("Invalid GMT offset."))?
            * 60.;
        if !minutes.is_finite() || minutes.abs() > 840. || (minutes - minutes.round()).abs() > 1e-7
        {
            return Err(Fault::bad("Invalid GMT offset."));
        }
        let offset = FixedOffset::east_opt(minutes.round() as i32 * 60)
            .ok_or_else(|| Fault::bad("Invalid GMT offset."))?;
        Ok(Self::Offset(offset))
    }

    pub fn load(db: &Connection) -> Result<Self> {
        Self::parse(&db::opt(db, "timezone_string", "UTC")?)
    }

    pub fn name(self) -> String {
        match self {
            Self::Region(tz) => tz.name().into(),
            Self::Offset(tz) => tz.to_string(),
        }
    }

    fn offset(self, utc: NaiveDateTime) -> FixedOffset {
        match self {
            Self::Region(tz) => tz.offset_from_utc_datetime(&utc).fix(),
            Self::Offset(tz) => tz,
        }
    }

    pub fn hours(self) -> f64 {
        f64::from(self.offset(Utc::now().naive_utc()).local_minus_utc()) / 3600.
    }

    pub fn local(self, utc: &str) -> Result<DateTime<FixedOffset>> {
        let value = NaiveDateTime::parse_from_str(utc, STAMP).map_err(Fault::internal)?;
        let adjusted = value.and_utc().with_timezone(&self.offset(value));
        if !(1..=9999).contains(&adjusted.year()) {
            return Err(Fault::bad("Date falls outside supported local years."));
        }
        Ok(adjusted)
    }

    pub fn local_sql(self, utc: &str) -> Result<String> {
        Ok(self.local(utc)?.format(STAMP).to_string())
    }
    pub fn local_iso(self, utc: &str) -> Result<String> {
        Ok(data::iso(&self.local_sql(utc)?))
    }

    fn possible(self, wall: NaiveDateTime) -> LocalResult<DateTime<Utc>> {
        match self {
            Self::Region(tz) => tz.from_local_datetime(&wall).map(|v| v.with_timezone(&Utc)),
            Self::Offset(tz) => tz.from_local_datetime(&wall).map(|v| v.with_timezone(&Utc)),
        }
    }

    pub fn to_utc(self, value: &str) -> Result<String> {
        if DateTime::parse_from_rfc3339(value).is_ok() {
            let utc = data::date(value)?;
            self.local(&utc)?;
            return Ok(utc);
        }
        let local = NaiveDateTime::parse_from_str(&value.replace('T', " "), STAMP)
            .map_err(|_| Fault::bad("Invalid site date/time."))?;
        match self.possible(local) {
            LocalResult::Single(v) if (1..=9999).contains(&v.year()) => {
                Ok(v.format(STAMP).to_string())
            }
            LocalResult::Single(_) => Err(Fault::bad("Date falls outside supported UTC years.")),
            LocalResult::None => Err(Fault::bad(
                "That local time does not exist. Use another time or specify date_gmt.",
            )),
            LocalResult::Ambiguous(_, _) => Err(Fault::bad(
                "Ambiguous local time. Supply an explicit UTC offset or date_gmt.",
            )),
        }
    }

    pub fn requested(self, d: &Data) -> Result<Option<String>> {
        if d.has("date_gmt") {
            let utc = data::date(d.text("date_gmt", ""))?;
            self.local(&utc)?;
            if d.has("date") {
                let local = d.text("date", "");
                let expected = if DateTime::parse_from_rfc3339(local).is_ok() {
                    utc.clone()
                } else {
                    self.local_sql(&utc)?
                };
                if data::date(local)? != expected {
                    return Err(Fault::bad("date and date_gmt describe different instants."));
                }
            }
            return Ok(Some(utc));
        }
        d.has("date")
            .then(|| self.to_utc(d.text("date", "")))
            .transpose()
    }

    // A few jurisdictions move clocks at midnight or skip an entire day.
    // Civil date archives use the first valid instant, not a 24-hour duration.
    pub fn boundary(self, day: NaiveDate, preceding: bool) -> Result<String> {
        let midnight = day.and_hms_opt(0, 0, 0).ok_or_else(Fault::not_found)?;
        for minute in 0..=1440 {
            let wall = midnight
                .checked_add_signed(Duration::minutes(minute))
                .ok_or_else(Fault::not_found)?;
            if let Some(first) = self.possible(wall).earliest() {
                let result = if preceding {
                    first
                        .checked_sub_signed(Duration::seconds(1))
                        .ok_or_else(Fault::not_found)?
                } else {
                    first
                };
                return Ok(result.to_rfc3339_opts(SecondsFormat::Secs, true));
            }
        }
        Err(Fault::not_found())
    }
}

// WP 7.2 _wp_mysql_week uses WEEK(date, 1) for Monday,
// WEEK(date, 0) for Sunday, and WEEK(date - offset, 0) for the
// other starts. YEAR(post_date), not the ISO week-year, is the first
// grouping key. In particular the first days of January can be week 0.
fn archive_week(local: NaiveDate, first: u32) -> String {
    let shifted = if first == 1 {
        local
    } else {
        local - Duration::days(i64::from(first))
    };
    let jan1 = shifted.with_ordinal(1).expect("valid January 1");
    let start = if first == 1 {
        let jan4 = jan1 + Duration::days(3);
        jan4 - Duration::days(i64::from(jan4.weekday().num_days_from_monday()))
    } else {
        jan1 + Duration::days(i64::from((7 - jan1.weekday().num_days_from_sunday()) % 7))
    };
    let n = 1 + (shifted - start).num_days().div_euclid(7);
    format!("{:04}{n:02}", local.year())
}

#[derive(Clone)]
pub struct Clock {
    pub start_of_week: u32,
    pub zone: Zone,
    pub date_format: String,
    pub time_format: String,
    pub japanese: bool,
}
impl Clock {
    pub fn load(db: &Connection) -> Result<Self> {
        let zone = Zone::load(db)?;
        db.create_scalar_function(
            "wpr_local_date",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC
                | rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DIRECTONLY,
            move |args| {
                let utc = args.get::<String>(0)?;
                zone.local(&utc)
                    .map(|v| v.format("%Y-%m-%d").to_string())
                    .map_err(|_| rusqlite::Error::InvalidQuery)
            },
        )?;
        let first = db::opt(db, "start_of_week", "1")?
            .parse::<u32>()
            .ok()
            .filter(|n| *n < 7)
            .unwrap_or(1);
        db.create_scalar_function(
            "wpr_archive_week",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC
                | rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DIRECTONLY,
            move |args| {
                let utc = args.get::<String>(0)?;
                zone.local(&utc)
                    .map(|v| archive_week(v.date_naive(), first))
                    .map_err(|_| rusqlite::Error::InvalidQuery)
            },
        )?;
        Ok(Self {
            zone,
            start_of_week: first,
            japanese: db::opt(db, "WPLANG", "en_US")? == "ja",
            date_format: db::opt(db, "date_format", "F j, Y")?,
            time_format: db::opt(db, "time_format", "g:i a")?,
        })
    }

    pub fn date(&self, value: &str) -> Result<String> {
        self.format(value, &self.date_format)
    }
    pub fn datetime(&self, value: &str) -> Result<String> {
        self.format(value, &format!("{} {}", self.date_format, self.time_format))
    }

    pub fn relative(&self, utc: &str) -> Result<String> {
        let delta = self.zone.local(utc)?.timestamp() - Utc::now().timestamp();
        let distance = delta.unsigned_abs();
        let (seconds, unit) = [
            (31_536_000, "year"),
            (2_592_000, "month"),
            (604_800, "week"),
            (86_400, "day"),
            (3600, "hour"),
        ]
        .into_iter()
        .find(|(secs, _)| distance >= *secs)
        .unwrap_or((60, "minute"));
        let n = ((distance + seconds / 2) / seconds).max(1);
        if self.japanese {
            let unit = match unit {
                "year" => "年",
                "month" => "ヶ月",
                "week" => "週間",
                "day" => "日",
                "hour" => "時間",
                _ => "分",
            };
            return Ok(format!("{n}{unit}{}", if delta > 0 { "後" } else { "前" }));
        }
        let suffix = if n == 1 { "" } else { "s" };
        let time = format!("{n} {unit}{suffix}");
        Ok(if delta > 0 {
            format!("in {time}")
        } else {
            format!("{time} ago")
        })
    }

    /// Common WordPress/PHP format identifiers. The caller escapes the result.
    pub fn format(&self, value: &str, format: &str) -> Result<String> {
        let v = self.zone.local(value)?;
        let mut output = String::new();
        let mut escaped = false;
        for ch in format.chars().take(128) {
            if escaped {
                output.push(ch);
                escaped = false;
                continue;
            }
            if self.japanese {
                match ch {
                    'l' | 'D' => {
                        output.push_str(
                            ["日", "月", "火", "水", "木", "金", "土"]
                                [v.weekday().num_days_from_sunday() as usize],
                        );
                        if ch == 'l' {
                            output.push_str("曜日");
                        }
                        continue;
                    }
                    'F' | 'M' => {
                        output.push_str(&format!("{}月", v.month()));
                        continue;
                    }
                    'a' | 'A' => {
                        output.push_str(if chrono::Timelike::hour(&v) < 12 {
                            "午前"
                        } else {
                            "午後"
                        });
                        continue;
                    }
                    _ => {}
                }
            }
            let spec = match ch {
                '\\' => {
                    escaped = true;
                    continue;
                }
                'L' => {
                    output.push(if v.date_naive().leap_year() { '1' } else { '0' });
                    continue;
                }
                't' => {
                    let first = v.date_naive().with_day(1).ok_or_else(Fault::not_found)?;
                    let end = first
                        .checked_add_months(chrono::Months::new(1))
                        .ok_or_else(Fault::not_found)?;
                    output.push_str(&(end - first).num_days().to_string());
                    continue;
                }
                'Y' => "%Y",
                'y' => "%y",
                'o' => "%G",
                'm' => "%m",
                'n' => "%-m",
                'M' => "%b",
                'F' => "%B",
                'd' => "%d",
                'j' => "%-d",
                'D' => "%a",
                'l' => "%A",
                'N' => "%u",
                'w' => "%w",
                'W' => "%V",
                'H' => "%H",
                'G' => "%-H",
                'h' => "%I",
                'g' => "%-I",
                'i' => "%M",
                's' => "%S",
                'a' => "%P",
                'A' => "%p",
                'O' => "%z",
                'P' => "%:z",
                'U' => "%s",
                'z' => {
                    output.push_str(&v.ordinal0().to_string());
                    continue;
                }
                'e' => {
                    output.push_str(&self.zone.name());
                    continue;
                }
                'T' => {
                    let abbreviation = match self.zone {
                        Zone::Region(tz) => v.with_timezone(&tz).format("%Z").to_string(),
                        Zone::Offset(tz) => tz.to_string(),
                    };
                    output.push_str(&abbreviation);
                    continue;
                }
                'Z' => {
                    output.push_str(&v.offset().local_minus_utc().to_string());
                    continue;
                }
                'S' => {
                    output.push_str(match v.day() {
                        1 | 21 | 31 => "st",
                        2 | 22 => "nd",
                        3 | 23 => "rd",
                        _ => "th",
                    });
                    continue;
                }
                'c' => {
                    output.push_str(&v.to_rfc3339_opts(SecondsFormat::Secs, false));
                    continue;
                }
                'r' => {
                    output.push_str(&v.to_rfc2822());
                    continue;
                }
                _ => {
                    output.push(ch);
                    continue;
                }
            };
            output.push_str(&v.format(spec).to_string());
        }
        Ok(output)
    }
}
