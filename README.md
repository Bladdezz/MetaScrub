# MetaScrub

Drag files in to see and remove hidden metadata: GPS location, author names, camera and device details, editing software, and edit history. Runs on **macOS, Linux and Windows**, as a desktop app or a command-line tool.

Everything happens locally. Files are never uploaded.

## What it cleans

| Format | Removed | Kept |
| --- | --- | --- |
| JPEG | EXIF (including GPS), XMP, IPTC/Photoshop, comments, other APPn blocks, embedded secondary images (depth maps, HDR gain maps, previews) | Colour profile, orientation |
| PNG | Text chunks (tEXt/zTXt/iTXt, including XMP), eXIf, tIME, private chunks | Colour/gamma/transparency chunks, animation |
| WebP | EXIF, XMP | Colour profile, orientation, animation |
| PDF | Document info (author, title, producer, dates…), XMP metadata streams, application private data (PieceInfo), file identifier | Page content |
| Word / Excel / PowerPoint (.docx, .xlsx, .pptx, …) | Core, extended and custom document properties, Apple export metadata, Excel's saved-from folder path, ZIP entry timestamps | Document content |
| OpenDocument (.odt, .ods, .odp, …) | `meta.xml` (author, dates, generator, user-defined fields), ZIP entry timestamps | Document content |
| Audio (MP3, FLAC, Ogg/Opus, M4A, WAV, AIFF, APE, WavPack, …) | All tags (ID3v1/v2, APE, Vorbis comments, MP4, RIFF INFO, AIFF text) and embedded cover art | Audio stream |
| HEIC/HEIF, TIFF/RAW | *Inspect only for now* | |

Images are never re-encoded: pixel data is copied byte for byte, so quality doesn't change. Orientation is kept so photos don't show up sideways. Files are identified by their content, not their extension.

Cleaning a file writes a new file, so file-system extras attached to the original also go away: macOS extended attributes like "Where from" (the download URL) and the quarantine flag, and Windows' Zone.Identifier stream.

### Limitations

- Personal data inside the document *content* isn't touched: names in tracked changes and comments in Word, speaker notes, hidden spreadsheet sheets, text in a PDF.
- Video files aren't supported yet. Phone videos often carry GPS location.
- Encrypted PDFs are rejected rather than modified.

## Desktop app

Drop files or folders onto the window (or use **Add files…** / **Add folder…**). Each file shows how many metadata items it has; items that commonly identify a person, device or place are counted as "personal". Expand a file to see every item.

Choose where cleaned files go:

- **Copies next to the originals** (default): `photo.jpg` → `photo.clean.jpg`. Existing files are never overwritten.
- **A folder I choose…**: cleaned files keep their names.
- **Replace the originals**: asks for confirmation first. The replacement is atomic, so an error never leaves a half-written file.

### Building

Requirements: [Rust](https://rustup.rs) and Node.js (only for the Tauri CLI). On Linux, also install the webview libraries:

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev patchelf
```

Then:

```bash
cd app
npm install
npm run dev      # run the app
npm run build    # build installers (.dmg/.app, .msi/.exe, .deb/.rpm/.AppImage)
```

## Command line

```bash
cargo install --path crates/metascrub-cli
```

```bash
metascrub inspect photo.jpg report.docx      # list metadata ("!" marks personal items)
metascrub scrub ~/Pictures/trip              # write cleaned copies (folders are searched recursively)
metascrub scrub --out-dir clean/ *.pdf       # write cleaned files into a folder
metascrub scrub --in-place song.mp3          # replace the original
metascrub inspect --json photo.jpg           # machine-readable output
```

The exit status is non-zero if any file failed.

## Project layout

```
crates/metascrub-core   Format detection, inspection and scrubbing (the library the CLI and app share)
crates/metascrub-cli    The `metascrub` command
app/src-tauri           Tauri desktop shell
app/ui                  App UI (plain HTML/CSS/JS, no build step)
```

Run the tests with `cargo test`. They build sample files carrying metadata in every supported format, scrub them, and check that the metadata is gone and the files still open.

Releases: pushing a `v*` tag runs `.github/workflows/release.yml`, which builds app installers for all three platforms plus CLI binaries and attaches them to a draft GitHub release.

## Mobile

The app is built with Tauri 2, which also targets iOS and Android (`npx tauri ios init` / `npx tauri android init`), and `metascrub-core` has no desktop-only dependencies. Mobile still needs work before it's usable: phones have no drag-and-drop, and Android's file picker returns content URIs rather than paths. The likely approach is a share-sheet / "Open with" flow that writes the cleaned file back through the platform's document APIs.
