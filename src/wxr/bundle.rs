//! A directory bundle pairs standard WXR with the local, public attachment
//! originals it references. Not an executable archive or an exact DB backup.
use super::{MAX_FILE, MAX_XML, Report, children, field, integer, limited_read, meta, metadata};
use crate::{
    clock::Zone,
    error::{Fault, Result},
    media,
    paths::{self, ordinary, write_new},
};
use roxmltree::{Document, ParsingOptions};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const FORMAT: &str = "wordpress-rust/wxr-media-v1";
const XML: &str = "content.xml";
const INDEX: &str = "manifest.json";
const UPLOADS: &str = "uploads";
const MAX_INDEX: u64 = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Checksum {
    bytes: u64,
    sha256: String,
}
impl Checksum {
    fn of(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.len() as u64,
            sha256: hex::encode(Sha256::digest(bytes)),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Original {
    attachment: i64,
    mime: String,
    checksum: Checksum,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    format: String,
    wxr: Checksum,
    files: BTreeMap<String, Original>,
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub files: usize,
    pub media_bytes: u64,
    pub xml_bytes: u64,
    pub private_or_missing_attachments: usize,
}

impl Manifest {
    pub(super) fn match_file(&self, name: &str, id: i64, bytes: &[u8]) -> Result<()> {
        if !self.files.get(name).is_some_and(|entry| {
            entry.attachment == id
                && entry.checksum == Checksum::of(bytes)
                && media::supported(bytes) == Some(entry.mime.as_str())
        }) {
            return Err(Fault::conflict(
                "Media does not match the verified bundle manifest.",
            ));
        }
        Ok(())
    }

    fn inspect(&self, xml: &str) -> Result<Summary> {
        if self.format != FORMAT || self.wxr != Checksum::of(xml.as_bytes()) {
            return Err(Fault::conflict(
                "The format or WXR checksum does not match.",
            ));
        }
        let document = Document::parse_with_options(
            xml,
            ParsingOptions {
                allow_dtd: false,
                nodes_limit: 1_000_000,
                ..Default::default()
            },
        )
        .map_err(|_| Fault::bad("Malformed WXR document in bundle."))?;
        let channel = children(document.root_element(), None, "channel")
            .next()
            .ok_or_else(|| Fault::bad("Missing WXR channel."))?;
        if field(channel, "wxr_version") != "1.2" {
            return Err(Fault::bad("Bundle requires WXR 1.2."));
        }
        let mut seen = BTreeSet::new();
        let mut private_or_missing_attachments = 0;
        for item in children(channel, None, "item") {
            if field(item, "post_type") != "attachment" {
                continue;
            }
            if field(item, "status") != "inherit" || !field(item, "post_password").is_empty() {
                private_or_missing_attachments += 1;
                continue;
            }
            let name = metadata(&meta(item, "postmeta"), "_wp_attached_file");
            let id = integer(item, "post_id")?;
            if !paths::component(&name)
                || !self
                    .files
                    .get(&name)
                    .is_some_and(|entry| entry.attachment == id)
                || !seen.insert(name)
            {
                return Err(Fault::conflict(
                    "WXR attachments and bundle inventory differ.",
                ));
            }
        }
        if self.files.len() != seen.len() {
            return Err(Fault::conflict("The bundle includes unreferenced media."));
        }
        Ok(Summary {
            files: seen.len(),
            media_bytes: self.files.values().map(|v| v.checksum.bytes).sum(),
            xml_bytes: self.wxr.bytes,
            private_or_missing_attachments,
        })
    }
}

pub fn export_bundle(db: &Connection, base: &str, dest: &Path) -> Result<Summary> {
    let tx = db.unchecked_transaction()?;
    let xml = super::export_body(db, base)?;
    let directory = paths::output_dir(dest)?;
    let uploads = paths::output_dir(&directory.join(UPLOADS))?;
    write_new(&directory.join(XML), xml.as_bytes())?;
    let mut manifest = Manifest {
        format: FORMAT.into(),
        wxr: Checksum::of(xml.as_bytes()),
        files: BTreeMap::new(),
    };
    {
        let mut query=db.prepare("SELECT p.ID,p.post_mime_type,m.filename,m.bytes FROM media m JOIN wp_posts p ON p.ID=m.attachment
            WHERE p.post_type='attachment' AND p.post_status='inherit' AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID) ORDER BY p.ID")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let attachment: i64 = row.get(0)?;
            let mime: String = row.get(1)?;
            let name: String = row.get(2)?;
            let bytes: Vec<u8> = row.get(3)?;
            if !paths::component(&name)
                || bytes.len() as u64 > MAX_FILE
                || media::supported(&bytes) != Some(mime.as_str())
            {
                return Err(Fault::bad(
                    "Unsupported or incorrectly labelled media in this site.",
                ));
            }
            write_new(&uploads.join(&name), &bytes)?;
            manifest.files.insert(
                name,
                Original {
                    attachment,
                    mime,
                    checksum: Checksum::of(&bytes),
                },
            );
        }
    }
    tx.commit()?;
    manifest.inspect(&xml)?;
    let index = serde_json::to_vec_pretty(&manifest).map_err(Fault::internal)?;
    if index.len() as u64 > MAX_INDEX {
        return Err(Fault::bad("Bundle manifest exceeds 16 MiB."));
    }
    // Write the manifest only after all original files and references agree.
    write_new(&directory.join(INDEX), &index)?;
    verify_bundle(&directory)
}

fn names(path: &Path) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(path)? {
        let item = entry?;
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| Fault::bad("Expected UTF-8 bundle paths."))?;
        if !paths::component(&name)
            || paths::is_link(&fs::symlink_metadata(item.path())?)
            || !names.insert(name)
        {
            return Err(Fault::bad("Unexpected or linked path in bundle."));
        }
    }
    Ok(names)
}
struct Verified {
    xml: String,
    uploads: PathBuf,
    manifest: Manifest,
    summary: Summary,
}
fn load(directory: &Path) -> Result<Verified> {
    let root = ordinary(directory)?;
    if !root.is_dir() || names(&root)? != BTreeSet::from([XML.into(), INDEX.into(), UPLOADS.into()])
    {
        return Err(Fault::bad(
            "Expected only content.xml, uploads and manifest.json.",
        ));
    }
    let uploads = ordinary(&root.join(UPLOADS))?;
    let index = limited_read(&root.join(INDEX), MAX_INDEX)?;
    let manifest: Manifest =
        serde_json::from_slice(&index).map_err(|_| Fault::bad("Malformed bundle manifest."))?;
    if !uploads.is_dir() || names(&uploads)? != manifest.files.keys().cloned().collect() {
        return Err(Fault::conflict("The upload inventory changed."));
    }
    let xml = String::from_utf8(limited_read(&root.join(XML), MAX_XML)?)
        .map_err(|_| Fault::bad("Expected UTF-8 WXR."))?;
    for (file, entry) in &manifest.files {
        let bytes = super::local_file(&uploads, file)?
            .ok_or_else(|| Fault::conflict("Missing local original."))?;
        manifest.match_file(file, entry.attachment, &bytes)?;
    }
    let summary = manifest.inspect(&xml)?;
    Ok(Verified {
        xml,
        uploads,
        manifest,
        summary,
    })
}
pub fn verify_bundle(directory: &Path) -> Result<Summary> {
    Ok(load(directory)?.summary)
}
pub fn import_bundle(
    db: &Connection,
    base: &str,
    directory: &Path,
    dry_run: bool,
) -> Result<Report> {
    let bundle = load(directory)?;
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)?;
    let report = super::import_in_transaction(
        db,
        base,
        &bundle.xml,
        Some(&bundle.uploads),
        dry_run,
        Zone::load(db)?,
        Some(&bundle.manifest),
    )?;
    if dry_run {
        tx.rollback()?;
    } else {
        tx.commit()?;
    }
    Ok(report)
}
