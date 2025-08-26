import SwiftUI

struct MetadataPreviewList: View {
    let previews: [FileMetadataPreview]

    var body: some View {
        List(previews) { preview in
            VStack(alignment: .leading) {
                Text(preview.url.lastPathComponent).bold()
                ForEach(preview.metadata.sorted(by: { $0.key < $1.key }), id: \ .key) { key, value in
                    HStack {
                        Text(key).font(.caption)
                        Spacer()
                        Text(value).font(.caption2)
                    }
                }
            }
        }
    }
}
