import Foundation

struct FileMetadataPreview: Identifiable {
    let id = UUID()
    let url: URL
    let metadata: [String: String]

    init?(url: URL) {
        self.url = url
        self.metadata = MetadataScrubber.previewMetadata(url: url)
        if metadata.isEmpty { return nil }
    }
}
