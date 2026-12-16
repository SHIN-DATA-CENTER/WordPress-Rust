//! Compare the SQL-only part of a migration against the same read-only SQLite
//! snapshot as WXR verification. The dump has already passed the literal parser.
use super::{AuditInput, Fields, Report, groups, keyed, mapped, settings_values, source_options};
use crate::{
    clock::Zone,
    data::date,
    error::Result,
    extensions::Registry,
    media::branding,
    wxr::{self, ImportedLinks},
};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Default, Serialize)]
pub(crate) struct History {
    source_revisions: usize,
    checked_revisions: usize,
    rewritten_revision_texts: usize,
    pub check_settings: bool,
    checked_options: usize,
}
#[derive(Default, Serialize, PartialEq)]
pub(crate) struct Differences {
    missing_revisions: usize,
    repeated_revision_targets: usize,
    revision_parent_changes: usize,
    revision_author_changes: usize,
    revision_time_changes: usize,
    revision_time_unverifiable: usize,
    revision_text_changes: usize,
    revision_note_changes: usize,
    revision_notes_unavailable: usize,
    revision_became_autosave: usize,
    revision_references_missing: usize,
    unsupported_options: usize,
    option_changes: usize,
}
struct Revision {
    parent: i64,
    author: i64,
    date: String,
    title: String,
    body: String,
    summary: String,
    autosave: bool,
    notes: Option<String>,
}

impl AuditInput {
    pub(crate) fn compare(
        &self,
        db: &Connection,
        source: &str,
        zone: Zone,
        links: &ImportedLinks,
        report: &mut wxr::Report,
        d: &mut Differences,
    ) -> Result<History> {
        let mut out = History {
            check_settings: self.check_settings,
            ..History::default()
        };
        let users = keyed(self.dump.rows("users"), "id")?;
        let metadata = groups(self.dump.rows("postmeta"), "post_id")?;
        let registry = Registry::load(db)?;
        let mut seen = HashSet::new();
        let mut read=db.prepare("SELECT post_id,author,date,title,content,excerpt,autosave,footnotes FROM revisions WHERE id=?")?;
        for row in self.dump.rows("posts") {
            if row.text("post_type") != "revision" {
                continue;
            }
            out.source_revisions += 1;
            let old = row.id("id")?;
            let Some(id) = mapped(db, source, "revision", &old.to_string())? else {
                d.missing_revisions += 1;
                continue;
            };
            if !seen.insert(id) {
                d.repeated_revision_targets += 1;
                continue;
            }
            let Some(current) = read
                .query_row([id], |r| {
                    Ok(Revision {
                        parent: r.get(0)?,
                        author: r.get(1)?,
                        date: r.get(2)?,
                        title: r.get(3)?,
                        body: r.get(4)?,
                        summary: r.get(5)?,
                        autosave: r.get(6)?,
                        notes: r.get(7)?,
                    })
                })
                .optional()?
            else {
                d.missing_revisions += 1;
                continue;
            };
            out.checked_revisions += 1;
            d.revision_became_autosave += usize::from(current.autosave);
            let parent = mapped(db, source, "post", row.text("post_parent"))?;
            let target = if let Some(post) = parent {
                db.query_row(
                    "SELECT post_type,post_author FROM wp_posts WHERE ID=?",
                    [post],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                )
                .optional()?
            } else {
                None
            };
            d.revision_parent_changes +=
                usize::from(target.is_none() || parent != Some(current.parent));
            let byline = |old: &i64| -> Result<Option<i64>> {
                if let Some(user) = users.get(old) {
                    mapped(db, source, "author", user.text("user_login"))
                } else {
                    Ok(None)
                }
            };
            let author = byline(&row.optional_id("post_author")?)?
                .or_else(|| target.as_ref().map(|(_, author)| *author));
            d.revision_author_changes += usize::from(author != Some(current.author));
            let mut time = None;
            for (gmt, local) in [
                ("post_modified_gmt", "post_modified"),
                ("post_date_gmt", "post_date"),
            ] {
                if let Ok(v) = date(row.text(gmt)) {
                    time = Some(v);
                    break;
                }
                if date(row.text(local)).is_ok() {
                    time = Some(zone.to_utc(row.text(local))?);
                    break;
                }
            }
            if let Some(time) = time {
                d.revision_time_changes += usize::from(time != current.date);
            } else {
                d.revision_time_unverifiable += 1;
            }
            let body = row.text("post_content");
            let (remapped, _, missing) = crate::blocks::remap(body, |kind, old| {
                if kind == "user" {
                    byline(&old)
                } else {
                    mapped(db, source, kind, &old.to_string())
                }
            })?;
            d.revision_references_missing += missing;
            let expected = links.markup(&remapped, report)?;
            let excerpt = links.markup(row.text("post_excerpt"), report)?;
            out.rewritten_revision_texts +=
                usize::from(body != expected) + usize::from(row.text("post_excerpt") != excerpt);
            d.revision_text_changes += usize::from(
                current.body != expected
                    || current.summary != excerpt
                    || current.title != row.text("post_title"),
            );
            let mut notes = metadata
                .get(&old)
                .into_iter()
                .flatten()
                .filter(|v| v.text("meta_key") == "footnotes")
                .map(|v| v.text("meta_value"));
            let saved = match notes.next() {
                Some(raw)
                    if notes.next().is_none()
                        && target
                            .as_ref()
                            .is_some_and(|(kind, _)| registry.core_notes(kind))
                        && crate::footnotes::valid(raw) =>
                {
                    Some(raw)
                }
                Some(_) => {
                    d.revision_notes_unavailable += 1;
                    None
                }
                None => None,
            };
            d.revision_note_changes += usize::from(saved != current.notes.as_deref());
        }
        if self.check_settings {
            let (opts, _) = source_options(&self.dump, Some(source))?;
            let mut r = Report::default();
            let planned = settings_values(db, source, &opts, &mut r, branding::ready)?;
            d.unsupported_options = r.unsupported_settings.len();
            let mut select =
                db.prepare("SELECT option_value FROM wp_options WHERE option_name=?")?;
            for (name, value) in planned {
                out.checked_options += 1;
                let current = select
                    .query_row([name], |r| r.get::<_, String>(0))
                    .optional()?;
                d.option_changes += usize::from(current.as_deref() != Some(&value));
            }
        }
        Ok(out)
    }
}
