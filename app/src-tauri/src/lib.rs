//! MetaScrub app: a thin Tauri shell over `metascrub-core`, for desktop and
//! (through [`mobile`]) iOS and Android.

#[cfg(mobile)]
mod mobile;

use std::path::PathBuf;

use metascrub_core::{FileKind, MetadataEntry, OutputMode, ScrubOptions};
use serde::Serialize;

/// One file as shown in the list.
#[derive(Serialize)]
pub(crate) struct FileView {
    path: PathBuf,
    name: String,
    kind: Option<FileKind>,
    kind_label: Option<&'static str>,
    can_scrub: bool,
    entries: Vec<MetadataEntry>,
    error: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct ScrubView {
    path: PathBuf,
    output: Option<PathBuf>,
    removed: usize,
    remaining: Vec<MetadataEntry>,
    error: Option<String>,
}

pub(crate) fn file_name(path: &std::path::Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

pub(crate) fn inspect_one(path: PathBuf) -> FileView {
    let name = file_name(&path);
    match metascrub_core::inspect(&path) {
        Ok(r) => FileView {
            name,
            kind: Some(r.kind),
            kind_label: Some(r.kind.label()),
            can_scrub: r.kind.can_scrub(),
            entries: r.entries,
            error: None,
            path,
        },
        Err(e) => {
            // Still report the kind when only reading the metadata failed.
            let kind = metascrub_core::detect(&path).ok();
            FileView {
                name,
                kind,
                kind_label: kind.map(FileKind::label),
                can_scrub: false,
                entries: Vec::new(),
                error: Some(e.to_string()),
                path,
            }
        }
    }
}

/// Inspect dropped or picked paths; directories are expanded recursively.
#[tauri::command]
async fn inspect_paths(paths: Vec<PathBuf>) -> Vec<FileView> {
    tauri::async_runtime::spawn_blocking(move || {
        metascrub_core::expand_paths(&paths).into_iter().map(inspect_one).collect()
    })
    .await
    .unwrap_or_default()
}

pub(crate) fn scrub_all(paths: Vec<PathBuf>, output: OutputMode) -> Vec<ScrubView> {
    let options = ScrubOptions { output };
    paths
        .into_iter()
        .map(|path| match metascrub_core::scrub(&path, &options) {
            Ok(o) => {
                ScrubView { path, output: Some(o.output), removed: o.removed, remaining: o.remaining, error: None }
            }
            Err(e) => ScrubView { path, output: None, removed: 0, remaining: Vec::new(), error: Some(e.to_string()) },
        })
        .collect()
}

#[tauri::command]
async fn scrub_paths(paths: Vec<PathBuf>, output: OutputMode) -> Vec<ScrubView> {
    tauri::async_runtime::spawn_blocking(move || scrub_all(paths, output)).await.unwrap_or_default()
}

/// Lets the page pick the desktop or the phone layout.
#[tauri::command]
fn platform() -> &'static str {
    if cfg!(target_os = "ios") {
        "ios"
    } else if cfg!(target_os = "android") {
        "android"
    } else {
        "desktop"
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init()).plugin(tauri_plugin_opener::init());

    #[cfg(desktop)]
    let builder = builder.invoke_handler(tauri::generate_handler![inspect_paths, scrub_paths, platform]);

    #[cfg(mobile)]
    let builder = builder
        .plugin(tauri_plugin_mobile_files::init())
        .manage(mobile::Incoming::default())
        .setup(|app| {
            mobile::reset_cache(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            inspect_paths,
            scrub_paths,
            platform,
            mobile::mobile_pick,
            mobile::mobile_incoming,
            mobile::mobile_scrub,
            mobile::mobile_save,
            mobile::mobile_share,
            mobile::mobile_clear,
        ]);

    builder.build(tauri::generate_context!()).expect("error while starting MetaScrub").run(|_app, _event| {
        #[cfg(mobile)]
        if let tauri::RunEvent::Opened { urls } = &_event {
            mobile::on_opened(_app, urls);
        }
    });
}
