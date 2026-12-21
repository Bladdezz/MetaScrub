//! MetaScrub desktop app: a thin Tauri shell over `metascrub-core`.

use std::path::PathBuf;

use metascrub_core::{FileKind, MetadataEntry, OutputMode, ScrubOptions};
use serde::Serialize;

/// One file as shown in the list.
#[derive(Serialize)]
struct FileView {
    path: PathBuf,
    name: String,
    kind: Option<FileKind>,
    kind_label: Option<&'static str>,
    can_scrub: bool,
    entries: Vec<MetadataEntry>,
    error: Option<String>,
}

#[derive(Serialize)]
struct ScrubView {
    path: PathBuf,
    output: Option<PathBuf>,
    removed: usize,
    remaining: Vec<MetadataEntry>,
    error: Option<String>,
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

fn inspect_one(path: PathBuf) -> FileView {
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

#[tauri::command]
async fn scrub_paths(paths: Vec<PathBuf>, output: OutputMode) -> Vec<ScrubView> {
    tauri::async_runtime::spawn_blocking(move || {
        let options = ScrubOptions { output };
        paths
            .into_iter()
            .map(|path| match metascrub_core::scrub(&path, &options) {
                Ok(o) => {
                    ScrubView { path, output: Some(o.output), removed: o.removed, remaining: o.remaining, error: None }
                }
                Err(e) => {
                    ScrubView { path, output: None, removed: 0, remaining: Vec::new(), error: Some(e.to_string()) }
                }
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![inspect_paths, scrub_paths])
        .run(tauri::generate_context!())
        .expect("error while running MetaScrub");
}
