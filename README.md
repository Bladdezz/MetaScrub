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
app/src-tauri           Tauri app shell (desktop, iOS, Android)
app/plugins/mobile-files  Native file picking, saving, sharing and receiving on iOS and Android
app/ui                  App UI (plain HTML/CSS/JS, no build step)
```

Run the tests with `cargo test`. They build sample files carrying metadata in every supported format, scrub them, and check that the metadata is gone and the files still open.

Releases: pushing a `v*` tag runs `.github/workflows/release.yml`. It builds the desktop installers for all three platforms, an Android APK, an unsigned iOS IPA and the CLI binaries, and attaches them to a draft GitHub release. See [Phone releases](#phone-releases) for signing.

## Mobile

The same app runs on iOS and Android. Phones have no drag and drop, and Android's pickers hand out `content://` URIs instead of paths, so the phone flow goes through a small native plugin (`app/plugins/mobile-files`, Swift + Kotlin):

1. **Pick** a file: **Photos** or **Files** on iOS, **Choose files** on Android (the system document picker, which includes photos). You can also send files to MetaScrub from another app: the share sheet or **Open with** on Android, **Open in / Copy to MetaScrub** on iOS.
2. The file is copied into the app's cache, and its metadata is shown as on desktop.
3. **Remove metadata** writes the cleaned copy to a temporary folder. Then **Save…** (Files on iOS, any document location on Android) or **Share…** it. On iOS the share sheet also offers **Save Image** to the photo library.

The originals are never changed on phones, and the cached copies are deleted when you tap **Clear** or restart the app.

Things to know:

- **iOS Photos**: the picker hands over the original file. Its location is included unless you switch that off under the picker's **Options**.
- **Android photos**: MetaScrub uses the system document picker, which passes the location data through. Android's newer photo picker would strip it before MetaScrub could show it to you.
- HEIC and TIFF photos can be inspected but not cleaned, as on desktop.

### Building for phones

The generated projects in `app/src-tauri/gen/apple` and `app/src-tauri/gen/android` are checked in, because they carry MetaScrub's changes: the share and "Open with" intent filters in `AndroidManifest.xml`, and the document types in `app/src-tauri/Info.ios.plist`, which is merged into the iOS `Info.plist`.

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim                    # iOS
rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android  # Android
```

- **iOS** needs Xcode with an iOS Simulator SDK, plus `brew install xcodegen cocoapods`.
- **Android** needs the Android SDK and NDK, with `ANDROID_HOME`, `NDK_HOME` and `JAVA_HOME` set (see the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)).

```bash
cd app
npx tauri ios dev                 # run in the iOS Simulator (or on a connected device)
npx tauri android dev             # run in an Android emulator (or on a connected device)
npx tauri ios build --no-sign     # build an unsigned .ipa (signing needs bundle.iOS.developmentTeam)
npx tauri android build --apk     # build a release APK (see Phone releases for signing)
```

The Tauri CLI only builds for the iOS Simulator when a simulator runtime matching Xcode's SDK is installed (Xcode → Settings → Components). Otherwise it stops with "Xcode Simulator SDK … is not installed".

### Phone releases

**Android.** The release APK is signed with a key read from `app/src-tauri/gen/android/keystore.properties` (git-ignored). Without that file, it is signed with the debug key: it installs, but it can't be installed over a build signed with a different key, so use one key for every release. To set one up, create a key once:

```bash
keytool -genkey -v -keystore metascrub-release.jks -keyalg RSA -keysize 4096 -validity 10000 -alias metascrub
```

Keep the `.jks` file and its password safe and outside the repository: losing them means users have to uninstall before they can update. Add these repository secrets (Settings → Secrets and variables → Actions):

| Secret | Value |
| --- | --- |
| `ANDROID_KEYSTORE` | `base64 -i metascrub-release.jks` |
| `ANDROID_KEYSTORE_PASSWORD` | the keystore password |
| `ANDROID_KEY_ALIAS` | `metascrub` |
| `ANDROID_KEY_PASSWORD` | the key password (if it differs from the keystore password) |

If the secrets are missing, the release workflow still builds the APK, signs it with a throwaway debug key and logs a warning. To install, open the APK on the phone and allow installs from that source.

**iOS.** Apple only lets signed apps onto an iPhone, and App Store or TestFlight distribution needs a paid Apple Developer account. Without one, the release carries an **unsigned** IPA. Sideloading tools such as [AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io) sign it with your own free Apple ID while installing. With a free Apple ID, the app expires after 7 days and has to be refreshed, and an Apple ID can sign only a few apps at a time.
