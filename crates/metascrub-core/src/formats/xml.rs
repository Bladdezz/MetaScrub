//! Small XML helpers for listing metadata in XMP packets and document
//! property files.

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use super::truncate;
use crate::MetadataEntry;

/// List the text values in an XML document, keyed by element name.
///
/// Attributes are listed too when `include_attributes` is set (XMP often
/// stores values as attributes of `rdf:Description`). Namespace declarations
/// and RDF plumbing are skipped. If an element has a `meta:name` attribute
/// (OpenDocument user-defined fields) that name is used as the key.
pub(crate) fn leaf_values(group: &str, xml: &[u8], include_attributes: bool) -> Vec<MetadataEntry> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    // Text arrives in pieces (entity references are separate events), so it
    // is collected until the next tag.
    let mut text = String::new();
    let mut buf = Vec::new();

    let flush = |stack: &[String], text: &mut String, out: &mut Vec<MetadataEntry>| {
        let value = text.trim();
        if !value.is_empty() {
            // For RDF lists (<dc:creator><rdf:Seq><rdf:li>…) use the nearest
            // non-RDF ancestor as the key.
            if let Some(key) = stack.iter().rev().find(|k| !k.starts_with("rdf:")) {
                out.push(MetadataEntry::new(group, key.clone(), truncate(value.to_string(), 200)));
            }
        }
        text.clear();
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                flush(&stack, &mut text, &mut out);
                if include_attributes {
                    push_attributes(group, &e, &mut out);
                }
                stack.push(key_for(&e));
            }
            Ok(Event::Empty(e)) => {
                flush(&stack, &mut text, &mut out);
                if include_attributes {
                    push_attributes(group, &e, &mut out);
                }
            }
            Ok(Event::End(_)) => {
                flush(&stack, &mut text, &mut out);
                stack.pop();
            }
            Ok(Event::Text(t)) => text.push_str(&t),
            Ok(Event::CData(t)) => text.push_str(&t),
            Ok(Event::GeneralRef(r)) => match r.resolve_char_ref() {
                Ok(Some(c)) => text.push(c),
                _ => text.push_str(quick_xml::escape::resolve_predefined_entity(&r).unwrap_or("")),
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn attr_value(attr: &quick_xml::events::attributes::Attribute) -> String {
    attr.normalized_value(XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default()
}

fn key_for(e: &BytesStart) -> String {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == "meta:name" {
            return attr_value(&attr);
        }
    }
    e.name().as_ref().to_string()
}

fn push_attributes(group: &str, e: &BytesStart, out: &mut Vec<MetadataEntry>) {
    if e.name().as_ref() != "rdf:Description" {
        return;
    }
    for attr in e.attributes().flatten() {
        let key = attr.key.as_ref().to_string();
        if key.starts_with("xmlns") || key.starts_with("rdf:") || key.starts_with("xml:") {
            continue;
        }
        let value = attr_value(&attr);
        if !value.trim().is_empty() {
            out.push(MetadataEntry::new(group, key, truncate(value, 200)));
        }
    }
}

/// Entries for an XMP packet; falls back to a size note when nothing parses.
pub(crate) fn xmp_entries(xmp: &[u8]) -> Vec<MetadataEntry> {
    let entries = leaf_values("XMP", xmp, true);
    if entries.is_empty() && !xmp.is_empty() {
        vec![MetadataEntry::new("XMP", "XMP packet", format!("{} bytes", xmp.len()))]
    } else {
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_xmp_attributes_and_lists() {
        let xmp =
            br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
            <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:CreatorTool="Camera App">
              <dc:creator><rdf:Seq><rdf:li>Jane &amp; Co</rdf:li></rdf:Seq></dc:creator>
            </rdf:Description></rdf:RDF></x:xmpmeta>"#;
        let e = xmp_entries(xmp);
        assert!(e.iter().any(|e| e.key == "xmp:CreatorTool" && e.value == "Camera App"));
        assert!(e.iter().any(|e| e.key == "dc:creator" && e.value == "Jane & Co"));
    }
}
