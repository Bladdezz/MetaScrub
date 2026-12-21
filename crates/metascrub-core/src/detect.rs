use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// File formats MetaScrub understands. Detection is by content, not by extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Jpeg,
    Png,
    Webp,
    /// HEIC/HEIF/AVIF still images (inspect only).
    Heif,
    /// TIFF and TIFF-based camera RAW files (inspect only).
    Tiff,
    Pdf,
    /// Microsoft Office Open XML: .docx, .xlsx, .pptx and friends.
    Ooxml,
    /// OpenDocument: .odt, .ods, .odp and friends.
    OpenDocument,
    /// MP3, FLAC, Ogg/Opus, M4A/AAC, WAV, AIFF, APE, WavPack, ...
    Audio,
}

impl FileKind {
    pub fn label(self) -> &'static str {
        match self {
            FileKind::Jpeg => "JPEG",
            FileKind::Png => "PNG",
            FileKind::Webp => "WebP",
            FileKind::Heif => "HEIF",
            FileKind::Tiff => "TIFF",
            FileKind::Pdf => "PDF",
            FileKind::Ooxml => "Office document",
            FileKind::OpenDocument => "OpenDocument",
            FileKind::Audio => "Audio",
        }
    }

    pub fn can_scrub(self) -> bool {
        !matches!(self, FileKind::Heif | FileKind::Tiff)
    }
}

/// Work out the format of a file from its first bytes.
pub fn detect(path: &Path) -> Result<FileKind> {
    let mut head = [0u8; 1024];
    let mut file = File::open(path)?;
    let n = read_up_to(&mut file, &mut head)?;
    let head = &head[..n];

    let kind = match head {
        [0xFF, 0xD8, 0xFF, ..] => FileKind::Jpeg,
        [0x89, b'P', b'N', b'G', ..] => FileKind::Png,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => FileKind::Webp,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..] => FileKind::Audio,
        [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', _, ..] => FileKind::Audio,
        [b'I', b'I', 0x2A, 0x00, ..] | [b'M', b'M', 0x00, 0x2A, ..] => FileKind::Tiff,
        [b'P', b'K', 0x03, 0x04, ..] => detect_zip(path)?,
        [b'I', b'D', b'3', ..] | [b'f', b'L', b'a', b'C', ..] | [b'O', b'g', b'g', b'S', ..] => FileKind::Audio,
        [b'M', b'A', b'C', b' ', ..] | [b'w', b'v', b'p', b'k', ..] | [b'M', b'P', b'C', b'K', ..] => FileKind::Audio,
        [0xFF, b, ..] if b & 0xE0 == 0xE0 => FileKind::Audio, // MPEG audio / ADTS frame sync
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] => detect_ftyp(brand)?,
        _ if contains(head, b"%PDF-") => FileKind::Pdf,
        _ => return Err(Error::Unsupported(describe(path))),
    };
    Ok(kind)
}

fn detect_ftyp(brand: &[u8]) -> Result<FileKind> {
    match brand.get(..4) {
        Some(b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1" | b"avif" | b"avis") => {
            Ok(FileKind::Heif)
        }
        Some(b"M4A " | b"M4B " | b"M4P " | b"F4A " | b"F4B ") => Ok(FileKind::Audio),
        _ => Err(Error::Unsupported("video files are not supported yet".into())),
    }
}

fn detect_zip(path: &Path) -> Result<FileKind> {
    let archive = zip::ZipArchive::new(File::open(path)?).map_err(|e| Error::malformed("ZIP", e))?;
    if archive.index_for_name("[Content_Types].xml").is_some() {
        Ok(FileKind::Ooxml)
    } else if archive.index_for_name("mimetype").is_some() && archive.index_for_name("meta.xml").is_some() {
        Ok(FileKind::OpenDocument)
    } else {
        Err(Error::Unsupported("ZIP archive that is not an Office or OpenDocument file".into()))
    }
}

fn describe(path: &Path) -> String {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!(".{ext}"),
        None => "unrecognized format".into(),
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn read_up_to(reader: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}
