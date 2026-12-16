//! Reconstruct one bounded WXR document before ordinary two-pass import.
//! All nodes representing content remain original XML, including CDATA.
//! Never make a partially reconciled series of commits per input file.
use super::{
    Element, MAX_XML, TERM_TAGS, WP, channel, children, document, field, integer, read_dump,
    source_name,
};
use crate::{
    auth::digest,
    error::{Fault, Result},
    paths,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::ErrorKind,
    path::Path,
};

const USAGE: &str = "Use join-wxr NEW.xml PART1 PART2 [PART...] [--dry-run | --apply PLAN_SHA256].";
const RECORDS: usize = 200_000;

type HeaderSignature = (String, BTreeMap<String, String>, Vec<String>);
#[derive(Default)]
struct Headers {
    shape: Option<HeaderSignature>,
    identities: HashMap<(&'static str, i64), String>,
    labels: HashMap<(&'static str, String, String), i64>,
    posts: HashSet<i64>,
    comments: HashSet<i64>,
    prefix: String,
    entries: String,
    items: String,
    duplicates: usize,
    authors: usize,
    nodes: usize,
}
fn id(n: Element, name: &'static str) -> Result<i64> {
    let n_id = integer(n, name)?;
    if children(n, Some(WP), name).count() != 1 || n_id <= 0 || n_id > i64::MAX / 2 {
        return Err(Fault::bad("Each WXR record needs one positive source ID."));
    }
    Ok(n_id)
}
fn label(n: Element, name: &'static str) -> Result<String> {
    let value = field(n, name);
    if children(n, Some(WP), name).count() != 1 || value.trim().is_empty() || value.len() > 2048 {
        return Err(Fault::bad("Missing or ambiguous WXR identity."));
    }
    Ok(value)
}

impl Headers {
    fn catalog(&mut self, n: Element, tag: &str, raw: &str) -> Result<()> {
        let (kind, key, tax, slug) = if tag == "author" {
            (
                "author",
                id(n, "author_id")?,
                String::new(),
                label(n, "author_login")?,
            )
        } else {
            let [_, kind, slug, _, _, _] = TERM_TAGS
                .into_iter()
                .find(|row| row[0] == tag)
                .ok_or_else(|| Fault::bad("Unknown WXR catalog."))?;
            let tax = if kind.is_empty() {
                label(n, "term_taxonomy")?
            } else {
                kind.to_owned()
            };
            let value = super::normalized(&label(n, slug)?);
            if value.is_empty() {
                return Err(Fault::bad("Ambiguous term slug."));
            }
            ("term", id(n, "term_id")?, tax, value)
        };
        if self
            .labels
            .insert((kind, tax, slug), key)
            .is_some_and(|old| old != key)
        {
            return Err(Fault::conflict(
                "The same author or term has more than one ID.",
            ));
        }
        let hash = digest(raw);
        match self.identities.get(&(kind, key)) {
            Some(prior) if prior != &hash => {
                return Err(Fault::conflict(
                    "An author or term differs between WXR records.",
                ));
            }
            Some(_) => self.duplicates += 1,
            None => {
                if kind == "author" {
                    self.authors += 1;
                }
                self.identities.insert((kind, key), hash);
                self.entries.push_str(raw);
                self.entries.push('\n');
            }
        }
        Ok(())
    }
    fn input(&mut self, text: &str) -> Result<Value> {
        let doc = document(text)?;
        let root = doc.root_element();
        let container = channel(root)?;
        if !root.has_tag_name("rss")
            || root.attribute("version") != Some("2.0")
            || root.children().filter(|n| n.is_element()).count() != 1
            || container.attributes().len() != 0
            || doc.descendants().any(|n| n.is_pi())
            || text[..root.range().start].contains("<!DOCTYPE")
            || children(container, Some(WP), "wxr_version").count() != 1
            || children(container, Some(WP), "base_blog_url").count() != 1
            || children(container, Some(WP), "base_site_url").count() > 1
        {
            return Err(Fault::bad(
                "Expected one complete WordPress RSS 2.0 channel per file.",
            ));
        }
        self.nodes += doc.descendants().count();
        if self.nodes > 1_000_000 {
            return Err(Fault::bad(
                "Combined WXR documents exceed the XML node limit.",
            ));
        }
        let source = source_name(container)?;
        let namespaces = container
            .namespaces()
            .map(|ns| (ns.name().unwrap_or("").to_owned(), ns.uri().to_owned()))
            .collect::<BTreeMap<_, _>>();
        let first = container
            .children()
            .find(|n| n.is_element())
            .ok_or_else(|| Fault::bad("Empty WXR channel."))?;
        let initial = self.shape.is_none();
        if initial {
            self.prefix
                .push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
            self.prefix
                .push_str(&text[root.range().start..first.range().start]);
        }
        let mut metadata = vec![];
        let before = self.posts.len();
        for n in container.children() {
            if n.is_text() && n.text().is_some_and(|v| !v.trim().is_empty()) {
                return Err(Fault::bad("Unexpected text directly in WXR channel."));
            }
            if !n.is_element() {
                continue;
            }
            let raw = &text[n.range()];
            let tag = n.tag_name().name();
            match (n.tag_name().namespace(), tag) {
                (Some(WP), "author" | "category" | "tag" | "term") => self.catalog(n, tag, raw)?,
                (None, "item") => {
                    if !self.posts.insert(id(n, "post_id")?) {
                        return Err(Fault::conflict(
                            "Repeated WXR post ID; use disjoint export parts.",
                        ));
                    }
                    for c in children(n, Some(WP), "comment") {
                        if !self.comments.insert(id(c, "comment_id")?) {
                            return Err(Fault::conflict("Repeated WXR comment ID."));
                        }
                    }
                    self.items.push_str(raw);
                    self.items.push('\n');
                }
                _ => {
                    if !matches!(
                        (n.tag_name().namespace(), tag),
                        (None, "pubDate" | "lastBuildDate")
                    ) {
                        metadata.push(digest(raw));
                    }
                    if initial {
                        self.prefix.push_str(raw);
                        self.prefix.push('\n');
                    }
                }
            }
            if self.posts.len() + self.comments.len() + self.identities.len() > RECORDS {
                return Err(Fault::bad("Too many WXR records."));
            }
        }
        let signature = (source, namespaces, metadata);
        match &self.shape {
            Some(old) if old != &signature => {
                return Err(Fault::conflict(
                    "Use matching WordPress source, namespaces and export headers.",
                ));
            }
            None => self.shape = Some(signature),
            _ => {}
        }
        Ok(json!({"sha256":digest(text),"items":self.posts.len()-before,"bytes":text.len()}))
    }
    fn finish(self, parts: Vec<Value>, output: &str) -> Result<(String, Value)> {
        if self.posts.is_empty() {
            return Err(Fault::bad("No WXR items to combine."));
        }
        let mut combined = self.prefix;
        combined.push_str(&self.entries);
        combined.push_str(&self.items);
        combined.push_str("</channel>\n</rss>\n");
        let doc = document(&combined)?;
        let ch = channel(doc.root_element())?;
        let (source, _, _) = self.shape.ok_or_else(|| Fault::bad(USAGE))?;
        if source_name(ch)? != source || children(ch, None, "item").count() != self.posts.len() {
            return Err(Fault::bad("Could not verify combined WXR."));
        }
        let sha = digest(&combined);
        let proof = digest(
            &json!({"format":"wpr-join-v1","destination":output,"sha256":sha,"parts":parts})
                .to_string(),
        );
        let report = json!({"parts":parts,"source_sha256":digest(&source),"items":self.posts.len(),"comments":self.comments.len(),
            "authors":self.authors,"terms":self.identities.len()-self.authors,"duplicate_catalog_entries":self.duplicates,
            "bytes":combined.len(),"sha256":sha,"plan_sha256":proof});
        Ok((combined, report))
    }
}

pub fn command(args: &[String]) -> Result<()> {
    let (files, apply) = match args {
        [files @ .., flag, hash] if flag == "--apply" => (files, Some(hash.as_str())),
        [files @ .., flag] if flag == "--dry-run" => (files, None),
        _ => (args, None),
    };
    if !(3..=33).contains(&files.len()) || files.iter().any(|s| s.is_empty() || s.starts_with('-'))
    {
        return Err(Fault::bad(USAGE));
    }
    let destination = paths::output_path(Path::new(&files[0]))?;
    if !destination
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
    {
        return Err(Fault::bad("Choose a new .xml output file."));
    }
    match std::fs::symlink_metadata(&destination) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
        Ok(_) => return Err(Fault::conflict("The output already exists.")),
    }
    let mut remaining = MAX_XML;
    let mut headers = Headers::default();
    let mut parts = vec![];
    let mut seen = HashSet::new();
    for part in &files[1..] {
        let data = read_dump(Path::new(part), remaining)?;
        remaining -= data.len() as u64;
        let text = std::str::from_utf8(&data).map_err(|_| Fault::bad("Use UTF-8 WXR parts."))?;
        let info = headers.input(text)?;
        if !seen.insert(info["sha256"].as_str().unwrap_or_default().to_owned()) {
            return Err(Fault::conflict("Repeated WXR part."));
        }
        parts.push(info);
    }
    let (body, mut report) = headers.finish(
        parts,
        destination
            .to_str()
            .ok_or_else(|| Fault::bad("Use a Unicode output path."))?,
    )?;
    if let Some(hash) = apply {
        if report["plan_sha256"] != hash {
            return Err(Fault::conflict("WXR plan changed. Review it again."));
        }
        paths::write_new(&destination, body.as_bytes())?;
    }
    report["dry_run"] = json!(apply.is_none());
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(Fault::internal)?
    );
    Ok(())
}
