//! Reviewed transfer of live native overrides, never a theme installer or a
//! dump of working copies, revision history, package scripts or media.
use crate::{
    auth::{self, Role},
    db,
    error::{Fault, Result},
    layouts, styles, themes,
    web::{Ctx, Http, ok},
};
use axum::{
    http::{HeaderValue, Method},
    response::Response,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const FILE: &str = "wordpress-rust/design-v1";
const LIMIT: usize = 3 * 1024 * 1024;
pub(crate) const PATH: &str = "/wp/v2/site-design-imports/transfer";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    format: String,
    theme: String,
    revision: String,
    overrides: Vec<Override>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Override {
    key: String,
    source: String,
}

impl Override {
    fn preview(&self) -> Result<String> {
        let k = self.key.as_str();
        if self.source.contains('\0') || self.source.len() > 65_536 {
            return Err(Fault::bad("Invalid design entry size or contents."));
        }
        if k == "global-styles" {
            return styles::transfer(&self.source);
        }
        let part = layouts::supported(true, k);
        if !part && !layouts::supported(false, k) {
            return Err(Fault::bad("Unknown template or part."));
        }
        layouts::compile(&self.source, part)
    }
}

pub(crate) fn descriptor() -> Value {
    json!({"namespace":"wp/v2","methods":["GET","POST"],"endpoints":[
        {"methods":["GET"],"args":{}},
        {"methods":["POST"],"args":{
            "source":{"type":"string","required":true,"maxLength":LIMIT},
            "apply":{"type":"string","required":false,"pattern":"^[0-9a-f]{64}$"}
        }}],
        "schema":{"title":"wpr_design_transfer","type":"object","properties":{
            "theme":{"type":"string","readonly":true},
            "revision":{"type":"string","readonly":true},
            "count":{"type":"integer","readonly":true},
            "file":{"type":"string","readonly":true},
            "file_sha256":{"type":"string","readonly":true},
            "plan_sha256":{"type":"string","readonly":true},
            "entries":{"type":"array","readonly":true},
            "changes":{"type":"integer","readonly":true},
            "applied":{"type":"boolean","readonly":true}
        }}
    })
}

fn active(c: &Ctx) -> Result<(String, String)> {
    let t = themes::active(c.db)?;
    if c.opt("stylesheet", "paper")? != t.slug {
        return Err(Fault::conflict(
            "Repair the selected theme before transferring edits.",
        ));
    }
    let revision = if t.revision().is_empty() {
        "builtin-v1"
    } else {
        t.revision()
    }
    .to_owned();
    Ok((t.slug, revision))
}

fn export(c: &Ctx) -> Result<Response> {
    // One read snapshot: never mix two generations during a concurrent save.
    let tx = c.db.unchecked_transaction()?;
    let (theme, revision) = active(c)?;
    let mut overrides = vec![];
    for key in
        layouts::template_views()
            .map(|(slug, _)| slug)
            .chain(["header", "footer", "global-styles"])
    {
        if let Some(source) = layouts::selected(c.db, &theme, key)?.raw {
            let entry = Override {
                key: key.into(),
                source,
            };
            entry.preview()?;
            overrides.push(entry);
        }
    }
    tx.commit()?;
    let count = overrides.len();
    let file = serde_json::to_string_pretty(&Bundle {
        format: FILE.into(),
        theme: theme.clone(),
        revision: revision.clone(),
        overrides,
    })
    .map_err(Fault::internal)?;
    if file.len() > LIMIT {
        return Err(Fault::bad(
            "Export exceeds the 3 MiB design transfer limit.",
        ));
    }
    Ok(ok(json!({"theme":theme,"revision":revision,"count":count,
        "file_sha256":auth::digest(&file),"file":file})))
}

fn import(c: &Ctx, r: &Http) -> Result<Response> {
    let operator = c.require(Role::Administrator)?.id;
    if r.body
        .0
        .keys()
        .any(|k| !matches!(k.as_str(), "source" | "apply" | "_wpnonce"))
        || r.q.has("apply")
        || r.q.has("version")
    {
        return Err(Fault::bad(
            "Use only source and the optional reviewed apply digest in the request body.",
        ));
    }
    let file = r
        .body
        .0
        .get("source")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= LIMIT)
        .ok_or_else(|| Fault::bad("Choose one design file up to 3 MiB."))?;
    let data: Bundle =
        serde_json::from_str(file).map_err(|_| Fault::bad("Malformed design file."))?;
    if data.format != FILE || !(1..=18).contains(&data.overrides.len()) {
        return Err(Fault::bad("Use a design-v1 file with 1 to 18 overrides."));
    }
    let mut keys = BTreeSet::new();
    let mut entries = Vec::new();
    for item in &data.overrides {
        if !keys.insert(&item.key) {
            return Err(Fault::bad("Repeated design target."));
        }
        entries.push(json!({"key":item.key,"source":item.source,"normalized":item.preview()?}));
    }
    let expected = if r.body.has("apply") {
        Some(r.body.required("apply", 64)?)
    } else {
        None
    };
    let sha = auth::digest(file);
    db::atomic(c.db, || {
        let (theme, revision) = active(c)?;
        if data.theme != theme || data.revision != revision {
            return Err(Fault::conflict(
                "Use the same active theme and package revision at both sites.",
            ));
        }
        let mut state = vec![];
        let mut changes = 0;
        for (pair, item) in entries.iter_mut().zip(&data.overrides) {
            let old = layouts::selected(c.db, &theme, &item.key)?;
            let action = match old.raw.as_deref() {
                Some(s) if s == item.source => "keep",
                Some(_) => "replace",
                None => "add",
            };
            changes += usize::from(action != "keep");
            pair["action"] = json!(action);
            pair["version"] = json!(old.version);
            pair["previous"] = json!(old.raw);
            state.push(json!([
                item.key,
                old.version,
                old.raw.as_deref().map(auth::digest)
            ]));
        }
        let database: String =
            c.db.query_row("PRAGMA database_list", [], |row| row.get(2))?;
        let digest = auth::digest(
            &json!([
                FILE, sha, theme, revision, c.base, database, operator, state
            ])
            .to_string(),
        );
        if let Some(expect) = expected {
            if !auth::matches(&digest, expect) {
                return Err(Fault::conflict(
                    "The reviewed file, operator or destination changed. Review again.",
                ));
            }
            // The immediate transaction holds every reviewed version. Each
            // change uses the ordinary editor's bounded revision history.
            for item in &data.overrides {
                layouts::save(c, r, &theme, &item.key, Some(item.source.clone()))?;
            }
        }
        Ok(ok(
            json!({"theme":theme,"revision":revision,"entries":entries,
            "changes":changes,"applied":expected.is_some(),"file_sha256":sha,"plan_sha256":digest}),
        ))
    })
}

pub(crate) fn route(c: &Ctx, r: &Http) -> Result<Response> {
    c.require(Role::Administrator)?;
    match r.method {
        Method::GET | Method::HEAD => export(c),
        Method::OPTIONS => {
            let mut response = ok(descriptor());
            response
                .headers_mut()
                .insert("allow", HeaderValue::from_static("GET, POST"));
            Ok(response)
        }
        Method::POST => import(c, r),
        _ => Err(Fault::not_found()),
    }
}
