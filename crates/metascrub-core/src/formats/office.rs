//! Office Open XML (.docx/.xlsx/.pptx) and OpenDocument (.odt/.ods/.odp).
//!
//! Both are ZIP packages. The property parts are replaced with empty but
//! valid versions (deleting them outright would leave dangling references
//! that make Office report the file as damaged), and the package is rebuilt
//! with neutral timestamps so ZIP entry dates don't reveal when it was edited.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use super::xml::leaf_values;
use crate::{Error, MetadataEntry, Result};

const CORE: &str = "docProps/core.xml";
const APP: &str = "docProps/app.xml";
const CUSTOM: &str = "docProps/custom.xml";
/// Written by Apple's TextEdit/Pages exporters.
const APPLE_META: &str = "docProps/meta.xml";
const ODF_META: &str = "meta.xml";
const XLSX_WORKBOOK: &str = "xl/workbook.xml";

const EMPTY_CORE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"></cp:coreProperties>"#;
const EMPTY_APP: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"></Properties>"#;
const EMPTY_APPLE_META: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<meta xmlns="http://schemas.apple.com/cocoa/2006/metadata"></meta>"#;
const EMPTY_CUSTOM: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"></Properties>"#;

fn open(path: &Path) -> Result<ZipArchive<File>> {
    ZipArchive::new(File::open(path)?).map_err(|e| Error::malformed("ZIP", e))
}

fn read_entry(archive: &mut ZipArchive<File>, name: &str) -> Option<Vec<u8>> {
    let mut f = archive.by_name(name).ok()?;
    let mut buf = Vec::new();
    f.by_ref().take(16 << 20).read_to_end(&mut buf).ok()?;
    Some(buf)
}

// ---------------------------------------------------------------- inspect

pub(crate) fn inspect_ooxml(path: &Path) -> Result<Vec<MetadataEntry>> {
    let mut archive = open(path)?;
    let mut out = Vec::new();
    for (part, group) in
        [(CORE, "Document"), (APP, "Application"), (CUSTOM, "Custom properties"), (APPLE_META, "Application")]
    {
        if let Some(xml) = read_entry(&mut archive, part) {
            out.extend(leaf_values(group, &xml, false));
        }
    }
    if let Some(xml) = read_entry(&mut archive, XLSX_WORKBOOK) {
        if let Some(path) = excel_abs_path(&String::from_utf8_lossy(&xml)) {
            out.push(MetadataEntry::new("Application", "Saved from folder", path));
        }
    }
    Ok(out)
}

pub(crate) fn inspect_odf(path: &Path) -> Result<Vec<MetadataEntry>> {
    let mut archive = open(path)?;
    let xml = read_entry(&mut archive, ODF_META).unwrap_or_default();
    Ok(leaf_values("Document", &xml, false))
}

/// Excel stores the folder a workbook was last saved in (`x15ac:absPath`),
/// which usually includes the user's account name.
fn excel_abs_path(xml: &str) -> Option<String> {
    let start = xml.find("<x15ac:absPath")?;
    let rest = &xml[start..];
    let url = rest.find("url=\"")? + 5;
    let end = rest[url..].find('"')?;
    Some(rest[url..url + end].to_string())
}

/// Remove the `mc:AlternateContent` block wrapping `x15ac:absPath`.
fn strip_excel_abs_path(xml: &str) -> String {
    let Some(tag) = xml.find("<x15ac:absPath") else { return xml.to_string() };
    let start = xml[..tag].rfind("<mc:AlternateContent").unwrap_or(tag);
    let end = match xml[tag..].find("</mc:AlternateContent>") {
        Some(i) if start != tag => tag + i + "</mc:AlternateContent>".len(),
        _ => tag + xml[tag..].find("/>").map(|i| i + 2).unwrap_or(0),
    };
    if end <= tag {
        return xml.to_string();
    }
    format!("{}{}", &xml[..start], &xml[end..])
}

// ---------------------------------------------------------------- scrub

pub(crate) fn scrub_ooxml(src: &Path, dst: &Path) -> Result<()> {
    rebuild(src, dst, |name, data| match name {
        CORE => Some(EMPTY_CORE.as_bytes().to_vec()),
        APP => Some(EMPTY_APP.as_bytes().to_vec()),
        CUSTOM => Some(EMPTY_CUSTOM.as_bytes().to_vec()),
        APPLE_META => Some(EMPTY_APPLE_META.as_bytes().to_vec()),
        XLSX_WORKBOOK => Some(strip_excel_abs_path(&String::from_utf8_lossy(data)).into_bytes()),
        _ => None,
    })
}

pub(crate) fn scrub_odf(src: &Path, dst: &Path) -> Result<()> {
    rebuild(src, dst, |name, data| {
        (name == ODF_META).then(|| {
            let version = odf_version(data).unwrap_or_else(|| "1.2".into());
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-meta xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="{version}"><office:meta/></office:document-meta>"#
            )
            .into_bytes()
        })
    })
}

fn odf_version(meta: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(meta);
    let i = s.find("office:version=\"")? + 16;
    let end = s[i..].find('"')?;
    let v = &s[i..i + end];
    v.chars().all(|c| c.is_ascii_digit() || c == '.').then(|| v.to_string())
}

/// Copy every entry of `src` into a fresh ZIP at `dst`, in the same order and
/// with the same compression, replacing entries for which `replace` returns
/// new contents. Timestamps, extra fields and comments are not carried over.
fn rebuild(src: &Path, dst: &Path, replace: impl Fn(&str, &[u8]) -> Option<Vec<u8>>) -> Result<()> {
    let mut archive = open(src)?;
    let mut writer = ZipWriter::new(File::create(dst)?);
    let zerr = |e: zip::result::ZipError| Error::malformed("ZIP", e);

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(zerr)?;
        let name = entry.name().map_err(zerr)?.into_owned();
        let method = match entry.compression() {
            CompressionMethod::Stored => CompressionMethod::Stored,
            _ => CompressionMethod::Deflated,
        };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(DateTime::default())
            .unix_permissions(0o644)
            .large_file(entry.size() >= u32::MAX as u64);

        if entry.is_dir() {
            writer.add_directory(name, options).map_err(zerr)?;
            continue;
        }
        let mut data = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut data)?;
        let data = replace(&name, &data).unwrap_or(data);
        writer.start_file(name, options).map_err(zerr)?;
        writer.write_all(&data)?;
    }
    writer.finish().map_err(zerr)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_excel_abs_path() {
        let xml = r#"<workbook><fileVersion/><mc:AlternateContent xmlns:mc="m"><mc:Choice Requires="x15"><x15ac:absPath url="C:\Users\jane\Documents\" xmlns:x15ac="x"/></mc:Choice></mc:AlternateContent><bookViews/></workbook>"#;
        assert_eq!(excel_abs_path(xml).as_deref(), Some(r"C:\Users\jane\Documents\"));
        let clean = strip_excel_abs_path(xml);
        assert_eq!(clean, "<workbook><fileVersion/><bookViews/></workbook>");
        assert!(excel_abs_path(&clean).is_none());
    }
}
