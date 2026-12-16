//! Local account retirement. Never reassign a user's private autosaves or
//! template working copies to somebody else. The operator may see counts only.
use super::{User, check_last, get, profile};
use crate::{
    accounts,
    auth::{self, Role},
    error::{Fault, Result},
    network, permalink, posts,
    web::{Ctx, Http, ok},
};
use axum::response::Response;
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

struct Review {
    display: Value,
    proof: String,
    to: i64,
    private: bool,
    paths: Vec<(i64, String)>,
}

fn plan(c: &Ctx, user: &User, to: i64) -> Result<Review> {
    let actor = c.require(Role::Administrator)?;
    let id = user.id;
    if id == actor.id
        || network::operator(c.db, id)?
        || accounts::imported_byline(c.db, id)?
        || network::members::managed(c.db, id)?
    {
        return Err(Fault::denied());
    }
    check_last(c.db, user)?;
    let dest = get(c.db, to)?;
    if dest.id == id
        || dest.role < Role::Author
        || accounts::imported_byline(c.db, dest.id)?
        || network::members::managed(c.db, dest.id)?
    {
        return Err(Fault::bad(
            "Choose a separate local author, editor or administrator.",
        ));
    }
    let structure = c.opt("permalink_structure", "/%postname%/")?;
    let path: String = c.db.query_row("PRAGMA database_list", [], |r| r.get(2))?;
    let mut digest = Sha256::new();
    digest.update(
        json!([
            "wpr/account-retirement-v1",
            path,
            c.base,
            actor.id,
            id,
            user.login,
            user.slug,
            user.name,
            user.role.as_str(),
            dest.id,
            dest.login,
            dest.slug,
            dest.name,
            dest.role.as_str(),
            structure
        ])
        .to_string(),
    );
    let mut paths = Vec::new();
    let mut content = 0;
    let mut hidden = 0;
    let mut query = c.db.prepare(
        "SELECT p.ID,p.version,p.post_type,p.post_status,
        EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID)
        FROM wp_posts p WHERE p.post_author=? ORDER BY p.ID",
    )?;
    let mut records = query.query([id])?;
    while let Some(row) = records.next()? {
        let post: i64 = row.get(0)?;
        let version: i64 = row.get(1)?;
        let kind: String = row.get(2)?;
        let status: String = row.get(3)?;
        let protected: bool = row.get(4)?;
        if dest.role < posts::editable_kind(&kind) {
            return Err(Fault::bad(
                "The selected account cannot manage every content type. Choose an editor or administrator.",
            ));
        }
        let visible =
            !protected && (status == "publish" || kind == "attachment" && status == "inherit");
        content += 1;
        hidden += usize::from(!visible);
        digest.update(json!([post, version, kind, status, protected]).to_string());
        if visible && kind == "post" && structure.contains("%author%") {
            let path = permalink::relative(c, &posts::get(c.db, "post", post)?)?;
            digest.update(json!(path).to_string());
            paths.push((post, path));
        }
    }
    let mut snapshots = 0;
    let mut drafts = 0;
    let mut query =
        c.db.prepare("SELECT id,post_id,autosave FROM revisions WHERE author=? ORDER BY id")?;
    let mut records = query.query([id])?;
    while let Some(row) = records.next()? {
        let key: i64 = row.get(0)?;
        let post: i64 = row.get(1)?;
        let private: bool = row.get(2)?;
        if private {
            drafts += 1;
        } else {
            snapshots += 1;
        }
        digest.update(json!(["revision", key, post, private]).to_string());
    }
    let mut copies = 0;
    let mut query = c.db.prepare(
        "SELECT umeta_id,meta_value FROM wp_usermeta
        WHERE user_id=? AND meta_key GLOB '_wpr_template_copy:*' ORDER BY umeta_id",
    )?;
    let mut rows = query.query([id])?;
    while let Some(row) = rows.next()? {
        let key: i64 = row.get(0)?;
        let value: String = row.get(1)?;
        copies += 1;
        digest.update(json!(["copy", key, auth::digest(&value)]).to_string());
    }
    let comments: i64 = c.db.query_row(
        "SELECT count(*) FROM wp_comments WHERE user_id=?",
        [id],
        |row| row.get(0),
    )?;
    let mut display = json!({"from":id,"username":user.login,"to":to,"assignee":dest.login,"role":dest.role.as_str(),
        "content":content,"nonpublic_or_protected":hidden,"revisions":snapshots,
        "private_autosaves":drafts,"private_templates":copies,"retained_comments":comments,"former_paths":paths.len()});
    digest.update(display.to_string());
    let proof = hex::encode(digest.finalize());
    display["plan_sha256"] = json!(proof);
    Ok(Review {
        display,
        proof,
        to,
        private: drafts > 0 || copies > 0,
        paths,
    })
}

pub(super) fn preview(c: &Ctx, r: &Http, id: i64) -> Result<Response> {
    c.require(Role::Administrator)?;
    if !r.read() || r.q.text("context", "") != "edit" {
        return Err(Fault::bad("Review reassignment in edit context."));
    }
    let tx = c.db.unchecked_transaction()?;
    let user = get(c.db, id)?;
    let review = plan(c, &user, r.q.number("wpr_reassign", 0)?)?;
    let mut representation = user.json(c, true)?;
    representation["wpr_reassignment"] = review.display;
    tx.commit()?;
    Ok(ok(r.q.project(representation)?))
}

/// Caller holds the same immediate transaction for revalidation, reassignment,
/// private-copy disposal, revocations, profile removal and the final DELETE.
pub(super) fn remove(c: &Ctx, r: &Http, id: i64) -> Result<Response> {
    c.require(Role::Administrator)?;
    if !r.q.flag("force", false)? {
        return Err(Fault::denied());
    }
    let user = get(c.db, id)?;
    let review = plan(c, &user, r.q.number("reassign", 0)?)?;
    let discard = r.q.flag("wpr_discard_private", false)?;
    if (r.q.has("wpr_review") || review.private || discard)
        && (!auth::matches(r.q.text("wpr_review", ""), &review.proof) || discard != review.private)
    {
        return Err(Fault::conflict(
            "Review reassignment again. To discard private working copies, explicitly acknowledge the reviewed counts.",
        ));
    }
    // Never copy autosaves into another person's draft space. A reviewed,
    // explicit discard removes these via the existing user foreign keys.
    c.db.execute(
        "UPDATE wp_posts SET post_author=?,version=version+1 WHERE post_author=?",
        params![review.to, id],
    )?;
    c.db.execute(
        "UPDATE revisions SET author=? WHERE author=? AND autosave=0",
        params![review.to, id],
    )?;
    for (post, path) in review.paths {
        permalink::remember(c.db, post, &path)?;
    }
    let previous = user.json(c, true)?;
    accounts::revoke(c.db, id)?;
    profile::remove(c.db, id)?;
    if c.db.execute("DELETE FROM wp_users WHERE ID=?", [id])? != 1 {
        return Err(Fault::conflict("Account changed. Review again."));
    }
    Ok(ok(
        json!({"deleted":true,"previous":previous,"wpr_reassignment":review.display}),
    ))
}
