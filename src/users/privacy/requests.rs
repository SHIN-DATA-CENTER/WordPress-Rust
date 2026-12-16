//! Owner consent for local privacy operations. No mail sender, public
//! confirmation URL or automatic data release. CLI dry-run and approval
//! remain mandatory. Only the requesting account can confirm or withdraw.
use super::{get, hash};
use crate::{
    accounts,
    auth::{self, Role},
    data::positive,
    db,
    error::{Fault, Result},
    network,
    web::{Ctx, Http, created, ok},
};
use axum::{http::Method, response::Response};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

const CREATE:&str="
 CREATE TABLE IF NOT EXISTS wpr_privacy_requests(
 request_id TEXT PRIMARY KEY, owner INTEGER NOT NULL REFERENCES wp_users(ID) ON DELETE CASCADE,
 action TEXT NOT NULL CHECK(action IN ('export','anonymize-comments')),
 binding TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'pending'
    CHECK(state IN ('pending','confirmed','withdrawn','completed','expired')),
 created_at INTEGER NOT NULL DEFAULT (unixepoch()),
 expires_at INTEGER NOT NULL DEFAULT (unixepoch()+86400),
 confirmed_at INTEGER, closed_at INTEGER, operator_id INTEGER, plan_sha256 TEXT, result_count INTEGER);
 CREATE INDEX IF NOT EXISTS wpr_privacy_owner ON wpr_privacy_requests(owner,created_at DESC);
 CREATE INDEX IF NOT EXISTS wpr_privacy_status ON wpr_privacy_requests(state,expires_at);
";
fn exists(db: &Connection) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='wpr_privacy_requests')",[],|r|r.get(0))?)
}

// Bind to the local origin, exact account identity, role and a single
// live browser session. No email, password or session key in the ledger.
fn identity(db: &Connection, base: &str, owner: i64) -> Result<String> {
    let user = get(db, owner)?;
    if accounts::imported_byline(db, owner)? || network::members::managed(db, owner)? {
        return Err(Fault::denied());
    }
    Ok(hash(
        &serde_json::to_vec(&(
            "owner-v1",
            base,
            db::opt(db, "siteurl", "")?,
            owner,
            user.registered,
            user.login,
            user.email,
            user.role.as_str(),
        ))
        .map_err(Fault::internal)?,
    ))
}
fn bind(identity: &str, id: &str, action: &str, session: &str) -> String {
    auth::digest(&format!("{identity}:{id}:{action}:{session}"))
}

