import SwiftUI

struct ContentView: View {
    @State private var droppedFiles: [URL] = []
    @State private var metadataPreviews: [FileMetadataPreview] = []

    @State private var secureOverwrite: Bool = false
    @State private var ephemeralMode: Bool = false
    @State private var forceRemoveAll: Bool = false

    var body: some View {
        VStack {
            Toggle("Secure Overwrite", isOn: $secureOverwrite)
            Toggle("Ephemeral Mode", isOn: $ephemeralMode)
            Toggle("Remove all metadata (force)", isOn: $forceRemoveAll)
            FileDropView(droppedFiles: $droppedFiles, onFilesDropped: handleFiles)
            MetadataPreviewList(previews: metadataPreviews)
            HStack {
                Button("Scrub Metadata", action: scrubAll)
                Button("Clear", action: clearAll)
            }
        }
        .padding()
    }

    func handleFiles(urls: [URL]) {
        droppedFiles = urls
        metadataPreviews = urls.compactMap { FileMetadataPreview(url: $0) }
    }

    func scrubAll() {
        for url in droppedFiles {
            if forceRemoveAll {
                MetadataScrubber.scrubAllMetadata(url: url, secure: secureOverwrite, ephemeral: ephemeralMode)
            } else {
                MetadataScrubber.scrub(url: url, secure: secureOverwrite, ephemeral: ephemeralMode)
            }
        }
        // Refresh previews
        handleFiles(urls: droppedFiles)
    }

    func clearAll() {
        droppedFiles.removeAll()
        metadataPreviews.removeAll()
    }
}
