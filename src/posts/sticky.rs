//! WP_Query applies stickies after ordinary pagination. An older sticky
//! can appear on page one and again in its natural slot on a later page.
//! Keep the same filter for the second pass, including access constraints.
use super::{Data, Filter, Page, Post, Result};
use rusqlite::Connection;

#[derive(Clone, Copy)]
pub(super) enum Listing {
    Normal,
    Index,
    Preview,
    Loop,
}
impl Listing {
    pub(super) fn full(self) -> bool {
        matches!(self, Self::Normal | Self::Index)
    }

    pub(super) fn ceiling(self, q: &Data, page: Page) -> Result<i64> {
        let limit = match self {
            Self::Index => 100,
            Self::Loop => 20,
            _ => return Ok(0),
        };
        if page.n != 1
            || page.offset != 0
            || q.text("context", "view") == "edit"
            || !q.text("search", "").is_empty()
            || q.has("status") && q.list("status")? != ["publish"]
            || matches!(
                q.text("orderby", "date"),
                "include" | "include_slugs" | "relevance"
            )
        {
            return Ok(0);
        }
        // Don't widen a search, taxonomy, explicit inclusion, sticky-only
        // or other filtered collection. An exclusion is safe because it
        // remains part of the second query. Limit to plain index arguments.
        if q.0.keys().any(|key| {
            !matches!(
                key.as_str(),
                "page"
                    | "per_page"
                    | "offset"
                    | "order"
                    | "orderby"
                    | "exclude"
                    | "status"
                    | "context"
                    | "ignore_sticky"
                    | "search"
                    | "rest_route"
                    | "_embed"
                    | "_fields"
                    | "_envelope"
                    | "_locale"
                    | "_wpnonce"
            )
        }) {
            return Ok(0);
        }
        Ok(limit)
    }
}

pub(super) fn prepend(
    db: &Connection,
    columns: &str,
    mut filter: Filter,
    ceiling: i64,
    total: i64,
    list: &mut Vec<Post>,
) -> Result<()> {
    if ceiling == 0 {
        return Ok(());
    }
    list.sort_by_key(|p| !p.sticky);
    let count = list.len() as i64;
    if count >= ceiling || count >= total {
        return Ok(());
    }
    let pinned = list.partition_point(|p| p.sticky);
    filter.clause("sticky=1");
    filter.any("ID NOT IN ({})", list.iter().map(|p| p.id).collect());
    // Only simple orderings reach this point. As in the secondary
    // get_posts() call, extra rows sort from newest to oldest.
    let (_, extra) = filter.page(
        db,
        columns,
        "wp_posts",
        "post_date DESC,ID DESC",
        Page {
            n: 1,
            size: ceiling - count,
            offset: 0,
        },
        Post::row,
    )?;
    list.splice(pinned..pinned, extra);
    Ok(())
}
