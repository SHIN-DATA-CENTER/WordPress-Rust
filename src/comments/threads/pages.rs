//! WordPress numbers pages oldest-first, independent of the page displayed
//! by default and of the order of *roots* within a page. Render, reply and
//! permalink generation must use the same partition, including fallbacks.
use super::{Ctx, DISCUSSION, Result, page_of, with_arg};
use std::collections::HashMap;

// Never load unbounded comment bodies or expand an oversized discussion.
// On posts beyond this compact ID index, an oversized page or corrupt cycle,
// use the same explicit bounded chronological window as older sites.
const MAX_IDS: usize = 2048;
const MAX_ROWS: usize = 100;

pub(super) struct Pages {
    post: i64,
    size: i64,
    newest: bool,
    by_root: Option<Vec<Vec<i64>>>,
}

fn partition(pairs: &[(i64, i64)], size: usize) -> Option<Vec<Vec<i64>>> {
    let positions: HashMap<_, _> = pairs
        .iter()
        .enumerate()
        .map(|(i, &(id, _))| (id, i))
        .collect();
    let mut owners = vec![None; pairs.len()];
    let mut seen = vec![None; pairs.len()];
    let mut path = Vec::new();
    let mut families = vec![Vec::new(); pairs.len()];
    for (seed, &(id, _)) in pairs.iter().enumerate() {
        let mut at = seed;
        let root = loop {
            if let Some(known) = owners[at] {
                break known;
            }
            if seen[at] == Some(seed) {
                return None;
            }
            seen[at] = Some(seed);
            path.push(at);
            let parent = pairs[at].1;
            let Some(&next) = positions.get(&parent) else {
                break at;
            };
            at = next;
        };
        for index in path.drain(..) {
            owners[index] = Some(root);
        }
        families[root].push(id);
    }
    let mut pages: Vec<Vec<i64>> = Vec::new();
    for (n, family) in families.into_iter().filter(|v| !v.is_empty()).enumerate() {
        if n.is_multiple_of(size) {
            pages.push(Vec::new());
        }
        let page = pages.last_mut()?;
        if page.len() + family.len() > MAX_ROWS {
            return None;
        }
        page.extend(family);
    }
    Some(pages)
}
fn grouped(c: &Ctx, post: i64, size: usize) -> Result<Option<Vec<Vec<i64>>>> {
    // Missing, held, foreign and non-discussion parents are absent here.
    let mut stmt=c.db.prepare_cached(&format!("SELECT comment_ID,comment_parent FROM {DISCUSSION} WHERE comment_post_ID=?1 AND comment_approved='approved' ORDER BY comment_date,comment_ID LIMIT ?2"))?;
    let pairs = stmt
        .query_map((post, (MAX_IDS + 1) as i64), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if pairs.len() > MAX_IDS {
        return Ok(None);
    }
    Ok(partition(&pairs, size))
}

impl Pages {
    pub(super) fn load(c: &Ctx, post: i64, depth: usize) -> Result<Self> {
        let paginate = c.opt("page_comments", "0")? == "1";
        let size = if paginate {
            c.opt("comments_per_page", "50")?
                .parse::<i64>()
                .unwrap_or(50)
                .clamp(1, MAX_ROWS as i64)
        } else {
            MAX_ROWS as i64
        };
        let newest = paginate && c.opt("default_comments_page", "oldest")? == "newest";
        let by_root = if paginate && depth > 1 && c.opt("comment_page_mode", "rows")? == "threads" {
            grouped(c, post, size as usize)?
        } else {
            None
        };
        Ok(Self {
            post,
            size,
            newest,
            by_root,
        })
    }
    pub(super) fn default_page(&self, c: &Ctx) -> Result<i64> {
        if !self.newest {
            return Ok(1);
        }
        if let Some(pages) = &self.by_root {
            return Ok(pages.len().max(1) as i64);
        }
        let n = crate::comments::approved_count(c.db, self.post)?;
        Ok(1 + n.saturating_sub(1).max(0) / self.size)
    }
    pub(super) fn for_comment(&self, c: &Ctx, id: i64) -> Result<i64> {
        if let Some(pages) = &self.by_root {
            return Ok(pages
                .iter()
                .position(|rows| rows.contains(&id))
                .map_or(1, |n| (n + 1) as i64));
        }
        page_of(c, self.post, id, self.size)
    }
    pub(super) fn url(&self, url: &str, page: i64) -> String {
        // Keep links to page 1 stable as a newest-first site acquires pages.
        if page > 1 || self.newest {
            with_arg(url, &format!("cpage={page}"))
        } else {
            url.to_owned()
        }
    }
    pub(super) fn entries(
        &self,
        c: &Ctx,
        depth: usize,
        page: i64,
    ) -> Result<(Vec<super::Entry>, bool)> {
        if let Some(pages) = &self.by_root {
            let Some(ids) = pages.get((page - 1) as usize) else {
                return Ok((vec![], false));
            };
            return Ok((
                super::approved(c, self.post, depth, ids.len() as i64, 0, ids)?,
                page < pages.len() as i64,
            ));
        }
        let mut rows = super::approved(
            c,
            self.post,
            depth,
            self.size + 1,
            (page - 1) * self.size,
            &[],
        )?;
        let more = rows.len() > self.size as usize;
        rows.truncate(self.size as usize);
        Ok((rows, more))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn family_index_handles_late_parents_missing_links_and_cycles() {
        let pairs = [(3, 2), (4, 0), (1, 0), (2, 1), (5, 99)];
        assert_eq!(
            partition(&pairs, 1).unwrap(),
            vec![vec![4], vec![3, 1, 2], vec![5]]
        );
        assert!(partition(&[(1, 2), (2, 1)], 1).is_none());
        let replies = (1..=101).map(|id| (id, id - 1)).collect::<Vec<_>>();
        assert!(partition(&replies, 1).is_none());
        assert_eq!(partition(&replies[..100], 1).unwrap()[0].len(), 100);
    }
}
