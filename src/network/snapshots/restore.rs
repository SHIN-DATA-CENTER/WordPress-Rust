//! Restore all sites into a new private rehearsal directory. The runtime
//! subdirectory appears only after the complete network has been staged.
use super::{Manifest, inventory};
use crate::{
    db,
    error::{Fault, Result},
    network, paths,
    snapshot::{self, Snapshot},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const VERSION: &str = "wordpress-rust/reviewed-network-restore-v1";
const USAGE: &str =
    "Use network restore BACKUP_DIR NEW_CONTAINER [--dry-run | --apply PLAN_SHA256].";

fn changed() -> Fault {
    Fault::conflict(
        "Network backup or destination changed. Isolate the partial output and review again.",
    )
}
fn nested(parent: &Path, ancestor: &Path) -> bool {
    parent.starts_with(ancestor)
        || cfg!(windows)
            && parent
                .ancestors()
                .any(|p| p.as_os_str().eq_ignore_ascii_case(ancestor.as_os_str()))
}

fn read_sites(origin: &str, source: &Path, manifest: &Manifest) -> Result<Vec<Snapshot>> {
    if !manifest
        .sites
        .first()
        .is_some_and(|site| site.slug.is_empty())
    {
        return Err(Fault::bad("An active primary site is required."));
    }
    let mut checked = Vec::with_capacity(manifest.sites.len());
    for site in &manifest.sites {
        let path = db::site_path(source, &site.slug)?;
        let base = network::site_url(origin, &site.slug);
        let state = snapshot::inspect_for(&path, Some(&base))?;
        if state.sha256 != site.sha256 || state.bytes != site.bytes {
            return Err(changed());
        }
        if site.slug.is_empty() != state.root_site || site.slug.is_empty() && state.archived {
            return Err(Fault::bad("Invalid or archived primary site."));
        }
        checked.push(state);
    }
    Ok(checked)
}

fn absent(path: &Path) -> Result<()> {
    if !matches!(fs::symlink_metadata(path),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
        return Err(changed());
    }
    Ok(())
}
fn sync_directory(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn stage(
    source: &Path,
    container: &Path,
    manifest: &Manifest,
    states: &[Snapshot],
    manifest_hash: &str,
) -> Result<Vec<Snapshot>> {
    let dir = paths::output_dir(container)?;
    let pending = paths::output_dir(&dir.join("pending-sites"))?;
    let data = dir.join("data");
    let temp = dir.join("pending.snapshot");
    let mut copies = Vec::with_capacity(states.len());
    for (item, expected) in manifest.sites.iter().zip(states) {
        let input = db::site_path(source, &item.slug)?;
        let stored = db::site_path(&pending, &item.slug)?;
        let copy = snapshot::stage(&input, &temp, expected)?;
        absent(&stored)?;
        fs::rename(&temp, &stored)?;
        copies.push(copy);
    }
    if inventory(source)?.1 != manifest_hash
        || paths::ordinary(&dir)? != dir
        || paths::ordinary(&pending)? != pending
        || fs::read_dir(&pending)?.count() != copies.len()
        || db::all_sites(&pending)?.len() != copies.len()
    {
        return Err(changed());
    }
    for (item, copy) in manifest.sites.iter().zip(&copies) {
        let reread = super::checksum(&db::site_path(&pending, &item.slug)?)?;
        if reread.sha256 != copy.sha256 || reread.bytes != copy.bytes {
            return Err(changed());
        }
    }
    // Only sanitized and rechecked files reach this point. The pending tree
    // and its final sibling share the same newly created private parent.
    sync_directory(&pending)?;
    absent(&data)?;
    fs::rename(&pending, data)?;
    sync_directory(&dir)?;
    Ok(copies)
}

pub(in crate::network) fn run(origin: &str, options: &[&str]) -> Result<()> {
    let (folder, out, approval) = match options {
        [folder, out] | [folder, out, "--dry-run"] => (*folder, *out, None),
        [folder, out, "--apply", proof] => (*folder, *out, Some(*proof)),
        _ => return Err(Fault::bad(USAGE)),
    };
    let source = paths::ordinary(snapshot::local(folder)?)?;
    let target = snapshot::unused(snapshot::local(out)?)?;
    if nested(&target, &source) {
        return Err(Fault::bad(
            "Choose a new private container outside the network backup.",
        ));
    }
    let (manifest, manifest_hash) = inventory(&source)?;
    let sites = read_sites(origin, &source, &manifest)?;
    let archived = sites.iter().filter(|site| site.archived).count();
    let plan = serde_json::to_vec(&(VERSION, origin, &manifest_hash, &source, &target, &sites))
        .map_err(Fault::internal)?;
    let proof = hex::encode(Sha256::digest(plan));
    let restored = match approval {
        None => None,
        Some(value) if proof == value => {
            Some(stage(&source, &target, &manifest, &sites, &manifest_hash)?)
        }
        Some(_) => {
            return Err(Fault::conflict(
                "Source, site state or target does not match the reviewed network plan.",
            ));
        }
    };
    println!(
        "{}",
        json!({"format":VERSION,"dry_run":restored.is_none(),"plan_sha256":proof,
        "manifest_sha256":manifest_hash,"site_count":sites.len(),"archived":archived,
        "sites":sites,"restored":restored,"data_subdirectory":"data"})
    );
    Ok(())
}
