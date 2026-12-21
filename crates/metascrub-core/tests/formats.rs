//! End-to-end tests: build a small file of each format carrying identifying
//! metadata, scrub it, and check the metadata is gone and the file still opens.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use img_parts::jpeg::{markers, Jpeg, JpegSegment};
use img_parts::png::{Png, PngChunk};
use img_parts::{Bytes, ImageEXIF};
use metascrub_core::{detect, inspect, scrub, Error, FileKind, OutputMode, ScrubOptions};

fn tmpdir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn write(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, data).unwrap();
    p
}

fn has(path: &Path, key_part: &str) -> bool {
    inspect(path).unwrap().entries.iter().any(|e| e.key.contains(key_part) || e.value.contains(key_part))
}

// ------------------------------------------------------------ fixtures

/// A big-endian TIFF/EXIF block with Make, Orientation=6 and a GPS IFD.
fn exif_block() -> Vec<u8> {
    let make = b"SpyCam\0";
    let mut b = Vec::new();
    b.extend_from_slice(b"MM\x00\x2A\x00\x00\x00\x08");
    // IFD0 at 8: 3 entries -> 2 + 3*12 + 4 = 42 bytes, data follows at 50
    let ifd0_end = 8 + 2 + 3 * 12 + 4;
    let make_off = ifd0_end as u32;
    let gps_off = make_off + make.len() as u32 + 1; // keep word aligned
    b.extend_from_slice(&3u16.to_be_bytes());
    entry(&mut b, 0x010F, 2, make.len() as u32, make_off); // Make
    entry_short(&mut b, 0x0112, 6); // Orientation
    entry(&mut b, 0x8825, 4, 1, gps_off); // GPS IFD pointer
    b.extend_from_slice(&0u32.to_be_bytes());
    b.extend_from_slice(make);
    b.push(0);
    // GPS IFD: GPSLatitudeRef = "N"
    b.extend_from_slice(&1u16.to_be_bytes());
    b.extend_from_slice(&0x0001u16.to_be_bytes());
    b.extend_from_slice(&2u16.to_be_bytes());
    b.extend_from_slice(&2u32.to_be_bytes());
    b.extend_from_slice(b"N\0\0\0");
    b.extend_from_slice(&0u32.to_be_bytes());
    b
}

fn entry(b: &mut Vec<u8>, tag: u16, typ: u16, count: u32, value: u32) {
    b.extend_from_slice(&tag.to_be_bytes());
    b.extend_from_slice(&typ.to_be_bytes());
    b.extend_from_slice(&count.to_be_bytes());
    b.extend_from_slice(&value.to_be_bytes());
}

fn entry_short(b: &mut Vec<u8>, tag: u16, value: u16) {
    b.extend_from_slice(&tag.to_be_bytes());
    b.extend_from_slice(&3u16.to_be_bytes());
    b.extend_from_slice(&1u32.to_be_bytes());
    b.extend_from_slice(&value.to_be_bytes());
    b.extend_from_slice(&[0, 0]);
}

