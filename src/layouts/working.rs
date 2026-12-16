//! A template working copy is private user metadata. Never store it in a
//! public template or expose another administrator's draft to this editor.
use super::{compile, selected};
use crate::{
    auth::Role,
    data::{iso, now, positive},
    db,
    error::{Fault, Result},
    themes::{self, Active},
    web::{Ctx, Http, collection, created, ok},
};
use axum::response::Response;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const COUNTER: &str = "wpr_template_copy_sequence";

#[derive(Serialize, Deserialize)]
struct Draft {
    id: i64,
    base: i64,
    package: String,
    modified: String,
    raw: String,
}
fn slot(theme: &str, key: &str) -> String {
    format!("_wpr_template_copy:{theme}:{key}")
}
fn conflict() -> Fault {
    Fault::conflict(
        "The working copy, active theme or published template has changed. Reload and review both versions.",
    )
}

fn load(db: &Connection, author: i64, field: &str) -> Result<Option<Draft>> {
    let mut stmt =
        db.prepare("SELECT meta_value FROM wp_usermeta WHERE user_id=? AND meta_key=? LIMIT 2")?;
    let mut rows = stmt.query(params![author, field])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let raw: String = row.get(0)?;
    let item: Draft = serde_json::from_str(&raw).map_err(|_| conflict())?;
    if rows.next()?.is_some() || item.id <= 0 || item.base < 0 || item.raw.len() > 65536 {
        return Err(conflict());
    }
    Ok(Some(item))
}
fn next(db: &Connection) -> Result<i64> {
    let n = db::opt(db, COUNTER, "0")?
        .parse::<i64>()
        .ok()
        .filter(|v| (0..9_007_199_254_740_991_i64).contains(v))
        .ok_or_else(conflict)?
        + 1;
    db::set(db, COUNTER, &n.to_string())?;
    Ok(n)
}
fn same(c: &Ctx, r: &Http, t: &Active) -> Result<()> {
    let current = themes::active(c.db)?;
    if current.slug != t.slug
        || current.revision() != t.revision()
        || (r.body.has("wpr_theme_revision")
            && r.body.text("wpr_theme_revision", "?") != t.revision())
    {
        return Err(conflict());
    }
    Ok(())
}
fn clear(db: &Connection, author: i64, field: &str) -> Result<()> {
    if db.execute(
        "DELETE FROM wp_usermeta WHERE user_id=? AND meta_key=?",
        params![author, field],
    )? != 1
    {
        return Err(conflict());
    }
    Ok(())
}
pub(super) fn input(r: &Http) -> Result<&str> {
    let raw = r.body.text("content", "");
    if raw.contains('\0') || raw.len() > 65536 || raw.trim().is_empty() {
        return Err(Fault::bad(
            "A nonempty template source up to 64 KiB is required.",
        ));
    }
    Ok(raw)
}

// Publisher owns an immediate write transaction. Legacy writes that don't
// supply a copy ID leave the private source intact, stale if the design changed.
pub(super) fn consume(c: &Ctx, r: &Http, t: &Active, key: &str) -> Result<()> {
    same(c, r, t)?;
    if !r.body.has("autosave_id") {
        return Ok(());
    }
    let author = c.require(Role::Administrator)?.id;
    let field = slot(&t.slug, key);
    let draft = load(c.db, author, &field)?;
    if r.body.number("autosave_id", -1)? != draft.as_ref().map_or(0, |item| item.id) {
        return Err(conflict());
    }
    if let Some(copy) = draft {
        let current = selected(c.db, &t.slug, key)?;
        if copy.package != t.revision()
            || copy.base != current.version
            || r.body.number("version", -1)? != current.version
        {
            return Err(conflict());
        }
        clear(c.db, author, &field)?;
    }
    Ok(())
}

struct Context<'a> {
    author: i64,
    theme: &'a Active,
    key: &'a str,
    part: bool,
    version: i64,
}
impl Context<'_> {
    fn describe(&self, c: &Ctx, copy: &Draft) -> Value {
        let theme = &self.theme.slug;
        let kind = if self.part {
            "wp_template_part"
        } else {
            "wp_template"
        };
        let ep = if self.part {
            "template-parts"
        } else {
            "templates"
        };
        let key = self.key;
        let parent = format!("{theme}//{key}");
        let href = format!("{}/wp-json/wp/v2/{ep}/{parent}", c.base);
        let date = iso(&copy.modified);
        json!({
            "id":copy.id,"parent":parent,"theme":theme,"slug":key,"type":kind,"author":self.author,
            "status":"draft","version":copy.base,"date":date,"modified":date,
            "content":{"raw":copy.raw},"wpr_theme_revision":copy.package,
            "wpr_stale":copy.base!=self.version||copy.package!=self.theme.revision(),
            "_links":{"self":[{"href":format!("{href}/autosaves/{}",copy.id)}],"parent":[{"href":href}]}
        })
    }
}

pub(super) fn route(
    c: &Ctx,
    r: &Http,
    theme: &Active,
    key: &str,
    part: bool,
    tail: &[&str],
) -> Result<Response> {
    let author = c.require(Role::Administrator)?.id;
    let id = match tail {
        [] => None,
        [id] => Some(positive(id)?),
        _ => return Err(Fault::not_found()),
    };
    let field = slot(&theme.slug, key);
    let context = || -> Result<Context<'_>> {
        Ok(Context {
            author,
            theme,
            key,
            part,
            version: selected(c.db, &theme.slug, key)?.version,
        })
    };
    if r.read() {
        let current = context()?;
        let draft = load(c.db, author, &field)?;
        if let Some(id) = id {
            let copy = draft.filter(|d| d.id == id).ok_or_else(Fault::not_found)?;
            return Ok(ok(r.q.project(current.describe(c, &copy))?));
        }
        return collection(&r.q, draft.iter().map(|d| current.describe(c, d)).collect());
    }
    db::atomic(c.db, || {
        same(c, r, theme)?;
        let current = context()?;
        let draft = load(c.db, author, &field)?;
        if let Some(id) = id {
            if !r.is_delete() {
                return Err(Fault::not_found());
            }
            if !r.q.flag("force", false)? {
                return Err(Fault::bad(
                    "Specify force=true to discard this private working copy.",
                ));
            }
            let old = draft.filter(|d| d.id == id).ok_or_else(Fault::not_found)?;
            clear(c.db, author, &field)?;
            return Ok(ok(
                json!({"deleted":true,"previous":current.describe(c,&old)}),
            ));
        }
        let prior = draft.as_ref().map_or(0, |d| d.id);
        if r.body.number("autosave_id", 0)? != prior
            || r.body.number("version", -1)? != current.version
        {
            return Err(conflict());
        }
        if let Some(old) = &draft
            && (old.base != current.version || old.package != theme.revision())
            && !r.body.flag("wpr_rebase", false)?
        {
            return Err(conflict());
        }
        let raw = input(r)?;
        compile(raw, part)?;
        if let Some(old) = &draft {
            if old.raw == raw && old.base == current.version && old.package == theme.revision() {
                return Ok(ok(current.describe(c, old)));
            }
            clear(c.db, author, &field)?;
        }
        let copy = Draft {
            id: next(c.db)?,
            base: current.version,
            package: theme.revision().into(),
            modified: now(),
            raw: raw.to_owned(),
        };
        let encoded = serde_json::to_string(&copy).map_err(Fault::internal)?;
        c.db.execute(
            "INSERT INTO wp_usermeta(user_id,meta_key,meta_value) VALUES(?,?,?)",
            params![author, field, encoded],
        )?;
        Ok(created(current.describe(c, &copy)))
    })
}
