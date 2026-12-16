//! Local input trees and explicitly new output paths for offline migration.
use crate::error::{Fault, Result};
use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};

pub(crate) fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}
pub(crate) fn ordinary(path: &Path) -> Result<PathBuf> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(Fault::bad("Use a direct path without '..'."));
    }
    let absolute = std::path::absolute(path)?;
    for p in absolute.ancestors() {
        if is_link(&fs::symlink_metadata(p)?) {
            return Err(Fault::bad(
                "Migration paths cannot include symbolic links or reparse points.",
            ));
        }
    }
    Ok(absolute.canonicalize()?)
}

pub(crate) fn component(s: &str) -> bool {
    // Restrict each component even on hosts where Windows device names and
    // alternate stream syntax would otherwise be ordinary file names.
    let stem = s
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !s.is_empty()
        && s.len() <= 255
        && !s.ends_with(['.', ' '])
        && !s.contains(['/', ':', '\\', '?', '*', '<', '>', '"', '|'])
        && !s.chars().any(char::is_control)
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

pub(crate) fn output_path(target: &Path) -> Result<PathBuf> {
    if target.components().any(|v| v == Component::ParentDir) {
        return Err(Fault::bad("Choose a direct output path."));
    }
    let target = std::path::absolute(target)?;
    let name = target
        .file_name()
        .and_then(|v| v.to_str())
        .filter(|v| component(v))
        .ok_or_else(|| Fault::bad("Choose a new destination name."))?;
    let parent = ordinary(
        target
            .parent()
            .ok_or_else(|| Fault::bad("Missing destination parent."))?,
    )?;
    Ok(parent.join(name))
}

pub(crate) fn output_dir(target: &Path) -> Result<PathBuf> {
    let path = output_path(target)?;
    let parent = path
        .parent()
        .ok_or_else(|| Fault::bad("Missing destination parent."))?;
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut private = builder;
        private.mode(0o700);
        private
    };
    builder.create(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            Fault::conflict("Choose a new directory; existing output cannot be overwritten.")
        } else {
            Fault::from(e)
        }
    })?;
    let checked = ordinary(&path)?;
    if checked.parent() != Some(parent) {
        return Err(Fault::bad("Invalid output folder."));
    }
    Ok(checked)
}

pub(crate) fn create_private(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = create_private(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
