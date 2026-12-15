//! The editor stores footnotes as one JSON string in post meta. Never run
//! shortcodes in a note. Do not reinterpret ambiguous plugin/import data.
use crate::{
    data::Data,
    error::{Fault, Result},
    posts::Post,
    web::Ctx,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::HashSet, fmt::Write};

const MAX_BYTES: usize = 65536;
const MAX_NOTES: usize = 128;
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Note {
    id: String,
    content: String,
}

fn uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
            _ => b.is_ascii_hexdigit(),
        })
}
// Ammonia does not otherwise accept arbitrary id/data-* attributes. Keep
// that boundary, including for the native editor and ordinary HTML saves.
pub(crate) fn attribute<'a>(tag: &str, name: &str, value: &'a str) -> Option<Cow<'a, str>> {
    let keep = match (tag, name) {
        ("li", "id") | ("sup", "data-fn") => uuid(value),
        ("a", "id") => value.strip_suffix("-link").is_some_and(uuid),
        ("details", "name") => value.strip_prefix("wpr-accordion-").is_some_and(|s| {
            !s.is_empty() && s.len() <= 48 && s.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        }),
        (_, "id" | "data-fn") => false,
        _ => true,
    };
    keep.then_some(Cow::Borrowed(value))
}
fn parse(raw: &str) -> Option<Vec<Note>> {
    if raw.is_empty() {
        return Some(vec![]);
    }
    if raw.len() > MAX_BYTES {
        return None;
    }
    let notes = serde_json::from_str::<Vec<Note>>(raw).ok()?;
    let mut ids = HashSet::new();
    if notes.len() > MAX_NOTES
        || notes
            .iter()
            .any(|note| !uuid(&note.id) || !ids.insert(&note.id) || note.content.contains('\0'))
    {
        return None;
    }
    Some(notes)
}
pub(crate) fn valid(raw: &str) -> bool {
    parse(raw).is_some()
}
// None means "no reliable snapshot". A known empty list is different: a
// restore to that version must actually clear a later set of notes.
pub(crate) fn snapshot(db: &Connection, id: i64) -> Result<Option<String>> {
    let (count,raw):(i64,Option<String>)=db.query_row(
        "SELECT count(*),CASE WHEN count(*)=1 AND length(CAST(meta_value AS BLOB))<=?2 THEN meta_value END FROM wp_postmeta WHERE post_id=?1 AND meta_key='footnotes'",
        params![id,MAX_BYTES as i64],|row|Ok((row.get(0)?,row.get(1)?)))?;
    Ok(if count == 0 {
        Some("[]".to_owned())
    } else {
        raw.filter(|s| valid(s))
    })
}
pub(crate) fn change(d: &Data) -> Result<Option<&str>> {
    let Some(v) = d.0.get("meta").and_then(|meta| meta.get("footnotes")) else {
        return Ok(None);
    };
    let raw = if v.is_null() || v.as_str() == Some("") {
        "[]"
    } else {
        v.as_str().unwrap_or("invalid")
    };
    if !valid(raw) {
        return Err(Fault::bad(
            "Expected footnotes as a JSON string of unique UUID and content pairs.",
        ));
    }
    Ok(Some(raw))
}
pub(crate) fn save(db: &Connection, p: &Post, d: &Data) -> Result<()> {
    let Some(raw) = change(d)? else {
        return Ok(());
    };
    if snapshot(db, p.id)?.is_none() {
        return Err(Fault::conflict(
            "Review ambiguous imported footnotes before editing this field.",
        ));
    }
    db.execute(
        "DELETE FROM wp_postmeta WHERE post_id=? AND meta_key='footnotes'",
        [p.id],
    )?;
    if raw != "[]" {
        db.execute(
            "INSERT INTO wp_postmeta(post_id,meta_key,meta_value) VALUES(?,'footnotes',?)",
            params![p.id, raw],
        )?;
    }
    Ok(())
}
fn cleaned(raw: &str) -> String {
    ammonia::Builder::new()
        .tags(HashSet::from([
            "a", "abbr", "b", "br", "cite", "code", "em", "i", "mark", "s", "small", "span",
            "strong", "sub", "sup", "u",
        ]))
        .clean(raw)
        .to_string()
}
fn has_notes(nodes: &[crate::blocks::Block]) -> bool {
    nodes.iter().any(|node| match node {
        crate::blocks::Block::Text(_) => false,
        crate::blocks::Block::Part { kind, inner, .. } => kind == "footnotes" || has_notes(inner),
    })
}
pub(crate) fn visible(db: &Connection, p: &Post, edit: bool) -> Result<Option<String>> {
    // A plugin may have used this name before the core block existed. A
    // public reader only needs registered notes when the article uses them.
    if !edit
        && (!p.content.contains("footnotes")
            || !crate::blocks::tree(&p.content).is_ok_and(|n| has_notes(&n)))
    {
        return Ok(None);
    }
    let Some(raw) = snapshot(db, p.id)? else {
        return Ok(None);
    };
    if edit {
        return Ok(Some(raw));
    }
    if raw == "[]" || raw.is_empty() {
        return Ok(None);
    }
    let Some(mut notes) = parse(&raw) else {
        return Ok(None);
    };
    for note in &mut notes {
        note.content = cleaned(&note.content);
    }
    Ok(Some(
        serde_json::to_string(&notes).map_err(Fault::internal)?,
    ))
}
pub(crate) fn render(c: &Ctx, p: &Post) -> Result<String> {
    if !p.unlocked(c) || !c.registry.core_notes(&p.kind) {
        return Ok(String::new());
    }
    let raw = match &p.transient_notes {
        Some(temporary) => temporary.clone(),
        None if p.id > 0 => snapshot(c.db, p.id)?.unwrap_or_default(),
        None => return Ok(String::new()),
    };
    let Some(notes) = parse(&raw).filter(|n| !n.is_empty()) else {
        return Ok(String::new());
    };
    let mut out = String::from(r#"<ol class="wp-block-footnotes">"#);
    for (index, note) in notes.into_iter().enumerate() {
        let num = index + 1;
        let back = if c.clock.japanese {
            format!("脚注{num}の参照元に戻る")
        } else {
            format!("Jump to footnote reference {num}")
        };
        let body = cleaned(&note.content)
            .replace('[', "&#91;")
            .replace(']', "&#93;");
        let id = note.id;
        write!(
            out,
            r##"<li id="{id}">{body} <a href="#{id}-link" aria-label="{back}">↩︎</a></li>"##
        )
        .unwrap();
    }
    out.push_str("</ol>");
    Ok(out)
}