struct Record {
    id: String,
    owner: i64,
    action: String,
    binding: String,
    state: String,
    created: i64,
    expires: i64,
    confirmed: Option<i64>,
    closed: Option<i64>,
}
const SELECT: &str = "SELECT request_id,owner,action,binding,state,created_at,expires_at,confirmed_at,closed_at FROM wpr_privacy_requests";
impl Record {
    fn row(row: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            owner: row.get(1)?,
            action: row.get(2)?,
            binding: row.get(3)?,
            state: row.get(4)?,
            created: row.get(5)?,
            expires: row.get(6)?,
            confirmed: row.get(7)?,
            closed: row.get(8)?,
        })
    }
    fn load(db: &Connection, owner: i64, id: &str) -> Result<Self> {
        db.query_row(
            &format!("{SELECT} WHERE owner=? AND request_id=?"),
            params![owner, id],
            Self::row,
        )
        .optional()?
        .ok_or_else(Fault::not_found)
    }
    fn public(&self, state: &str) -> Value {
        json!({"request_id":self.id,"action":self.action,"state":state,"created_at":self.created,
        "expires_at":self.expires,"confirmed_at":self.confirmed,"closed_at":self.closed})
    }
    fn active(&self) -> bool {
        matches!(self.state.as_str(), "pending" | "confirmed")
    }
    fn valid(&self, db: &Connection, identity: &str, now: i64) -> Result<bool> {
        if !self.active() || now >= self.expires || now < self.created {
            return Ok(false);
        }
        let mut sessions =
            db.prepare_cached("SELECT token_hash FROM sessions WHERE user_id=? AND expires>?")?;
        for item in sessions.query_map(params![self.owner, now], |r| r.get::<_, String>(0))? {
            if auth::matches(
                &self.binding,
                &bind(identity, &self.id, &self.action, &item?),
            ) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
fn now(db: &Connection) -> Result<i64> {
    Ok(db.query_row("SELECT unixepoch()", [], |r| r.get(0))?)
}
fn history(db: &Connection, owner: i64, identity: &str) -> Result<Value> {
    let mut list = vec![];
    if exists(db)? {
        let time = now(db)?;
        let mut records = db.prepare(&format!(
            "{SELECT} WHERE owner=? ORDER BY created_at DESC,rowid DESC LIMIT 50"
        ))?;
        for item in records.query_map([owner], Record::row)? {
            let row = item?;
            let state = if row.active() && !row.valid(db, identity, time)? {
                "expired"
            } else {
                &row.state
            };
            list.push(row.public(state));
        }
    }
    Ok(json!({"requests":list}))
}
fn register(
    db: &Connection,
    owner: i64,
    identity: &str,
    session: &str,
    action: &str,
) -> Result<Response> {
    if !matches!(action, "export" | "anonymize-comments") {
        return Err(Fault::bad("Choose export or anonymize-comments."));
    }
    let time = now(db)?;
    let recent: i64 = db.query_row(
        "SELECT count(*) FROM wpr_privacy_requests WHERE owner=? AND created_at>unixepoch()-86400",
        [owner],
        |r| r.get(0),
    )?;
    if recent >= 12 {
        return Err(Fault::conflict("Daily request limit reached."));
    }
    let mut rows = db.prepare(&format!(
        "{SELECT} WHERE owner=? AND action=? AND state IN ('pending','confirmed')"
    ))?;
    for item in rows.query_map(params![owner, action], Record::row)? {
        let previous = item?;
        if previous.valid(db, identity, time)? {
            return Err(Fault::conflict(
                "There is already an active request for this action.",
            ));
        }
    }
    db.execute(
        "UPDATE wpr_privacy_requests SET state='expired',closed_at=unixepoch()
          WHERE owner=? AND action=? AND state IN ('pending','confirmed')",
        params![owner, action],
    )?;
    let id = auth::random();
    db.execute(
        "INSERT INTO wpr_privacy_requests(request_id,owner,action,binding) VALUES(?,?,?,?)",
        params![id, owner, action, bind(identity, &id, action, session)],
    )?;
    Ok(created(Record::load(db, owner, &id)?.public("pending")))
}

pub(crate) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    let actor = c.actor()?;
    if actor.application || !auth::matches(&actor.nonce, r.header("x-wp-nonce")) {
        return Err(Fault::denied());
    }
    if !r.q.0.is_empty() || !matches!(r.method, Method::GET | Method::HEAD | Method::POST) {
        return Err(Fault::bad("Use GET or POST without query parameters."));
    }
    let db = c.db;
    let read = matches!(r.method, Method::GET | Method::HEAD);
    let tx = rusqlite::Transaction::new_unchecked(
        db,
        if read {
            rusqlite::TransactionBehavior::Deferred
        } else {
            rusqlite::TransactionBehavior::Immediate
        },
    )?;
    network::guard(&tx)?;
    let owner = actor.id;
    auth::browser_actor(&tx, r, &actor.hash)?
        .filter(|a| a.id == owner && auth::matches(&actor.nonce, &a.nonce))
        .ok_or_else(Fault::login)?;
    let identity = identity(&tx, &c.base, owner)?;
    if read {
        return Ok(ok(history(&tx, owner, &identity)?));
    }
    let fields = &r.body.0;
    let operation = fields
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or("");
    let action = fields.get("action").and_then(Value::as_str).unwrap_or("");
    tx.execute_batch(CREATE)?;
    let response = match operation {
        "request" if fields.len() == 2 => register(&tx, owner, &identity, &actor.hash, action)?,
        "confirm" | "withdraw" => {
            let id = fields
                .get("request_id")
                .and_then(Value::as_str)
                .ok_or_else(|| Fault::bad("Missing request ID."))?;
            let row = Record::load(&tx, owner, id)?;
            let confirm = operation == "confirm";
            let retain = confirm && action == "anonymize-comments";
            if fields.len() != 3 + usize::from(retain)
                || row.action != action
                || retain && fields.get("retain_comment_text") != Some(&Value::Bool(true))
            {
                return Err(Fault::bad(
                    "Specify the original action and acknowledge retained comment text when required.",
                ));
            }
            let next = if confirm { "confirmed" } else { "withdrawn" };
            if (row.state != next && !row.active())
                || (row.active() && !row.valid(&tx, &identity, now(&tx)?)?)
            {
                return Err(Fault::conflict("This request has closed or expired."));
            }
            if confirm && !auth::matches(&row.binding, &bind(&identity, id, action, &actor.hash)) {
                return Err(Fault::denied());
            }
            if row.state != next {
                tx.execute(
                    "UPDATE wpr_privacy_requests SET state=?1,
                     confirmed_at=CASE WHEN ?1='confirmed' THEN unixepoch() ELSE confirmed_at END,
                     closed_at=CASE WHEN ?1='withdrawn' THEN unixepoch() END WHERE request_id=?2",
                    params![next, id],
                )?;
            }
            ok(Record::load(&tx, owner, id)?.public(next))
        }
        _ => return Err(Fault::bad("Choose request, confirm or withdraw.")),
    };
    tx.commit()?;
    Ok(response)
}

fn operator(db: &Connection, actor: i64) -> Result<()> {
    if get(db, actor)?.role != Role::Administrator
        || accounts::imported_byline(db, actor)?
        || network::members::managed(db, actor)?
    {
        return Err(Fault::denied());
    }
    Ok(())
}

pub(super) fn queue(db: &Connection, base: &str, admin: &str) -> Result<()> {
    db.pragma_update(None, "query_only", true)?;
    let tx = db.unchecked_transaction()?;
    network::guard(&tx)?;
    operator(&tx, positive(admin)?)?;
    let mut list = vec![];
    if exists(&tx)? {
        let mut rows=tx.prepare(&format!("{SELECT} WHERE state='confirmed' AND expires_at>unixepoch() ORDER BY confirmed_at,rowid LIMIT 501"))?;
        let time = now(&tx)?;
        for (i, item) in rows.query_map([], Record::row)?.enumerate() {
            if i == 500 {
                return Err(Fault::conflict("Request queue exceeds 500 entries."));
            }
            let row = item?;
            if row.valid(&tx, &identity(&tx, base, row.owner)?, time)? {
                let mut public = row.public("confirmed");
                public["account_id"] = json!(row.owner);
                list.push(public);
            }
        }
    }
    println!("{}", json!({"requests":list}));
    Ok(())
}

/// Offline, independently verified operations retain their original
/// interface and digests. A request-aware plan cannot be replayed as one.
pub(super) fn split<'a>(args: &'a [&'a str]) -> (Option<&'a str>, &'a [&'a str]) {
    if let ["--request", id, rest @ ..] = args {
        (Some(*id), rest)
    } else {
        (None, args)
    }
}
pub(super) struct Claim<'a> {
    pub id: Option<&'a str>,
    pub action: &'static str,
    pub owner: i64,
    pub operator: i64,
}
impl Claim<'_> {
    pub fn digest(&self, original: String) -> String {
        if let Some(id) = self.id {
            auth::digest(&format!("wpr-approved-v1:{}:{id}:{original}", self.action))
        } else {
            original
        }
    }
    /// A successful replay returns the previous result count, not authorization
    /// to perform another operation. No filenames or report contents are logged.
    pub fn review(&self, db: &Connection, base: &str, proof: Option<&str>) -> Result<Option<i64>> {
        let Some(id) = self.id else { return Ok(None) };
        network::guard(db)?;
        operator(db, self.operator)?;
        if !exists(db)? {
            return Err(Fault::not_found());
        }
        let row = Record::load(db, self.owner, id)?;
        if row.action != self.action {
            return Err(Fault::conflict("Request scope differs."));
        }
        if row.state == "completed"
            && let Some(plan) = proof
        {
            let previous = db
                .query_row(
                    "SELECT result_count FROM wpr_privacy_requests
                 WHERE request_id=? AND operator_id=? AND plan_sha256=?",
                    params![id, self.operator, plan],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?;
            if previous.is_some() {
                return Ok(previous);
            }
        }
        if row.state != "confirmed" || !row.valid(db, &identity(db, base, self.owner)?, now(db)?)? {
            return Err(Fault::conflict("Request is not confirmed or has expired."));
        }
        Ok(None)
    }
    pub fn complete(&self, db: &Connection, proof: &str, items: i64) -> Result<()> {
        let Some(id) = self.id else { return Ok(()) };
        let count = db.execute(
            "UPDATE wpr_privacy_requests SET state='completed',operator_id=?,plan_sha256=?,
                 result_count=?,closed_at=unixepoch()
             WHERE request_id=? AND owner=? AND state='confirmed' AND expires_at>unixepoch()",
            params![self.operator, proof, items, id, self.owner],
        )?;
        if count != 1 {
            return Err(Fault::conflict("Request no longer active."));
        }
        Ok(())
    }
}
