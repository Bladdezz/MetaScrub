//! PDF: the document information dictionary, XMP metadata streams (document
//! and per-object), application private data and the file identifier.

use lopdf::{Dictionary, Document, Object};

use super::truncate;
use super::xml::xmp_entries;
use crate::{Error, MetadataEntry, Result};

fn load(data: &[u8]) -> Result<Document> {
    let doc = Document::load_mem(data).map_err(|e| Error::malformed("PDF", e))?;
    if doc.is_encrypted() {
        return Err(Error::Unsupported("encrypted PDFs cannot be scrubbed".into()));
    }
    Ok(doc)
}

pub(crate) fn inspect(data: &[u8]) -> Result<Vec<MetadataEntry>> {
    let doc = load(data)?;
    let mut out = Vec::new();

    if let Some(info) = info_dict(&doc) {
        for (k, v) in info.iter() {
            let value = lopdf::decode_text_string(resolve(&doc, v)).unwrap_or_else(|_| format!("{v:?}"));
            out.push(MetadataEntry::new("PDF Info", String::from_utf8_lossy(k).into_owned(), truncate(value, 200)));
        }
    }

    let catalog_xmp = doc.catalog().ok().and_then(|c| c.get(b"Metadata").ok()).and_then(|o| o.as_reference().ok());
    if let Some(id) = catalog_xmp {
        if let Ok(stream) = doc.get_object(id).and_then(Object::as_stream) {
            let content = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
            out.extend(xmp_entries(&content));
        }
    }

    let nested = doc
        .objects
        .iter()
        .filter(|(id, _)| Some(**id) != catalog_xmp)
        .filter_map(|(_, o)| dict_of(o))
        .filter(|d| d.has(b"Metadata") && !is_catalog(d))
        .count();
    if nested > 0 {
        out.push(MetadataEntry::new("XMP", "Embedded XMP (pages, images, fonts)", format!("{nested} object(s)")));
    }

    let piece_info = doc.objects.values().filter_map(dict_of).filter(|d| d.has(b"PieceInfo")).count();
    if piece_info > 0 {
        out.push(MetadataEntry::new("PDF", "Application private data (PieceInfo)", format!("{piece_info} object(s)")));
    }

    if doc.trailer.has(b"ID") {
        out.push(MetadataEntry::new("PDF", "File identifier", "Links this file to other versions of it"));
    }
    Ok(out)
}

pub(crate) fn scrub(data: &[u8]) -> Result<Vec<u8>> {
    let mut doc = load(data)?;

    doc.trailer.remove(b"Info");
    doc.trailer.remove(b"ID");
    for obj in doc.objects.values_mut() {
        if let Some(d) = dict_of_mut(obj) {
            d.remove(b"Metadata");
            d.remove(b"PieceInfo");
            d.remove(b"LastModified");
        }
    }
    // Drop now-unreferenced objects: the old Info dictionary, XMP streams,
    // and anything left over from earlier incremental saves.
    doc.prune_objects();

    let mut out = Vec::with_capacity(data.len());
    doc.save_to(&mut out).map_err(|e| Error::malformed("PDF", e))?;
    Ok(out)
}

fn info_dict(doc: &Document) -> Option<&Dictionary> {
    match doc.trailer.get(b"Info").ok()? {
        Object::Reference(id) => doc.get_dictionary(*id).ok(),
        Object::Dictionary(d) => Some(d),
        _ => None,
    }
}

fn resolve<'a>(doc: &'a Document, obj: &'a Object) -> &'a Object {
    match obj {
        Object::Reference(id) => doc.get_object(*id).unwrap_or(obj),
        _ => obj,
    }
}

fn is_catalog(d: &Dictionary) -> bool {
    matches!(d.get(b"Type"), Ok(Object::Name(n)) if n == b"Catalog")
}

fn dict_of(obj: &Object) -> Option<&Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn dict_of_mut(obj: &mut Object) -> Option<&mut Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&mut s.dict),
        _ => None,
    }
}