fn encode(format: image::ImageFormat) -> Vec<u8> {
    let img = image::RgbImage::from_fn(16, 16, |x, y| image::Rgb([x as u8 * 16, y as u8 * 16, 128]));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

fn jpeg_with_metadata() -> Vec<u8> {
    let mut jpeg = Jpeg::from_bytes(encode(image::ImageFormat::Jpeg).into()).unwrap();
    jpeg.set_exif(Some(exif_block().into()));
    let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description xmp:CreatorTool=\"SecretEditor\"/></rdf:RDF></x:xmpmeta>";
    let segs = jpeg.segments_mut();
    segs.insert(1, JpegSegment::new_with_contents(markers::APP1, Bytes::from_static(xmp)));
    segs.insert(1, JpegSegment::new_with_contents(markers::COM, Bytes::from_static(b"shot at grandma's house")));
    let mut bytes = jpeg.encoder().bytes().to_vec();
    // a trailing "secondary image" like an MPF depth map, with its own EXIF
    bytes.extend_from_slice(b"\xFF\xD8\xFF\xE1\x00\x10Exif\0\0SpyCam2\0\xFF\xD9");
    bytes
}

fn png_with_metadata() -> Vec<u8> {
    let mut png = Png::from_bytes(encode(image::ImageFormat::Png).into()).unwrap();
    let iend = png.chunks().len() - 1;
    let chunks = png.chunks_mut();
    chunks.insert(iend, PngChunk::new(*b"tEXt", Bytes::from_static(b"Author\0Jane Doe")));
    chunks.insert(iend, PngChunk::new(*b"tIME", Bytes::from_static(&[0x07, 0xE9, 1, 2, 3, 4, 5])));
    chunks.insert(iend, PngChunk::new(*b"eXIf", exif_block().into()));
    png.encoder().bytes().to_vec()
}

fn webp_with_metadata() -> Vec<u8> {
    let mut webp = img_parts::webp::WebP::from_bytes(encode(image::ImageFormat::WebP).into()).unwrap();
    webp.set_exif(Some(exif_block().into()));
    let xmp = img_parts::riff::RiffChunk::new(
        *b"XMP ",
        img_parts::riff::RiffContent::Data(Bytes::from_static(b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"r\"><rdf:Description xmp:CreatorTool=\"SecretEditor\"/></rdf:RDF></x:xmpmeta>")),
    );
    webp.chunks_mut().push(xmp);
    webp.encoder().bytes().to_vec()
}

fn pdf_with_metadata() -> Vec<u8> {
    use lopdf::{dictionary, Document, Object, Stream};
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let content = doc.add_object(Stream::new(dictionary! {}, b"BT ET".to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
        "PieceInfo" => dictionary! { "Illustrator" => dictionary! { "Private" => "x" } },
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }),
    );
    let xmp = doc.add_object(Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"r\"><rdf:Description><dc:creator>Jane Doe</dc:creator></rdf:Description></rdf:RDF></x:xmpmeta>".to_vec(),
    ));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id, "Metadata" => xmp });
    let info = doc.add_object(dictionary! {
        "Author" => Object::string_literal("Jane Doe"),
        "Producer" => Object::string_literal("SecretPDF 1.0"),
    });
    doc.trailer.set("Root", catalog);
    doc.trailer.set("Info", info);
    doc.trailer.set("ID", vec![Object::string_literal("abc"), Object::string_literal("abc")]);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn zip_of(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data, stored) in entries {
        let method = if *stored { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated };
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(zip::DateTime::from_date_and_time(2024, 5, 6, 7, 8, 9).unwrap());
        w.start_file(*name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn zip_entry(path: &Path, name: &str) -> Option<String> {
    let mut a = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut f = a.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    Some(s)
}

const DOCUMENT_XML: &[u8] = b"<w:document><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>";

fn docx_with_metadata() -> Vec<u8> {
    zip_of(&[
        ("[Content_Types].xml", b"<Types/>", false),
        ("_rels/.rels", b"<Relationships/>", false),
        ("docProps/core.xml", b"<cp:coreProperties xmlns:cp=\"c\" xmlns:dc=\"d\"><dc:creator>Jane Doe</dc:creator><cp:lastModifiedBy>jdoe</cp:lastModifiedBy></cp:coreProperties>", false),
        ("docProps/app.xml", b"<Properties><Company>Acme Corp</Company><Application>Microsoft Office Word</Application></Properties>", false),
        ("word/document.xml", DOCUMENT_XML, false),
    ])
}

fn odt_with_metadata() -> Vec<u8> {
    zip_of(&[
        ("mimetype", b"application/vnd.oasis.opendocument.text", true),
        ("meta.xml", b"<office:document-meta xmlns:office=\"o\" office:version=\"1.3\"><office:meta><meta:initial-creator>Jane Doe</meta:initial-creator><meta:user-defined meta:name=\"Client\">Acme</meta:user-defined></office:meta></office:document-meta>", false),
        ("content.xml", b"<office:document-content/>", false),
        ("META-INF/manifest.xml", b"<manifest/>", false),
    ])
}

fn wav_with_metadata() -> Vec<u8> {
    let samples = [0u8; 400];
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes()); // PCM
    fmt.extend_from_slice(&1u16.to_le_bytes()); // mono
    fmt.extend_from_slice(&8000u32.to_le_bytes());
    fmt.extend_from_slice(&16000u32.to_le_bytes());
    fmt.extend_from_slice(&2u16.to_le_bytes());
    fmt.extend_from_slice(&16u16.to_le_bytes());
    let mut info = b"INFO".to_vec();
    for (id, text) in [(b"IART", &b"Jane Doe\0"[..]), (b"ICMT", &b"recorded at home\0\0"[..])] {
        info.extend_from_slice(id);
        info.extend_from_slice(&(text.len() as u32).to_le_bytes());
        info.extend_from_slice(text);
    }
    let mut body = b"WAVE".to_vec();
    for (id, data) in [(b"fmt ", &fmt[..]), (b"data", &samples[..]), (b"LIST", &info[..])] {
        body.extend_from_slice(id);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
    }
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(body.len() as u32).to_le_bytes());
    wav.extend_from_slice(&body);
    wav
}

