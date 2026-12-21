//! JPEG, PNG and WebP.
//!
//! Scrubbing works on the container structure only; pixel data is copied
//! byte-for-byte, so there is no re-encoding and no quality loss. Colour
//! profiles are kept (removing them changes how the image looks), and a
//! non-default EXIF orientation is re-added on its own so photos are not
//! shown sideways.

use std::io::Read;

use img_parts::jpeg::{markers, Jpeg, JpegSegment};
use img_parts::png::{Png, PngChunk};
use img_parts::webp::{WebP, CHUNK_EXIF, CHUNK_XMP};
use img_parts::{Bytes, ImageEXIF};

use super::exif_block::{entries_from_raw, orientation, orientation_only};
use super::truncate;
use super::xml::xmp_entries;
use crate::{Error, MetadataEntry, Result};

const XMP_PREFIX: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_EXT_PREFIX: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const ICC_PREFIX: &[u8] = b"ICC_PROFILE\0";
const MPF_PREFIX: &[u8] = b"MPF\0";

// ---------------------------------------------------------------- JPEG

pub(crate) fn inspect_jpeg(data: &[u8]) -> Result<Vec<MetadataEntry>> {
    let jpeg = Jpeg::from_bytes(Bytes::copy_from_slice(data)).map_err(|e| Error::malformed("JPEG", e))?;
    let mut out = Vec::new();
    for seg in jpeg.segments() {
        let c = seg.contents();
        match seg.marker() {
            markers::APP1 if c.starts_with(b"Exif\0\0") => out.extend(entries_from_raw(&c[6..])),
            markers::APP1 if c.starts_with(XMP_PREFIX) => out.extend(xmp_entries(&c[XMP_PREFIX.len()..])),
            markers::APP1 if c.starts_with(XMP_EXT_PREFIX) => {
                out.push(MetadataEntry::new("XMP", "Extended XMP", format!("{} bytes", c.len())))
            }
            markers::APP2 if c.starts_with(MPF_PREFIX) => out.push(MetadataEntry::new(
                "Structure",
                "Embedded images",
                "Secondary images (depth map, HDR gain map, preview) with their own metadata",
            )),
            markers::APP13 => {
                out.push(MetadataEntry::new("IPTC", "Photoshop/IPTC block", format!("{} bytes", c.len())))
            }
            markers::COM => out.push(MetadataEntry::new(
                "Comment",
                "Comment",
                truncate(String::from_utf8_lossy(c).into_owned(), 200),
            )),
            m if is_removable_app(m, c) => out.push(MetadataEntry::new(
                "Other",
                format!("APP{} segment", m - markers::APP0),
                format!("{} bytes", c.len()),
            )),
            _ => {}
        }
    }
    Ok(out)
}

/// APPn segments that are metadata rather than needed for decoding.
fn is_removable_app(marker: u8, contents: &[u8]) -> bool {
    match marker {
        markers::APP0 => !contents.starts_with(b"JFIF\0"),
        markers::APP2 => !contents.starts_with(ICC_PREFIX),
        markers::APP14 => !contents.starts_with(b"Adobe"), // colour transform flag
        m => (markers::APP1..=markers::APP15).contains(&m),
    }
}

pub(crate) fn scrub_jpeg(data: Vec<u8>) -> Result<Vec<u8>> {
    let mut jpeg = Jpeg::from_bytes(Bytes::from(data)).map_err(|e| Error::malformed("JPEG", e))?;
    let orient = jpeg.exif().and_then(|raw| orientation(&raw));

    jpeg.segments_mut().retain(|s| s.marker() != markers::COM && !is_removable_app(s.marker(), s.contents()));

    // The scan segment holds everything after the first SOS marker, including
    // any images appended after the primary image's end (MPF depth/gain maps,
    // each carrying its own EXIF). Cut it at the primary image's EOI.
    if let Some(sos) = jpeg.segments_mut().iter_mut().find(|s| s.has_entropy()) {
        let entropy = sos.entropy_bytes();
        if let Some(end) = primary_image_end(&entropy) {
            if end < entropy.len() {
                *sos = JpegSegment::new_with_entropy(sos.marker(), sos.contents().clone(), entropy.slice(..end));
            }
        }
    }

    if let Some(o) = orient {
        jpeg.set_exif(Some(Bytes::from(orientation_only(o))));
    }
    Ok(jpeg.encoder().bytes().to_vec())
}

trait EntropyBytes {
    fn entropy_bytes(&self) -> Bytes;
}

impl EntropyBytes for JpegSegment {
    /// The entropy-coded data following the segment header.
    fn entropy_bytes(&self) -> Bytes {
        let encoded = self.clone().encoder().bytes();
        let header = 2 + 2 + self.contents().len();
        encoded.slice(header.min(encoded.len())..)
    }
}

/// Offset just past the EOI marker that ends the primary image, walking
/// entropy-coded data and any marker segments between progressive scans.
fn primary_image_end(data: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i + 1 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = data[i + 1];
        match m {
            0x00 | 0xFF => i += 1,        // stuffed byte / fill byte
            0xD0..=0xD7 | 0x01 => i += 2, // restart markers, TEM
            markers::EOI => return Some(i + 2),
            _ => {
                // a marker segment with a length (DHT, DQT, SOS, DRI, APPn, …)
                let len = u16::from_be_bytes([*data.get(i + 2)?, *data.get(i + 3)?]) as usize;
                i += 2 + len;
            }
        }
    }
    None
}

