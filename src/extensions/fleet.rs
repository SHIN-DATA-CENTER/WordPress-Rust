//! Reviewed batch activation of a pre-installed native manifest. This is
//! deliberately a snapshot of existing sites, not a PHP network-wide loader.
use super::{OPTION, id_ok, installed, persist, validated_registry};
use crate::{
    auth::digest,
    data::positive,
    db,
    error::{Fault, Result},
    network,
};
use rusqlite::{Transaction, TransactionBehavior};
use serde_json::{Value, json};
use std::path::Path;

const HELP: &str = "Use network plugin activate|deactivate ID --operator ADMIN_ID [--dry-run | --apply PLAN_SHA256 --accept-visibility-change].";
const MAX_SITES: usize = 32;

pub(crate) fn command(root: &Path, origin: &str, args: &[&str]) -> Result<Value> {
    let [
        op @ ("activate" | "deactivate"),
        id,
        "--operator",
        actor,
        options @ ..,
    ] = args
    else {
        return Err(Fault::bad(HELP));
    };
    let active = *op == "activate";
    let operator = positive(actor)?;
    if !id_ok(id, 64) {
        return Err(Fault::bad(HELP));
    }
    let approval = match options {
        [] | ["--dry-run"] => None,
        ["--apply", proof, "--accept-visibility-change"]
            if proof.len() == 64 && proof.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Some(*proof)
        }
        _ => return Err(Fault::bad(HELP)),
    };
    let sites = db::all_sites(root)?;
    if sites.len() > MAX_SITES || sites.first().is_none_or(|(key, _)| !key.is_empty()) {
        return Err(Fault::conflict(
            "A primary site and no more than 32 total site files are required.",
        ));
    }
    // The OS operator must already own this private directory. Keep the
    // primary transaction until last, including during permission checks.
    let mode = if approval.is_some() {
        TransactionBehavior::Immediate
    } else {
        TransactionBehavior::Deferred
    };
    let dbs = sites
        .iter()
        .map(|(_, path)| db::open(path, false))
        .collect::<Result<Vec<_>>>()?;
    let mut txs = Vec::with_capacity(sites.len());
    let mut rows = Vec::with_capacity(sites.len());
    let mut bindings = Vec::with_capacity(sites.len());
    let mut reference = None;
    let mut ready = true;
    let mut change = Vec::new();
    for (pos, ((slug, _), db)) in sites.iter().zip(&dbs).enumerate() {
        let tx = Transaction::new_unchecked(db, mode)?;
        if pos == 0 {
            network::guard(&tx)?;
            if !network::operator(&tx, operator)? {
                return Err(Fault::denied());
            }
        }
        let url = network::site_url(origin, slug);
        if db::opt(&tx, "siteurl", "")? != url || db::opt(&tx, "home", "")? != url {
            return Err(Fault::conflict(
                "A site URL does not match the network. No plugin state changed.",
            ));
        }
        let version = network::version(&tx)?;
        if network::archived(&tx)? {
            rows.push(json!({"slug":slug,"state":"archived"}));
            bindings.push(json!([slug, version, "archived"]));
        } else {
            let registry = db::opt(&tx, OPTION, "[]")?;
            if registry.len() > 1024 * 1024 {
                return Err(Fault::conflict("Registry exceeds its size limit."));
            }
            let mut entries = installed(&tx)?;
            validated_registry(&entries)?;
            bindings.push(json!([slug, version, digest(&registry)]));
            if let Some(item) = entries.iter_mut().find(|item| item.manifest.id == *id) {
                let hash = digest(&serde_json::to_string(&item.manifest).map_err(Fault::internal)?);
                if pos == 0 {
                    reference = Some(hash.clone())
                }
                let matches = reference.as_ref() == Some(&hash);
                let state = if !matches {
                    "different"
                } else if item.active == active {
                    "unchanged"
                } else {
                    "change"
                };
                rows.push(json!({"slug":slug,"state":state,"active":item.active,
                    "version":item.manifest.version,"manifest_sha256":hash}));
                if !matches {
                    ready = false
                } else if item.active != active {
                    // Validate every prospective registry before a single write.
                    item.active = active;
                    validated_registry(&entries)?;
                    change.push(pos);
                }
            } else {
                ready = false;
                rows.push(json!({"slug":slug,"state":"missing"}));
            }
        }
        txs.push(tx);
    }
    if db::all_sites(root)? != sites {
        return Err(Fault::conflict(
            "The network site list changed. Review again.",
        ));
    }
    let proof = if ready {
        Some(digest(
            &serde_json::to_string(&("wpr-network-plugin-v1", origin, operator, op, id, bindings))
                .map_err(Fault::internal)?,
        ))
    } else {
        None
    };
    let mut applied = 0;
    if let Some(expected) = approval {
        if proof.as_deref() != Some(expected) {
            return Err(Fault::conflict(
                "Not ready or the reviewed state changed. No plugin state changed.",
            ));
        }
        for &pos in &change {
            let tx = &txs[pos];
            let mut entries = installed(tx)?;
            let item = entries
                .iter_mut()
                .find(|item| item.manifest.id == *id)
                .ok_or_else(Fault::not_found)?;
            item.active = active;
            persist(tx, &entries)?;
        }
        // All writes above remain reversible. WAL databases cannot commit as
        // a distributed transaction; after a failed commit, inspect a new plan.
        for tx in txs.into_iter().rev() {
            tx.commit().map_err(|_|Fault::conflict("Commit interrupted. Some sites may have changed. Review a fresh preview before retrying."))?;
        }
        applied = change.len();
    }
    Ok(
        json!({"plugin":id,"operation":op,"operator":operator,"dry_run":approval.is_none(),
        "ready":ready,"plan_sha256":proof,"planned":change.len(),"applied":applied,
        "visibility_review_required":true,"sites":rows}),
    )
}