fn mp3_with_metadata() -> Vec<u8> {
    let title = b"\x03Secret Recording"; // UTF-8 text encoding byte + text
    let mut frame = b"TIT2".to_vec();
    frame.extend_from_slice(&(title.len() as u32).to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(title);
    let mut mp3 = b"ID3\x03\x00\x00".to_vec();
    let size = frame.len() as u32; // syncsafe; small enough to fit in 7 bits per byte
    mp3.extend_from_slice(&[0, 0, (size >> 7) as u8 & 0x7F, size as u8 & 0x7F]);
    mp3.extend_from_slice(&frame);
    // MPEG-1 Layer III, 128 kbps, 44.1 kHz: 417-byte frames
    for _ in 0..20 {
        mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        mp3.extend_from_slice(&[0u8; 413]);
    }
    mp3
}

// ------------------------------------------------------------ tests

#[test]
fn jpeg_is_scrubbed_but_keeps_orientation() {
    let dir = tmpdir();
    let src = write(dir.path(), "photo.jpg", &jpeg_with_metadata());
    assert_eq!(detect(&src).unwrap(), FileKind::Jpeg);
    let report = inspect(&src).unwrap();
    assert!(report.entries.iter().any(|e| e.group == "GPS" && e.sensitive));
    assert!(has(&src, "SpyCam") && has(&src, "SecretEditor") && has(&src, "grandma"));

    let out = scrub(&src, &ScrubOptions::default()).unwrap();
    assert_eq!(out.output, dir.path().join("photo.clean.jpg"));
    let remaining = inspect(&out.output).unwrap().entries;
    assert_eq!(remaining.len(), 1, "{remaining:?}");
    assert_eq!(remaining[0].key, "Orientation");

    let bytes = std::fs::read(&out.output).unwrap();
    assert!(!bytes.windows(6).any(|w| w == b"SpyCam"), "trailing image or EXIF survived");
    assert!(bytes.ends_with(&[0xFF, 0xD9]));
    image::load_from_memory(&bytes).expect("scrubbed JPEG decodes");
    // the original is untouched
    assert!(has(&src, "SpyCam"));
}

#[test]
fn png_is_scrubbed() {
    let dir = tmpdir();
    let src = write(dir.path(), "image.png", &png_with_metadata());
    assert!(has(&src, "Jane Doe") && has(&src, "Last modified") && has(&src, "SpyCam"));
    let out = scrub(&src, &ScrubOptions::default()).unwrap();
    assert!(out.remaining.is_empty(), "{:?}", out.remaining);
    assert_eq!(out.removed, inspect(&src).unwrap().entries.len());
    image::load_from_memory(&std::fs::read(&out.output).unwrap()).expect("scrubbed PNG decodes");
}

#[test]
fn webp_is_scrubbed_but_keeps_orientation() {
    let dir = tmpdir();
    let src = write(dir.path(), "image.webp", &webp_with_metadata());
    assert_eq!(detect(&src).unwrap(), FileKind::Webp);
    assert!(has(&src, "SpyCam") && has(&src, "SecretEditor"));
    let out = scrub(&src, &ScrubOptions::default()).unwrap();
    let keys: Vec<_> = out.remaining.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(keys, ["Orientation"]);
    image::load_from_memory(&std::fs::read(&out.output).unwrap()).expect("scrubbed WebP decodes");
}

#[test]
fn pdf_is_scrubbed() {
    let dir = tmpdir();
    let src = write(dir.path(), "doc.pdf", &pdf_with_metadata());
    assert!(has(&src, "Jane Doe") && has(&src, "SecretPDF") && has(&src, "PieceInfo") && has(&src, "File identifier"));
    let out = scrub(&src, &ScrubOptions::default()).unwrap();
    assert!(out.remaining.is_empty(), "{:?}", out.remaining);
    let bytes = std::fs::read(&out.output).unwrap();
    assert!(!bytes.windows(8).any(|w| w == b"Jane Doe"));
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(doc.get_pages().len(), 1);
}

#[test]
fn docx_is_scrubbed_and_stays_valid() {
    let dir = tmpdir();
    let src = write(dir.path(), "report.docx", &docx_with_metadata());
    assert_eq!(detect(&src).unwrap(), FileKind::Ooxml);
    assert!(has(&src, "Jane Doe") && has(&src, "Acme Corp"));
    let out = scrub(&src, &ScrubOptions::default()).unwrap();
    assert!(out.remaining.is_empty(), "{:?}", out.remaining);
    // property parts still exist (so references stay valid) but are empty
    assert!(zip_entry(&out.output, "docProps/core.xml").unwrap().contains("<cp:coreProperties"));
    assert!(!zip_entry(&out.output, "docProps/app.xml").unwrap().contains("Acme"));
    assert_eq!(zip_entry(&out.output, "word/document.xml").unwrap().as_bytes(), DOCUMENT_XML);
    // ZIP timestamps are neutralised
    let mut a = zip::ZipArchive::new(std::fs::File::open(&out.output).unwrap()).unwrap();
    let f = a.by_index(0).unwrap();
    assert_eq!(f.last_modified().unwrap().year(), 1980);
}

#[test]
fn odt_is_scrubbed_and_mimetype_stays_first_and_stored() {
    let dir = tmpdir();
    let src = write(dir.path(), "letter.odt", &odt_with_metadata());
    assert_eq!(detect(&src).unwrap(), FileKind::OpenDocument);
    let report = inspect(&src).unwrap();
    assert!(report.entries.iter().any(|e| e.key == "Client" && e.value == "Acme"));
    let out = scrub(&src, &ScrubOptions::default()).unwrap();
    assert!(out.remaining.is_empty(), "{:?}", out.remaining);
    let meta = zip_entry(&out.output, "meta.xml").unwrap();
    assert!(meta.contains("office:version=\"1.3\"") && !meta.contains("Jane"));
    let mut a = zip::ZipArchive::new(std::fs::File::open(&out.output).unwrap()).unwrap();
    let first = a.by_index(0).unwrap();
    assert_eq!(first.name().unwrap(), "mimetype");
    assert_eq!(first.compression(), zip::CompressionMethod::Stored);
}

#[test]
fn wav_is_scrubbed() {
    let dir = tmpdir();
    let src = write(dir.path(), "memo.wav", &wav_with_metadata());
    assert_eq!(detect(&src).unwrap(), FileKind::Audio);
    assert!(has(&src, "Jane Doe"));
    let out = scrub(&src, &ScrubOptions::default()).unwrap();
    assert!(out.remaining.is_empty(), "{:?}", out.remaining);
    assert!(!std::fs::read(&out.output).unwrap().windows(8).any(|w| w == b"Jane Doe"));
}

#[test]
fn mp3_is_scrubbed() {
    let dir = tmpdir();
    let src = write(dir.path(), "song.mp3", &mp3_with_metadata());
    assert_eq!(detect(&src).unwrap(), FileKind::Audio);
    assert!(has(&src, "Secret Recording"));
    let out = scrub(&src, &ScrubOptions::default()).unwrap();
    assert!(out.remaining.is_empty(), "{:?}", out.remaining);
}

#[test]
fn output_modes() {
    let dir = tmpdir();
    let src = write(dir.path(), "a.png", &png_with_metadata());

    // copies never overwrite: second run gets a numbered name
    let first = scrub(&src, &ScrubOptions::default()).unwrap().output;
    let second = scrub(&src, &ScrubOptions::default()).unwrap().output;
    assert_eq!(first, dir.path().join("a.clean.png"));
    assert_eq!(second, dir.path().join("a.clean-2.png"));

    let outdir = dir.path().join("out");
    let opts = ScrubOptions { output: OutputMode::Directory { path: outdir.clone() } };
    assert_eq!(scrub(&src, &opts).unwrap().output, outdir.join("a.png"));

    let opts = ScrubOptions { output: OutputMode::InPlace };
    assert_eq!(scrub(&src, &opts).unwrap().output, src);
    assert!(inspect(&src).unwrap().entries.is_empty());

    // no stray temp files left behind
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".metascrub-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn unsupported_and_broken_files_error_cleanly() {
    let dir = tmpdir();
    let txt = write(dir.path(), "notes.txt", b"just some text");
    assert!(matches!(detect(&txt), Err(Error::Unsupported(_))));
    assert!(scrub(&txt, &ScrubOptions::default()).is_err());

    let broken = write(dir.path(), "broken.jpg", b"\xFF\xD8\xFF\xE0garbage");
    assert!(scrub(&broken, &ScrubOptions::default()).is_err());
    assert!(!dir.path().join("broken.clean.jpg").exists());
}

#[test]
fn expand_paths_walks_directories() {
    let dir = tmpdir();
    std::fs::create_dir_all(dir.path().join("sub")).unwrap();
    let a = write(dir.path(), "a.jpg", b"x");
    let b = write(&dir.path().join("sub"), "b.jpg", b"x");
    write(dir.path(), ".hidden.jpg", b"x");
    let got = metascrub_core::expand_paths(&[dir.path().to_path_buf(), a.clone()]);
    assert_eq!(got, vec![a, b]);
}