// ---------------------------------------------------------------- PNG

/// Ancillary chunks that affect how the image is displayed; everything else
/// ancillary (text, EXIF, timestamps, private chunks) is removed. Critical
/// chunks (upper-case first letter) are always kept.
const PNG_KEEP: &[&[u8; 4]] = &[
    b"tRNS", b"cHRM", b"gAMA", b"iCCP", b"sBIT", b"sRGB", b"cICP", b"mDCV", b"mDCv", b"cLLI", b"cLLi", b"bKGD",
    b"hIST", b"pHYs", b"sPLT", b"acTL", b"fcTL", b"fdAT",
];

fn png_keeps(kind: [u8; 4]) -> bool {
    kind[0].is_ascii_uppercase() || PNG_KEEP.iter().any(|k| **k == kind)
}

pub(crate) fn inspect_png(data: &[u8]) -> Result<Vec<MetadataEntry>> {
    let png = Png::from_bytes(Bytes::copy_from_slice(data)).map_err(|e| Error::malformed("PNG", e))?;
    let mut out = Vec::new();
    for chunk in png.chunks() {
        let kind = chunk.kind();
        if png_keeps(kind) {
            continue;
        }
        let c = chunk.contents();
        match &kind {
            b"tEXt" => {
                let (k, v) = split_nul(c);
                out.push(MetadataEntry::new("PNG text", latin1(k), truncate(latin1(v), 200)));
            }
            b"zTXt" => {
                let (k, rest) = split_nul(c);
                let text = rest.get(1..).map(inflate).unwrap_or_default();
                out.push(MetadataEntry::new("PNG text", latin1(k), truncate(latin1(&text), 200)));
            }
            b"iTXt" => out.extend(png_itxt(c)),
            b"eXIf" => out.extend(entries_from_raw(c)),
            b"tIME" if c.len() >= 7 => {
                let y = u16::from_be_bytes([c[0], c[1]]);
                let v = format!("{y:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", c[2], c[3], c[4], c[5], c[6]);
                out.push(MetadataEntry::new("PNG", "Last modified", v));
            }
            _ => out.push(MetadataEntry::new(
                "Other",
                format!("{} chunk", String::from_utf8_lossy(&kind)),
                format!("{} bytes", c.len()),
            )),
        }
    }
    Ok(out)
}

fn png_itxt(c: &[u8]) -> Vec<MetadataEntry> {
    let (keyword, rest) = split_nul(c);
    let (Some(&compressed), Some(_method)) = (rest.first(), rest.get(1)) else { return vec![] };
    let (_lang, rest) = split_nul(rest.get(2..).unwrap_or_default());
    let (_translated, text) = split_nul(rest);
    let text = if compressed == 1 { inflate(text) } else { text.to_vec() };
    if keyword == b"XML:com.adobe.xmp" {
        xmp_entries(&text)
    } else {
        vec![MetadataEntry::new(
            "PNG text",
            latin1(keyword),
            truncate(String::from_utf8_lossy(&text).into_owned(), 200),
        )]
    }
}

pub(crate) fn scrub_png(data: Vec<u8>) -> Result<Vec<u8>> {
    let mut png = Png::from_bytes(Bytes::from(data)).map_err(|e| Error::malformed("PNG", e))?;
    png.chunks_mut().retain(|c: &PngChunk| png_keeps(c.kind()));
    Ok(png.encoder().bytes().to_vec())
}

// ---------------------------------------------------------------- WebP

pub(crate) fn inspect_webp(data: &[u8]) -> Result<Vec<MetadataEntry>> {
    let webp = WebP::from_bytes(Bytes::copy_from_slice(data)).map_err(|e| Error::malformed("WebP", e))?;
    let mut out = Vec::new();
    if let Some(raw) = webp.exif() {
        out.extend(entries_from_raw(&raw));
    }
    for chunk in webp.chunks_by_id(CHUNK_XMP) {
        if let Some(d) = chunk.content().data() {
            out.extend(xmp_entries(d));
        }
    }
    Ok(out)
}

pub(crate) fn scrub_webp(data: Vec<u8>) -> Result<Vec<u8>> {
    let mut webp = WebP::from_bytes(Bytes::from(data)).map_err(|e| Error::malformed("WebP", e))?;
    let orient = webp.exif().and_then(|raw| orientation(&raw));
    webp.remove_chunks_by_id(CHUNK_XMP);
    webp.remove_chunks_by_id(CHUNK_EXIF);
    // set_exif also recomputes the VP8X feature flags for the removed chunks.
    webp.set_exif(orient.map(|o| Bytes::from(orientation_only(o))));
    Ok(webp.encoder().bytes().to_vec())
}

// ---------------------------------------------------------------- helpers

fn split_nul(b: &[u8]) -> (&[u8], &[u8]) {
    match b.iter().position(|&x| x == 0) {
        Some(i) => (&b[..i], &b[i + 1..]),
        None => (b, &[]),
    }
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn inflate(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = flate2::read::ZlibDecoder::new(b).take(1 << 20).read_to_end(&mut out);
    out
}
