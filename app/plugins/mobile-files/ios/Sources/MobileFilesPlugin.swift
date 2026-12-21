import PhotosUI
import SwiftRs
import Tauri
import UIKit
import UniformTypeIdentifiers
import WebKit

struct PickArgs: Decodable {
  var source: String?
  let destDir: String
}

struct SaveArgs: Decodable {
  let path: String
  let name: String
}

struct ShareArgs: Decodable {
  let paths: [String]
}

/// Picks, saves and shares files for MetaScrub. Everything handed back to Rust
/// is a plain copy inside `destDir` (the app's cache directory).
///
/// Files opened with the app from other apps ("Open in MetaScrub") arrive in
/// Rust as `RunEvent::Opened`, so `takeIncoming` has nothing to do here.
class MobileFilesPlugin: Plugin, UIDocumentPickerDelegate, PHPickerViewControllerDelegate {
  private var pickInvoke: Invoke?
  private var pickDest: URL?
  private var saveInvoke: Invoke?
  private var saveStaging: URL?

  @objc public func takeIncoming(_ invoke: Invoke) {
    invoke.resolve(["files": [[String: String]]()])
  }

  @objc public func pickFiles(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(PickArgs.self)
    pickInvoke = invoke
    pickDest = URL(fileURLWithPath: args.destDir, isDirectory: true)
    DispatchQueue.main.async {
      let picker: UIViewController
      if args.source == "photos" {
        var config = PHPickerConfiguration(photoLibrary: PHPhotoLibrary.shared())
        config.selectionLimit = 0
        // Hand over the original file, metadata included.
        config.preferredAssetRepresentationMode = .current
        let photos = PHPickerViewController(configuration: config)
        photos.delegate = self
        picker = photos
      } else {
        let docs = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: true)
        docs.allowsMultipleSelection = true
        docs.delegate = self
        picker = docs
      }
      self.present(picker)
    }
  }

  @objc public func saveFile(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SaveArgs.self)
    // Export a copy under the name the user should see.
    let staging = FileManager.default.temporaryDirectory
      .appendingPathComponent("metascrub-export-\(UUID().uuidString)", isDirectory: true)
    let source = staging.appendingPathComponent(args.name)
    do {
      try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
      try FileManager.default.copyItem(at: URL(fileURLWithPath: args.path), to: source)
    } catch {
      invoke.reject("Could not prepare the file: \(error.localizedDescription)")
      return
    }
    saveInvoke = invoke
    saveStaging = staging
    DispatchQueue.main.async {
      let picker = UIDocumentPickerViewController(forExporting: [source], asCopy: true)
      picker.delegate = self
      self.present(picker)
    }
  }

  @objc public func shareFiles(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(ShareArgs.self)
    let urls = args.paths.map { URL(fileURLWithPath: $0) }
    DispatchQueue.main.async {
      let sheet = UIActivityViewController(activityItems: urls, applicationActivities: nil)
      if let popover = sheet.popoverPresentationController, let view = self.manager.viewController?.view {
        popover.sourceView = view
        popover.sourceRect = CGRect(x: view.bounds.midX, y: view.bounds.maxY - 80, width: 0, height: 0)
      }
      self.present(sheet)
      invoke.resolve()
    }
  }

  private func present(_ controller: UIViewController) {
    var top = manager.viewController
    while let presented = top?.presentedViewController { top = presented }
    top?.present(controller, animated: true)
  }

  // MARK: - Document picker (pick and save)

  func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
    if let invoke = saveInvoke {
      finishSave()
      invoke.resolve(["saved": true])
      return
    }
    finishPick(urls.map { url in { () throws -> ImportedFile? in try self.importFile(url, name: url.lastPathComponent) } })
  }

  func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
    if let invoke = saveInvoke {
      finishSave()
      invoke.resolve(["saved": false])
      return
    }
    finishPick([])
  }

  private func finishSave() {
    saveInvoke = nil
    if let staging = saveStaging { try? FileManager.default.removeItem(at: staging) }
    saveStaging = nil
  }

  // MARK: - Photo picker

  func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
    picker.dismiss(animated: true)
    guard let invoke = pickInvoke, let dest = pickDest else { return }
    pickInvoke = nil
    if results.isEmpty {
      invoke.resolve(["files": [[String: String]]()])
      return
    }

    let group = DispatchGroup()
    let lock = NSLock()
    var files: [(Int, ImportedFile)] = []
    var failure: String?
    for (index, result) in results.enumerated() {
      let provider = result.itemProvider
      // The first registered type is the original representation (e.g. HEIC or JPEG).
      guard let type = provider.registeredTypeIdentifiers.first(where: { UTType($0)?.conforms(to: .data) ?? false })
      else { continue }
      group.enter()
      provider.loadFileRepresentation(forTypeIdentifier: type) { url, error in
        defer { group.leave() }
        // `url` is deleted when this handler returns, so copy it now.
        do {
          guard let url = url else { throw error ?? CocoaError(.fileReadUnknown) }
          var name = provider.suggestedName ?? url.deletingPathExtension().lastPathComponent
          if let ext = UTType(type)?.preferredFilenameExtension ?? Optional(url.pathExtension), !ext.isEmpty,
            (name as NSString).pathExtension.isEmpty
          {
            name += "." + ext
          }
          let file = try self.copyIntoUniqueDir(url, name: name, dest: dest)
          lock.lock()
          files.append((index, file))
          lock.unlock()
        } catch {
          lock.lock()
          failure = error.localizedDescription
          lock.unlock()
        }
      }
    }
    group.notify(queue: .global()) {
      if files.isEmpty, let failure = failure {
        invoke.reject("Could not read the photo: \(failure)")
      } else {
        invoke.resolve(["files": files.sorted { $0.0 < $1.0 }.map { $0.1.json }])
      }
    }
  }

  // MARK: - Copying

  struct ImportedFile {
    let path: String
    let name: String
    var json: [String: String] { ["path": path, "name": name] }
  }

  private func finishPick(_ jobs: [() throws -> ImportedFile?]) {
    guard let invoke = pickInvoke else { return }
    pickInvoke = nil
    DispatchQueue.global().async {
      do {
        let files = try jobs.compactMap { try $0() }
        invoke.resolve(["files": files.map { $0.json }])
      } catch {
        invoke.reject("Could not read the file: \(error.localizedDescription)")
      }
    }
  }

  private func importFile(_ url: URL, name: String) throws -> ImportedFile? {
    guard let dest = pickDest else { return nil }
    let scoped = url.startAccessingSecurityScopedResource()
    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
    return try copyIntoUniqueDir(url, name: name, dest: dest)
  }

  /// Copy to `dest/<n>/<name>` so files with the same name don't collide.
  private func copyIntoUniqueDir(_ url: URL, name: String, dest: URL) throws -> ImportedFile {
    let fm = FileManager.default
    try fm.createDirectory(at: dest, withIntermediateDirectories: true)
    let safeName = sanitize(name)
    var n = 1
    while true {
      let dir = dest.appendingPathComponent(String(n), isDirectory: true)
      n += 1
      // Creating without intermediates fails if the folder exists, so this claims the slot.
      if (try? fm.createDirectory(at: dir, withIntermediateDirectories: false)) != nil {
        let target = dir.appendingPathComponent(safeName)
        try fm.copyItem(at: url, to: target)
        return ImportedFile(path: target.path, name: safeName)
      }
    }
  }

  private func sanitize(_ name: String) -> String {
    var clean = name.replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "\0", with: "_")
    while clean.hasPrefix(".") { clean.removeFirst() }
    clean = clean.trimmingCharacters(in: .whitespaces)
    return clean.isEmpty ? "file" : clean
  }
}

@_cdecl("init_plugin_mobile_files")
public func initPlugin() -> Plugin {
  return MobileFilesPlugin()
}
