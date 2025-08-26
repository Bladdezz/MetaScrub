    // MARK: - Remove All Metadata (Force)

    static func scrubAllMetadata(url: URL, secure: Bool, ephemeral: Bool) {
        // Try to remove all extended attributes (xattrs)
        removeAllExtendedAttributes(url: url)
        // Use type-specific scrubbing as fallback
        scrub(url: url, secure: secure, ephemeral: ephemeral)
    }

    static func removeAllExtendedAttributes(url: URL) {
        let path = url.path
        let list = listxattr(path, nil, 0, 0)
        guard list > 0 else { return }
        var namebuf = [CChar](repeating: 0, count: list)
        let size = listxattr(path, &namebuf, list, 0)
        guard size > 0 else { return }
        var start = 0
        while start < size {
            let attr = String(cString: &namebuf[start])
            removexattr(path, attr, 0)
            start += attr.utf8.count + 1
        }
    }

    // Import for xattr functions
#if canImport(Darwin)
import Darwin
#endif

import ZIPFoundation
import AVFoundation

enum FileType {
    case image, pdf, office, audio, unknown
}

struct MetadataScrubber {
    static func detectFileType(url: URL) -> FileType {
        guard let type = UTType(filenameExtension: url.pathExtension) else { return .unknown }
        if type.conforms(to: .image) { return .image }
        if type.conforms(to: .pdf) { return .pdf }
        if type.conforms(to: UTType(filenameExtension: "docx")!) ||
           type.conforms(to: UTType(filenameExtension: "xlsx")!) ||
           type.conforms(to: UTType(filenameExtension: "pptx")!) {
            return .office
        }
        if type.conforms(to: .audio) { return .audio }
        return .unknown
    }

    static func previewMetadata(url: URL) -> [String: String] {
        switch detectFileType(url: url) {
        case .image:
            return previewImageMetadata(url: url)
        case .pdf:
            return previewPDFMetadata(url: url)
        case .office:
            return previewOfficeMetadata(url: url)
        case .audio:
            return previewAudioMetadata(url: url)
        default:
            return [:]
        }
    }

    static func scrub(url: URL, secure: Bool, ephemeral: Bool) {
        switch detectFileType(url: url) {
        case .image:
            scrubImage(url: url, secure: secure, ephemeral: ephemeral)
        case .pdf:
            scrubPDF(url: url, secure: secure, ephemeral: ephemeral)
        case .office:
            scrubOffice(url: url, secure: secure, ephemeral: ephemeral)
        case .audio:
            scrubAudio(url: url, secure: secure, ephemeral: ephemeral)
        default:
            break
        }
    }
    // MARK: - Office Metadata

    static func previewOfficeMetadata(url: URL) -> [String: String] {
        // Office files are ZIPs. Core metadata is in docProps/core.xml and app.xml
        guard let archive = Archive(url: url, accessMode: .read) else { return [:] }
        var metadata: [String: String] = [:]
        let files = ["docProps/core.xml", "docProps/app.xml"]
        for file in files {
            if let entry = archive[file] {
                var xmlString = ""
                _ = try? archive.extract(entry, consumer: { data in
                    if let str = String(data: data, encoding: .utf8) {
                        xmlString += str
                    }
                })
                // Simple XML parsing for tags
                let regex = try? NSRegularExpression(pattern: "<([a-zA-Z0-9:]+)>(.*?)</\\1>", options: [])
                let nsrange = NSRange(xmlString.startIndex..<xmlString.endIndex, in: xmlString)
                regex?.enumerateMatches(in: xmlString, options: [], range: nsrange) { match, _, _ in
                    if let match = match, match.numberOfRanges == 3,
                       let keyRange = Range(match.range(at: 1), in: xmlString),
                       let valueRange = Range(match.range(at: 2), in: xmlString) {
                        let key = String(xmlString[keyRange])
                        let value = String(xmlString[valueRange])
                        metadata[key] = value
                    }
                }
            }
        }
        return metadata
    }

