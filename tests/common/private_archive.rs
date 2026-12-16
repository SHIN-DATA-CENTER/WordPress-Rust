//! A small independent decoder for the two STORE entries in a private archive.
//! Do not extract arbitrary paths. Compare each member to the reviewed loose report.
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub fn verify(dir: &Path, loose: &Path) -> Vec<u8> {
    let archive = dir.join("export.zip");
    let sums = dir.join("SHA256SUMS");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [dir, archive.as_path(), sums.as_path()] {
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }
    let bytes = fs::read(&archive).unwrap();
    assert_eq!(
        fs::read_to_string(&sums).unwrap(),
        format!("{}  export.zip\n", hex::encode(Sha256::digest(&bytes)))
    );
    let word =
        |offset: usize| u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap()) as usize;
    let long =
        |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
    let end = bytes.len() - 22;
    assert_eq!(long(end), 0x06054b50);
    assert_eq!(long(end + 4), 0);
    assert_eq!((word(end + 8), word(end + 10), word(end + 20)), (2, 2, 0));
    let start = long(end + 16);
    assert_eq!(start + long(end + 12), end);
    let (mut entry, mut central) = (0, start);
    for (name, plain) in [
        ("export.json", "report.json"),
        ("index.html", "report.html"),
    ] {
        assert_eq!(long(entry), 0x04034b50);
        assert_eq!(long(central), 0x02014b50);
        assert_eq!(long(central + 42), entry);
        assert_eq!(
            &bytes[entry + 4..entry + 30],
            &bytes[central + 6..central + 32]
        );
        assert_eq!(word(entry + 6), 0x800);
        assert_eq!(word(entry + 8), 0);
        assert_eq!(word(entry + 26), name.len());
        assert_eq!(word(entry + 28), 0);
        assert_eq!(word(central + 32), 0);
        let head = entry + 30;
        assert_eq!(&bytes[head..head + name.len()], name.as_bytes());
        assert_eq!(
            &bytes[central + 46..central + 46 + name.len()],
            name.as_bytes()
        );
        let body = head + name.len();
        let expected = fs::read(loose.join(plain)).unwrap();
        assert_eq!(long(entry + 18), expected.len());
        assert_eq!(long(entry + 22), expected.len());
        assert!(&bytes[body..body + expected.len()] == expected.as_slice());
        let mut checksum = flate2::Crc::new();
        checksum.update(&expected);
        assert_eq!(long(entry + 14), checksum.sum() as usize);
        entry = body + expected.len();
        central += 46 + name.len();
    }
    assert_eq!(entry, start);
    assert_eq!(central, end);
    bytes
}
