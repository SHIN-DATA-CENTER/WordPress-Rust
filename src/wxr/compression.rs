//! Bounded, single-member gzip support for explicit *offline text dumps*.
//! Never interpret filenames in a gzip header or write extracted data to disk.
use crate::{
    error::{Fault, Result},
    paths,
};
use flate2::bufread::GzDecoder;
use std::{io::Read, path::Path};

pub(crate) fn read_dump(path: &Path, max: u64) -> Result<Vec<u8>> {
    let path = paths::ordinary(path)?;
    let gzip = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gz"));
    let wire = super::limited_read(&path, max)?;
    decode(wire, max, gzip)
}
fn bad() -> Fault {
    Fault::bad("Expected one complete, valid gzip member without trailing data.")
}
fn decode(wire: Vec<u8>, max: u64, expect_gzip: bool) -> Result<Vec<u8>> {
    if !wire.starts_with(&[0x1f, 0x8b]) {
        return if expect_gzip { Err(bad()) } else { Ok(wire) };
    }
    // bufread leaves any subsequent member/trailer in the input slice.
    // Reading up to *one beyond* the limit also validates CRC and ISIZE at
    // exact size without trusting a wraparound-prone length in the trailer.
    let mut decoder = GzDecoder::new(wire.as_slice());
    let mut bytes = Vec::new();
    decoder
        .by_ref()
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| bad())?;
    if bytes.len() as u64 > max {
        return Err(Fault::bad(
            "Expanded text dump exceeds the import size limit.",
        ));
    }
    if !decoder.get_ref().is_empty() || bytes.starts_with(&[0x1f, 0x8b]) {
        return Err(bad());
    }
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;
    fn zip(data: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }
    #[test]
    fn exact_limits_crc_and_single_member_framing() {
        let archive = zip(b"data");
        assert_eq!(decode(archive.clone(), 4, true).unwrap(), b"data");
        assert_eq!(decode(archive.clone(), 4, false).unwrap(), b"data");
        assert!(decode(archive.clone(), 3, true).is_err());
        assert!(decode(b"data".to_vec(), 4, true).is_err());
        assert!(decode(zip(&archive), 128, false).is_err());
        for n in 1..=archive.len() {
            assert!(decode(archive[..archive.len() - n].to_vec(), 128, true).is_err());
        }
        for n in 1..=8 {
            let mut corrupted = archive.clone();
            corrupted[archive.len() - n] ^= 1;
            assert!(decode(corrupted, 4, true).is_err());
        }
        for extra in [vec![1], zip(b""), archive.clone()] {
            assert!(decode([archive.clone(), extra].concat(), 128, true).is_err());
        }
    }
    #[test]
    fn both_input_size_and_inflated_size_are_independently_limited() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), zip(b"x")).unwrap();
        assert!(read_dump(file.path(), 16).is_err());
        let encoded = zip(&[7; 4096]);
        assert!(encoded.len() < 512);
        std::fs::write(file.path(), encoded).unwrap();
        assert!(read_dump(file.path(), 512).is_err());
        assert_eq!(read_dump(file.path(), 4096).unwrap(), vec![7; 4096]);
    }
}
