//! The phone flow. There is no drag and drop, and Android hands out
//! `content://` URIs instead of paths, so files take this route:
//!
//! 1. The native `mobile-files` plugin copies picked, shared or opened files
//!    into `<cache>/import/<n>/<name>`.
//! 2. `metascrub-core` inspects and scrubs those copies, writing the cleaned
//!    files to `<cache>/clean/<n>/` (`OutputMode::Directory`).
//! 3. The user saves or shares the cleaned copy through the system UI.
//!
//! Both folders are emptied on start and when the list is cleared.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use metascrub_core::OutputMode;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_mobile_files::{MobileFilesExt, PickSource};

use crate::{inspect_one, scrub_all, FileView, ScrubView};

/// Files opened with the app ("Open in MetaScrub" on iOS) that the page has
/// not collected yet.
#[derive(Default)]
pub struct Incoming(Mutex<Vec<PathBuf>>);

fn cache_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.path().app_cache_dir().map_err(|e| e.to_string())
}

fn import_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    Ok(cache_dir(app)?.join("import"))
}

fn clean_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    Ok(cache_dir(app)?.join("clean"))
}

/// Remove the copies made by earlier runs.
pub fn reset_cache<R: Runtime>(app: &AppHandle<R>) {
    for dir in [import_dir(app), clean_dir(app)].into_iter().flatten() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A fresh numbered folder under `parent`, so files with the same name never collide.
fn unique_dir(parent: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(parent)?;
    for n in 1.. {
        let dir = parent.join(n.to_string());
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// Show the system picker and inspect the chosen files.
#[tauri::command]
pub async fn mobile_pick<R: Runtime>(app: AppHandle<R>, source: PickSource) -> Result<Vec<FileView>, String> {
    blocking(move || {
        let files = app.mobile_files().pick_files(source, &import_dir(&app)?).map_err(|e| e.to_string())?;
        Ok(files.into_iter().map(|f| inspect_one(f.path)).collect())
    })
    .await
}

/// Files shared to or opened with the app since the last call.
#[tauri::command]
pub async fn mobile_incoming<R: Runtime>(app: AppHandle<R>) -> Result<Vec<FileView>, String> {
    blocking(move || {
        let mut paths: Vec<PathBuf> = std::mem::take(&mut *app.state::<Incoming>().0.lock().unwrap());
        let shared = app.mobile_files().take_incoming(&import_dir(&app)?).map_err(|e| e.to_string())?;
        paths.extend(shared.into_iter().map(|f| f.path));
        Ok(paths.into_iter().map(inspect_one).collect())
    })
    .await
}

/// Scrub into a temporary folder; the user then saves or shares the result.
#[tauri::command]
pub async fn mobile_scrub<R: Runtime>(app: AppHandle<R>, paths: Vec<PathBuf>) -> Result<Vec<ScrubView>, String> {
    blocking(move || {
        let dir = unique_dir(&clean_dir(&app)?).map_err(|e| e.to_string())?;
        Ok(scrub_all(paths, OutputMode::Directory { path: dir }))
    })
    .await
}

/// "Save to Files" (iOS) or a document location (Android).
#[tauri::command]
pub async fn mobile_save<R: Runtime>(app: AppHandle<R>, path: PathBuf) -> Result<bool, String> {
    blocking(move || {
        let name = crate::file_name(&path);
        let mime = mime_type(&path).to_string();
        app.mobile_files().save_file(path, name, mime).map_err(|e| e.to_string())
    })
    .await
}

/// The system share sheet (which also offers "Save Image" on iOS).
#[tauri::command]
pub async fn mobile_share<R: Runtime>(app: AppHandle<R>, paths: Vec<PathBuf>) -> Result<(), String> {
    blocking(move || {
        let mime = common_mime_type(&paths);
        app.mobile_files().share_files(paths, mime).map_err(|e| e.to_string())
    })
    .await
}

/// Forget all copies (the "Clear" button).
#[tauri::command]
pub async fn mobile_clear<R: Runtime>(app: AppHandle<R>) {
    let _ = blocking(move || {
        reset_cache(&app);
        Ok(())
    })
    .await;
}

/// Handle files opened with the app. Android delivers these to the native
/// plugin (they are `content://` URIs); iOS delivers `file://` URLs here.
pub fn on_opened<R: Runtime>(app: &AppHandle<R>, urls: &[tauri::Url]) {
    let Ok(import) = import_dir(app) else { return };
    let mut added = Vec::new();
    for url in urls {
        let Ok(source) = url.to_file_path() else { continue };
        let name = crate::file_name(&source);
        let copied = unique_dir(&import).and_then(|dir| {
            let target = dir.join(&name);
            std::fs::copy(&source, &target).map(|_| target)
        });
        if let Ok(target) = copied {
            // iOS put the original in Documents/Inbox for us; it is no longer needed.
            let _ = std::fs::remove_file(&source);
            added.push(target);
        }
    }
    if !added.is_empty() {
        app.state::<Incoming>().0.lock().unwrap().extend(added);
        let _ = app.emit("incoming-files", ());
    }
}

fn mime_type(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "tif" | "tiff" => "image/tiff",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// One MIME type for a set of files, widened to `image/*` or `*/*` as needed.
fn common_mime_type(paths: &[PathBuf]) -> String {
    let mimes: Vec<&str> = paths.iter().map(|p| mime_type(p)).collect();
    match mimes.first() {
        None => "*/*".into(),
        Some(first) if mimes.iter().all(|m| m == first) => first.to_string(),
        Some(first) => {
            let top = first.split('/').next().unwrap_or("*");
            if mimes.iter().all(|m| m.split('/').next() == Some(top)) {
                format!("{top}/*")
            } else {
                "*/*".into()
            }
        }
    }
}
