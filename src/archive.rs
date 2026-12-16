//! Deterministic STORE-only ZIP32 for reviewed in-memory files. No extraction.
//! Callers select fixed names; reject nonportable paths and collisions here too.
use crate::{
    error::{Fault, Result},
    paths,
};
use flate2::Crc;
use std::collections::HashSet;

fn shorts(dst: &mut Vec<u8>, values: &[u16]) {
    for v in values {
        dst.extend_from_slice(&v.to_le_bytes());
    }
}
fn longs(dst: &mut Vec<u8>, values: &[u32]) {
    for v in values {
        dst.extend_from_slice(&v.to_le_bytes());
    }
}

pub(crate) fn store<'a>(
    entries: impl ExactSizeIterator<Item = (String, &'a [u8])>,
    limit: usize,
) -> Result<Vec<u8>> {
    let count = entries.len();
    if !(1..=32).contains(&count) || limit > 32 * 1024 * 1024 {
        return Err(Fault::conflict("Invalid archive bounds."));
    }
    let count = count as u16;
    let mut names = HashSet::new();
    let mut directories = HashSet::new();
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (path, body) in entries {
        let key = path.to_ascii_lowercase();
        if path.len() > 160
            || !path.split('/').all(|part| {
                paths::component(part)
                    && !part.starts_with('.')
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
            || directories.contains(&key)
            || !names.insert(key.clone())
        {
            return Err(Fault::conflict("Invalid or duplicate archive path."));
        }
        for (i, _) in key.match_indices('/') {
            if names.contains(&key[..i]) {
                return Err(Fault::conflict("Archive file is also a directory."));
            }
            directories.insert(key[..i].to_owned());
        }
        if body.len() > limit
            || out.len() + central.len() + body.len() + 2 * path.len() + 76 + 22 > limit
        {
            return Err(Fault::conflict("Archive exceeds its size limit."));
        }
        let offset = out.len() as u32;
        let size = body.len() as u32;
        let mut crc = Crc::new();
        crc.update(body);
        // Version 2.0, UTF-8, STORE, fixed DOS timestamp 1980-01-01.
        let mut fields = Vec::with_capacity(26);
        shorts(&mut fields, &[20, 0x0800, 0, 0, 0x21]);
        longs(&mut fields, &[crc.sum(), size, size]);
        shorts(&mut fields, &[path.len() as u16, 0]);
        longs(&mut out, &[0x04034b50]);
        out.extend_from_slice(&fields);
        out.extend_from_slice(path.as_bytes());
        out.extend_from_slice(body);
        longs(&mut central, &[0x02014b50]);
        shorts(&mut central, &[20]);
        central.extend_from_slice(&fields);
        shorts(&mut central, &[0, 0, 0]);
        longs(&mut central, &[0, offset]);
        central.extend_from_slice(path.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    longs(&mut out, &[0x06054b50]);
    shorts(&mut out, &[0, 0, count, count]);
    longs(&mut out, &[central.len() as u32, start]);
    shorts(&mut out, &[0]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuse_nonportable_or_colliding_names_and_enforce_bounds_before_writing() {
        let build = |names: &[&str], limit| {
            store(
                names.iter().map(|name| (name.to_string(), &b"A"[..])),
                limit,
            )
        };
        for key in [
            "",
            ".",
            "..",
            "../entry",
            "/root",
            ".hidden",
            "a//b",
            "CON.txt",
            "folder/LPT1",
            "x\\file",
            "file:alternate",
            "trailing.",
            "x/../y",
            "a/./b",
        ] {
            assert!(build(&[key], 1024).is_err(), "{key}");
        }
        assert!(build(&[], 1024).is_err());
        assert!(build(&["Foo/A", "foo/a"], 1024).is_err());
        for pair in [
            ["Foo", "foo/Nested/B"],
            ["A/B", "a"],
            ["dir/part/file", "Dir/Part"],
        ] {
            assert!(build(&pair, 1024).is_err());
        }
        assert!(build(&["dir/nested", "dir/neighbour"], 1024).is_ok());
        assert!(build(&["entry"], 108).is_err());
        assert_eq!(build(&["entry"], 109).unwrap().len(), 109);
        assert!(build(&["entry"], 33 * 1024 * 1024).is_err());
    }
}
