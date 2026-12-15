//! Create a private runtime from a trusted local build. The allowlist is fixed at
//! compile time: runtime state, arbitrary files and site configuration are not inputs.
use crate::{
    db::SCHEMA_VERSION,
    error::{Fault, Result},
    paths,
    themes::Package,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MANIFEST: &str = "manifest.json";
const MAX_EXECUTABLE: u64 = 1024 * 1024 * 1024;
const FILES: &[(&str, &[u8])] = &[
    ("license.txt", include_bytes!("../license.txt")),
    ("RUNTIME.md", include_bytes!("../docs/RUNTIME.md")),
    ("Cargo.lock", include_bytes!("../Cargo.lock")),
    (
        "afterhours.wpr.json",
        include_bytes!("../themes/dist/afterhours.wpr.json"),
    ),
    (
        "fieldnotes.wpr.json",
        include_bytes!("../themes/dist/fieldnotes.wpr.json"),
    ),
];
#[derive(Serialize)]
struct Build {
    project: &'static str,
    version: &'static str,
    target: &'static str,
    debug_assertions: bool,
    database_schema: i64,
    wordpress_reference: &'static str,
    wordpress_commit: &'static str,
    php_runtime: bool,
}

fn build() -> Build {
    Build {
        project: env!("CARGO_PKG_NAME"),
        version: env!("CARGO_PKG_VERSION"),
        target: env!("WPR_TARGET"),
        debug_assertions: cfg!(debug_assertions),
        database_schema: SCHEMA_VERSION,
        wordpress_reference: "7.2",
        wordpress_commit: "911ec97ba04253128a0d7c90a0dad65341a33ca4",
        php_runtime: false,
    }
}

#[derive(Serialize, PartialEq, Eq)]
struct Entry {
    bytes: u64,
    sha256: String,
}

impl Entry {
    fn data(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.len() as u64,
            sha256: hex::encode(Sha256::digest(bytes)),
        }
    }

    fn transfer(source: &Path, mut destination: impl Write, limit: u64) -> Result<Self> {
        let path = paths::ordinary(source)?;
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > limit {
            return Err(Fault::bad(
                "Runtime files must be nonempty, ordinary files of the expected size.",
            ));
        }
        let mut file = File::open(&path)?;
        let mut sha = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        let mut bytes = 0;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            bytes += count as u64;
            if bytes > metadata.len() {
                return Err(Fault::conflict(
                    "Runtime input changed during verification.",
                ));
            }
            sha.update(&buffer[..count]);
            destination.write_all(&buffer[..count])?;
        }
        if bytes != metadata.len() {
            return Err(Fault::conflict(
                "Runtime input changed during verification.",
            ));
        }
        Ok(Self {
            bytes,
            sha256: hex::encode(sha.finalize()),
        })
    }
}

#[derive(Serialize)]
struct Manifest {
    format: &'static str,
    build: Build,
    executable: String,
    files: BTreeMap<String, Entry>,
}

impl Manifest {
    fn expected(destination: Option<&Path>) -> Result<Self> {
        let executable = format!("wordpress-rust{}", env::consts::EXE_SUFFIX);
        let mut files = BTreeMap::new();
        for &(name, bytes) in FILES {
            if let Some(slug) = name.strip_suffix(".wpr.json") {
                let parsed = Package::parse(std::str::from_utf8(bytes).map_err(Fault::internal)?)?;
                if parsed.slug != slug {
                    return Err(Fault::conflict(
                        "Bundled theme identity differs from its file name.",
                    ));
                }
            }
            files.insert(name.to_owned(), Entry::data(bytes));
        }
        let binary = env::current_exe()?;
        let entry = match destination {
            None => Entry::transfer(&binary, io::sink(), MAX_EXECUTABLE)?,
            Some(root) => {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o700);
                }
                let mut target = options.open(root.join(&executable))?;
                let entry = Entry::transfer(&binary, &mut target, MAX_EXECUTABLE)?;
                target.sync_all()?;
                for &(name, bytes) in FILES {
                    paths::write_new(&root.join(name), bytes)?;
                }
                entry
            }
        };
        files.insert(executable.clone(), entry);
        Ok(Self {
            format: "wordpress-rust-runtime-v1",
            build: build(),
            executable,
            files,
        })
    }

    fn encoded(&self) -> Result<Vec<u8>> {
        let mut json = serde_json::to_vec_pretty(self).map_err(Fault::internal)?;
        json.push(b'\n');
        Ok(json)
    }

    fn verify(&self, dir: &Path) -> Result<()> {
        let root = paths::ordinary(dir)?;
        // Never obtain paths, expected digests or commands from the input manifest.
        let manifest = Entry::data(&self.encoded()?);
        let mut count = 0;
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| Fault::bad("Invalid runtime filename."))?;
            let expected = if name == MANIFEST {
                &manifest
            } else {
                self.files
                    .get(name)
                    .ok_or_else(|| Fault::bad("Unexpected runtime entry."))?
            };
            if !entry.file_type()?.is_file()
                || &Entry::transfer(&entry.path(), io::sink(), expected.bytes)? != expected
            {
                return Err(Fault::conflict(
                    "Runtime contents differ from the trusted build.",
                ));
            }
            #[cfg(unix)]
            if name == self.executable {
                use std::os::unix::fs::PermissionsExt;
                if entry.metadata()?.permissions().mode() & 0o100 == 0 {
                    return Err(Fault::bad(
                        "Runtime executable is missing owner execute permission.",
                    ));
                }
            }
            count += 1;
        }
        if count != self.files.len() + 1 {
            return Err(Fault::bad("Missing runtime files."));
        }
        Ok(())
    }
}

pub fn command(op: &str, args: &[String]) -> Result<()> {
    let [dir] = args else {
        if args.is_empty() && matches!(op, "version" | "--version" | "-V") {
            println!(
                "{}",
                serde_json::to_string_pretty(&build()).map_err(Fault::internal)?
            );
            return Ok(());
        }
        return Err(Fault::bad(
            "Use version, package-runtime NEW_DIR or verify-runtime DIR.",
        ));
    };
    let dir = PathBuf::from(dir);
    let manifest = match op {
        "package-runtime" => {
            let root = paths::output_dir(&dir)?;
            let manifest = Manifest::expected(Some(&root))?;
            // A partial build without the final manifest is not a usable package.
            paths::write_new(&root.join(MANIFEST), &manifest.encoded()?)?;
            manifest
        }
        "verify-runtime" => Manifest::expected(None)?,
        _ => return Err(Fault::bad("Unknown runtime command.")),
    };
    manifest.verify(&dir)?;
    println!(
        "{}",
        serde_json::json!({
            "verified": true,
            "build": manifest.build,
            "manifest_sha256": Entry::data(&manifest.encoded()?).sha256,
            "files": manifest.files.len()+1,
            "executable": manifest.executable,
        })
    );
    Ok(())
}
