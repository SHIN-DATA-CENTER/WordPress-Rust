//! Local replacement of trusted declarative plugin definitions. The storage
//! contract is intentionally frozen: no DDL, data release, or metadata rewrite.
use super::{
    Fault, Installed, Manifest, Path, Result, Value, db, decode_manifest, describe, id_ok,
    installed, json, read_manifest, validated_registry,
};
use crate::auth;
use rusqlite::Connection;

const USAGE: &str = "Use plugin history ID | plugin update ID FILE.json [--dry-run | --apply PLAN_SHA256] | plugin rollback ID [--dry-run | --apply PLAN_SHA256].";

fn same_contract(a: &Manifest, b: &Manifest) -> bool {
    a.id == b.id
        && a.api_version == b.api_version
        && a.post_types.keys().eq(b.post_types.keys())
        && a.taxonomies.len() == b.taxonomies.len()
        && a.taxonomies.iter().all(|(key, old)| {
            b.taxonomies
                .get(key)
                .is_some_and(|new| new.hierarchical == old.hierarchical && new.types == old.types)
        })
        && a.fields.len() == b.fields.len()
        && a.fields.iter().all(|(kind, old)| {
            b.fields.get(kind).is_some_and(|new| {
                old.len() == new.len()
                    && old.iter().all(|(key, o)| {
                        new.get(key).is_some_and(|n| {
                            o.kind == n.kind && o.public == n.public && o.display == n.display
                        })
                    })
            })
        })
}

fn revision(m: &Manifest) -> Result<String> {
    serde_json::to_string(m)
        .map(|s| auth::digest(&s))
        .map_err(Fault::internal)
}
fn summary(m: &Manifest) -> Result<Value> {
    Ok(
        json!({"name":m.name,"version":m.version,"revision":revision(m)?,
        "post_types":m.post_types.len(),"taxonomies":m.taxonomies.len(),
        "fields":m.fields.values().map(|fields|fields.len()).sum::<usize>(),
        "shortcodes":m.shortcodes.keys().collect::<Vec<_>>(),
        "blocks":m.blocks.keys().collect::<Vec<_>>() }),
    )
}
fn previous(db: &Connection, key: &str, current: &Manifest) -> Result<Option<Manifest>> {
    let raw = db::opt(db, key, "")?;
    if raw.is_empty() {
        return Ok(None);
    }
    let saved: Manifest = serde_json::from_str(&raw)
        .map_err(|_| Fault::conflict("Invalid saved native extension revision."))?;
    if !same_contract(current, &saved) {
        return Err(Fault::conflict(
            "Saved extension belongs to a different data contract.",
        ));
    }
    Ok(Some(saved))
}

pub(super) fn command(db: &Connection, args: &[String]) -> Result<Value> {
    let [op, id, rest @ ..] = args else {
        return Err(Fault::bad(USAGE));
    };
    if !id_ok(id, 64) {
        return Err(Fault::bad("Invalid plugin ID."));
    }
    let (file, flags) = match (op.as_str(), rest) {
        ("history", []) | ("rollback", _) => (None, rest),
        ("update", [path, flags @ ..]) => (Some(path), flags),
        _ => return Err(Fault::bad(USAGE)),
    };
    let expected = match flags {
        [] => None,
        [f] if f == "--dry-run" => None,
        [f, hash]
            if f == "--apply"
                && hash.len() == 64
                && hash.bytes().all(|x| x.is_ascii_hexdigit()) =>
        {
            Some(hash.as_str())
        }
        _ => return Err(Fault::bad(USAGE)),
    };
    let new = file
        .map(|file| decode_manifest(&read_manifest(Path::new(file))?))
        .transpose()?;
    db::atomic(db, || {
        let mut entries = installed(db)?;
        let registry = validated_registry(&entries)?;
        let i = entries
            .iter()
            .position(|p| p.manifest.id == *id)
            .ok_or_else(Fault::not_found)?;
        let current = &entries[i];
        let key = format!("_wpr_plugin_previous_v1:{id}");
        let backup = previous(db, &key, &current.manifest)?;
        let site = db::opt(db, "siteurl", "")?;
        let mut report = json!({"format":"wordpress-rust/plugin-release-v1","action":op,"plugin":id,
            "site":site,"active":current.active,"current":summary(&current.manifest)?,
            "previous":backup.as_ref().map(summary).transpose()?});
        if op == "history" {
            return Ok(report);
        }
        let candidate = new.or(backup).ok_or_else(Fault::not_found)?;
        if !same_contract(&current.manifest, &candidate) {
            return Err(Fault::conflict(
                "Replacement must preserve plugin ID, storage schema, publication and display flags.",
            ));
        }
        let old = serde_json::to_string(&current.manifest).map_err(Fault::internal)?;
        report["from"] = describe(current);
        let replacement = Installed {
            active: current.active,
            manifest: candidate,
        };
        report["to"] = describe(&replacement);
        report["proposed"] = summary(&replacement.manifest)?;
        entries[i] = replacement;
        let checked = validated_registry(&entries)?;
        let changed = checked != registry;
        let pin = format!(
            "wpr-plugin-release-v1\n{}\n{}\n{report}",
            auth::digest(&registry),
            auth::digest(&checked)
        );
        let hash = auth::digest(&pin);
        if expected.is_some_and(|provided| provided != hash) {
            return Err(Fault::conflict(
                "Review the current plugin plan before applying it.",
            ));
        }
        if expected.is_some() && changed {
            db::set(db, &key, &old)?;
            db::set(db, super::OPTION, &checked)?;
        }
        report["plan_sha256"] = json!(hash);
        report["dry_run"] = json!(expected.is_none());
        report["would_change"] = json!(changed);
        report["applied"] = json!(expected.is_some() && changed);
        Ok(report)
    })
}
