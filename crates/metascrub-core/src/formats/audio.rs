//! Audio tags (ID3v1/v2, APE, Vorbis comments, MP4 ilst, RIFF INFO, AIFF
//! text chunks) via lofty. Embedded cover art is removed along with the tags.

use std::io::Seek;
use std::path::Path;

use lofty::config::WriteOptions;
use lofty::prelude::*;
use lofty::tag::{ItemValue, TagType};

use super::truncate;
use crate::{Error, MetadataEntry, Result};

/// Read tags, detecting the format from content: `lofty::read_from_path`
/// trusts the extension, which is wrong for staged `*.tmp` files and for
/// misnamed files.
fn read(path: &Path) -> Result<lofty::file::TaggedFile> {
    let probe = lofty::probe::Probe::open(path).map_err(|e| Error::malformed_chain("audio", &e))?.guess_file_type()?;
    probe.read().map_err(|e| Error::malformed_chain("audio", &e))
}

pub(crate) fn inspect(path: &Path) -> Result<Vec<MetadataEntry>> {
    let file = read(path)?;
    let mut out = Vec::new();
    for tag in file.tags() {
        let group = tag_label(tag.tag_type());
        for item in tag.items() {
            let value = match item.value() {
                ItemValue::Text(t) | ItemValue::Locator(t) => truncate(t.clone(), 200),
                ItemValue::Binary(b) => format!("{} bytes", b.len()),
            };
            let key = format!("{:?}", item.key());
            out.push(MetadataEntry::new(group, key, value));
        }
        if tag.picture_count() > 0 {
            out.push(MetadataEntry::new(group, "Embedded pictures", tag.picture_count().to_string()));
        }
        if tag.is_empty() && tag.picture_count() == 0 {
            out.push(MetadataEntry::new(group, "Tag block", "present (empty)"));
        }
    }
    Ok(out)
}

pub(crate) fn scrub(src: &Path, dst: &Path) -> Result<()> {
    let file = read(src)?;
    let tag_types: Vec<TagType> = file.tags().iter().map(|t| t.tag_type()).collect();
    std::fs::copy(src, dst)?;
    // Pass an open handle rather than the path: lofty guesses the format from
    // a path's extension, and the staging file is named *.tmp.
    let mut out = std::fs::OpenOptions::new().read(true).write(true).open(dst)?;
    for tag_type in tag_types {
        out.rewind()?;
        tag_type.remove_from(&mut out, WriteOptions::default()).map_err(|e| Error::malformed_chain("audio", &e))?;
    }
    Ok(())
}

fn tag_label(t: TagType) -> &'static str {
    match t {
        TagType::Ape => "APE tag",
        TagType::Id3v1 => "ID3v1",
        TagType::Id3v2 => "ID3v2",
        TagType::Mp4Ilst => "MP4 tags",
        TagType::VorbisComments => "Vorbis comments",
        TagType::RiffInfo => "RIFF INFO",
        TagType::AiffText => "AIFF text",
        _ => "Tags",
    }
}
