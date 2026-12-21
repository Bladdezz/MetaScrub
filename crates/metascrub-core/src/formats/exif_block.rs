use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use exif::{Context, Exif, In, Reader, Tag};

use super::truncate;
use crate::{Error, MetadataEntry, Result};

/// Entries from a raw EXIF (TIFF-structured) block.
pub(crate) fn entries_from_raw(raw: &[u8]) -> Vec<MetadataEntry> {
    match Reader::new().read_raw(raw.to_vec()) {
        Ok(exif) => entries(&exif),
        Err(_) => vec![MetadataEntry::new("EXIF", "EXIF block", format!("{} bytes (unparseable)", raw.len()))],
    }
}

/// EXIF from a whole file in any container kamadak-exif understands (HEIF, TIFF, ...).
pub(crate) fn inspect_container(path: &Path) -> Result<Vec<MetadataEntry>> {
    let mut reader = BufReader::new(File::open(path)?);
    match Reader::new().read_from_container(&mut reader) {
        Ok(exif) => Ok(entries(&exif)),
        Err(exif::Error::NotFound(_)) => Ok(Vec::new()),
        Err(e) => Err(Error::malformed("EXIF", e)),
    }
}

fn entries(exif: &Exif) -> Vec<MetadataEntry> {
    exif.fields()
        .filter(|f| !is_structural(f.tag))
        .map(|f| {
            let group = match (f.tag.context(), f.ifd_num) {
                (Context::Gps, _) => "GPS",
                (_, In::THUMBNAIL) => "EXIF thumbnail",
                _ => "EXIF",
            };
            let value = truncate(f.display_value().with_unit(exif).to_string(), 160);
            MetadataEntry::new(group, f.tag.to_string(), value)
        })
        .collect()
}

/// Pointer and layout tags that carry no information of their own.
fn is_structural(tag: Tag) -> bool {
    matches!(
        tag,
        Tag::ExifIFDPointer
            | Tag::GPSInfoIFDPointer
            | Tag::InteropIFDPointer
            | Tag::JPEGInterchangeFormat
            | Tag::JPEGInterchangeFormatLength
    )
}

/// The EXIF orientation (1–8) if present and not the default.
pub(crate) fn orientation(raw: &[u8]) -> Option<u16> {
    let exif = Reader::new().read_raw(raw.to_vec()).ok()?;
    let value = exif.get_field(Tag::Orientation, In::PRIMARY)?.value.get_uint(0)?;
    (2..=8).contains(&value).then_some(value as u16)
}

/// A minimal big-endian EXIF block holding only the orientation tag, so
/// phone photos still display the right way up after scrubbing.
pub(crate) fn orientation_only(orientation: u16) -> Vec<u8> {
    let mut b = Vec::with_capacity(26);
    b.extend_from_slice(b"MM\x00\x2A"); // TIFF header, big endian
    b.extend_from_slice(&8u32.to_be_bytes()); // offset of IFD0
    b.extend_from_slice(&1u16.to_be_bytes()); // one entry
    b.extend_from_slice(&0x0112u16.to_be_bytes()); // Orientation
    b.extend_from_slice(&3u16.to_be_bytes()); // SHORT
    b.extend_from_slice(&1u32.to_be_bytes()); // count
    b.extend_from_slice(&orientation.to_be_bytes());
    b.extend_from_slice(&[0, 0]); // value padding
    b.extend_from_slice(&0u32.to_be_bytes()); // no next IFD
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orientation_block_round_trips() {
        for o in 2..=8 {
            assert_eq!(orientation(&orientation_only(o)), Some(o));
        }
        assert_eq!(orientation(&orientation_only(1)), None);
    }
}
