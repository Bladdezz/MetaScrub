import SwiftUI

struct FileDropView: View {
    @Binding var droppedFiles: [URL]
    var onFilesDropped: ([URL]) -> Void

    var body: some View {
        Rectangle()
            .fill(Color.secondary.opacity(0.2))
            .frame(height: 150)
            .overlay(Text("Drag files here"))
            .onDrop(of: ["public.file-url"], isTargeted: nil) { providers in
                var urls: [URL] = []
                let group = DispatchGroup()
                for provider in providers {
                    group.enter()
                    provider.loadItem(forTypeIdentifier: "public.file-url", options: nil) { item, _ in
                        if let data = item as? Data, let url = URL(dataRepresentation: data, relativeTo: nil) {
                            urls.append(url)
                        }
                        group.leave()
                    }
                }
                group.notify(queue: .main) {
                    onFilesDropped(urls)
                }
                return true
            }
    }
}
