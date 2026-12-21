//! Per-format inspection and scrubbing.
//!
//! Every scrubber reads `src` and writes a clean file to `dst` (a staged
//! temporary file); it never modifies `src`.

mod audio;
mod exif_block;
mod image;
mod office;
mod pdf;
mod xml;

use std::path::Path;

use crate::{FileKind, MetadataEntry, Result};

pub(crate) fn inspect(kind: FileKind, path: &Path) -> Result<Vec<MetadataEntry>> {
    match kind {
        FileKind::Jpeg => image::inspect_jpeg(&std::fs::read(path)?),
        FileKind::Png => image::inspect_png(&std::fs::read(path)?),
        FileKind::Webp => image::inspect_webp(&std::fs::read(path)?),
        FileKind::Heif | FileKind::Tiff => exif_block::inspect_container(path),
        FileKind::Pdf => pdf::inspect(&std::fs::read(path)?),
        FileKind::Ooxml => office::inspect_ooxml(path),
        FileKind::OpenDocument => office::inspect_odf(path),
        FileKind::Audio => audio::inspect(path),
    }
}

pub(crate) fn scrub(kind: FileKind, src: &Path, dst: &Path) -> Result<()> {
    match kind {
        FileKind::Jpeg => std::fs::write(dst, image::scrub_jpeg(std::fs::read(src)?)?)?,
        FileKind::Png => std::fs::write(dst, image::scrub_png(std::fs::read(src)?)?)?,
        FileKind::Webp => std::fs::write(dst, image::scrub_webp(std::fs::read(src)?)?)?,
        FileKind::Pdf => std::fs::write(dst, pdf::scrub(&std::fs::read(src)?)?)?,
        FileKind::Ooxml => office::scrub_ooxml(src, dst)?,
        FileKind::OpenDocument => office::scrub_odf(src, dst)?,
        FileKind::Audio => audio::scrub(src, dst)?,
        FileKind::Heif | FileKind::Tiff => unreachable!("checked by FileKind::can_scrub"),
    }
    Ok(())
}

/// Keep long values (maker notes, embedded blobs) readable in a list.
pub(crate) fn truncate(mut s: String, max: usize) -> String {
    if s.chars().count() > max {
        s = s.chars().take(max).collect::<String>() + "…";
    }
    s
}
