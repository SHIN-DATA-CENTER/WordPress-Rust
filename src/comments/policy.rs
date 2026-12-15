//! Effective discussion status is evaluated for each request. A global
//! cutoff never edits the saved post, historical replies or exported status.
use crate::{
    error::{Fault, Result},
    posts::Post,
    web::Ctx,
};

pub(crate) const MAX_DAYS: i64 = 36_500;
fn within_days(posted: i64, now: i64, days: i64) -> bool {
    days == 0 || now.saturating_sub(posted) <= days * 86_400
}
pub(crate) fn is_open(c: &Ctx, p: &Post) -> Result<bool> {
    if p.comments != "open" {
        return Ok(false);
    }
    if p.kind != "post"
        || p.date.is_empty()
        || p.date == "0000-00-00 00:00:00"
        || c.opt("close_comments_for_old_posts", "0")? != "1"
    {
        return Ok(true);
    }
    let days = c
        .opt("close_comments_days_old", "14")?
        .parse::<i64>()
        .ok()
        .filter(|n| (0..=MAX_DAYS).contains(n))
        .ok_or_else(|| Fault::bad("Invalid discussion age limit."))?;
    if days == 0 {
        return Ok(true);
    }
    Ok(within_days(
        c.clock.zone.local(&p.date)?.timestamp(),
        chrono::Utc::now().timestamp(),
        days,
    ))
}
pub(super) fn requires_login(c: &Ctx) -> Result<bool> {
    Ok(c.user.is_none() && c.opt("comment_registration", "0")? == "1")
}
#[cfg(test)]
mod tests {
    use super::within_days;
    #[test]
    fn exactly_n_days_is_open_and_the_next_second_is_closed() {
        let stamp = 1_800_000_000;
        assert!(within_days(stamp, stamp + 14 * 86_400, 14));
        assert!(!within_days(stamp, stamp + 14 * 86_400 + 1, 14));
        assert!(within_days(stamp, stamp + 100 * 86_400, 0));
        assert!(within_days(stamp, stamp - 1, 1));
    }
}