    static func scrubOffice(url: URL, secure: Bool, ephemeral: Bool) {
        // Remove docProps/core.xml and app.xml, or replace with minimal content
        guard let archive = Archive(url: url, accessMode: .read) else { return }
        let tmpURL = url.deletingLastPathComponent().appendingPathComponent(UUID().uuidString + ".tmp")
        do {
            try FileManager.default.copyItem(at: url, to: tmpURL)
            guard let tmpArchive = Archive(url: tmpURL, accessMode: .update) else { return }
            let files = ["docProps/core.xml", "docProps/app.xml"]
            for file in files {
                if tmpArchive[file] != nil {
                    try? tmpArchive.remove(file)
                }
            }
            overwrite(original: url, with: tmpURL, secure: secure, ephemeral: ephemeral)
        } catch {
            print("Office scrub error: \(error)")
        }
    }

    // MARK: - Audio Metadata

    static func previewAudioMetadata(url: URL) -> [String: String] {
        let asset = AVAsset(url: url)
        var metadata: [String: String] = [:]
        for item in asset.commonMetadata {
            if let key = item.commonKey?.rawValue, let value = item.value as? String {
                metadata[key] = value
            }
        }
        return metadata
    }

    static func scrubAudio(url: URL, secure: Bool, ephemeral: Bool) {
        // Remove all metadata by exporting to a new file
        let asset = AVAsset(url: url)
        guard let export = AVAssetExportSession(asset: asset, presetName: AVAssetExportPresetPassthrough) else { return }
        let tmpURL = url.deletingLastPathComponent().appendingPathComponent(UUID().uuidString + ".tmp" + url.pathExtension)
        export.outputURL = tmpURL
        export.outputFileType = asset.fileType
        export.metadata = []
        export.exportAsynchronously {
            if export.status == .completed {
                overwrite(original: url, with: tmpURL, secure: secure, ephemeral: ephemeral)
            } else if let error = export.error {
                print("Audio scrub error: \(error)")
            }
        }
    }

    static func previewImageMetadata(url: URL) -> [String: String] {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [String: Any] else {
            return [:]
        }
        return properties.mapValues { "\($0)" }
    }

    static func scrubImage(url: URL, secure: Bool, ephemeral: Bool) {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let uti = CGImageSourceGetType(source) else { return }
        let tmpURL = url.deletingLastPathComponent().appendingPathComponent(UUID().uuidString + ".tmp")
        guard let dest = CGImageDestinationCreateWithURL(tmpURL as CFURL, uti, 1, nil) else { return }
        CGImageDestinationAddImageFromSource(dest, source, 0, nil) // No metadata
        if CGImageDestinationFinalize(dest) {
            overwrite(original: url, with: tmpURL, secure: secure, ephemeral: ephemeral)
        }
    }

    static func previewPDFMetadata(url: URL) -> [String: String] {
        guard let doc = PDFDocument(url: url) else { return [:] }
        var dict: [String: String] = [:]
        if let attrs = doc.documentAttributes {
            for (k, v) in attrs { dict["\(k)"] = "\(v)" }
        }
        return dict
    }

    static func scrubPDF(url: URL, secure: Bool, ephemeral: Bool) {
        guard let doc = PDFDocument(url: url) else { return }
        doc.documentAttributes = [:]
        let tmpURL = url.deletingLastPathComponent().appendingPathComponent(UUID().uuidString + ".tmp.pdf")
        doc.write(to: tmpURL)
        overwrite(original: url, with: tmpURL, secure: secure, ephemeral: ephemeral)
    }

    static func overwrite(original: URL, with tmp: URL, secure: Bool, ephemeral: Bool) {
        do {
            if secure {
                try secureDelete(url: original)
            } else {
                try FileManager.default.removeItem(at: original)
            }
            try FileManager.default.moveItem(at: tmp, to: original)
            if ephemeral {
                try FileManager.default.removeItem(at: original)
            }
        } catch {
            print("Overwrite error: \(error)")
        }
    }

    static func secureDelete(url: URL) throws {
        // Overwrite file with zeros before deleting (simple approach)
        let fileSize = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int) ?? 0
        if let handle = try? FileHandle(forWritingTo: url) {
            handle.write(Data(repeating: 0, count: fileSize))
            try handle.close()
        }
        try FileManager.default.removeItem(at: url)
    }
}
