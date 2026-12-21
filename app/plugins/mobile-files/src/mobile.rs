use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use tauri::{
    plugin::{PluginApi, PluginHandle},
    AppHandle, Runtime,
};

use crate::models::*;

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_mobile_files);

pub(crate) fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> crate::Result<MobileFiles<R>> {
    #[cfg(target_os = "android")]
    let handle = api.register_android_plugin("io.github.bladdezz.metascrub.mobilefiles", "MobileFilesPlugin")?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_mobile_files)?;
    Ok(MobileFiles(handle))
}

/// The native file bridge. Every call blocks until the user is done with the
/// system UI, so call it from a worker thread (e.g. an async command).
pub struct MobileFiles<R: Runtime>(PluginHandle<R>);

impl<R: Runtime> MobileFiles<R> {
    /// Let the user pick files; each one is copied into its own folder under
    /// `dest_dir`. An empty list means the user cancelled.
    pub fn pick_files(&self, source: PickSource, dest_dir: &Path) -> crate::Result<Vec<ImportedFile>> {
        let req = PickRequest { source, dest_dir: dest_dir.to_path_buf() };
        Ok(self.0.run_mobile_plugin::<FilesResponse>("pickFiles", req)?.files)
    }

    /// Files that were shared to the app or opened with it since the last call
    /// (Android; on iOS these arrive as `RunEvent::Opened`). They are copied
    /// into `dest_dir` like picked files.
    pub fn take_incoming(&self, dest_dir: &Path) -> crate::Result<Vec<ImportedFile>> {
        let req = IncomingRequest { dest_dir: dest_dir.to_path_buf() };
        Ok(self.0.run_mobile_plugin::<FilesResponse>("takeIncoming", req)?.files)
    }

    /// Ask the user where to save a copy of `path` (Files on iOS, a document
    /// location on Android). Returns `false` when the user cancelled.
    pub fn save_file(&self, path: PathBuf, name: String, mime_type: String) -> crate::Result<bool> {
        let req = SaveRequest { path, name, mime_type };
        Ok(self.0.run_mobile_plugin::<SaveResponse>("saveFile", req)?.saved)
    }

    /// Open the system share sheet for the given files.
    pub fn share_files(&self, paths: Vec<PathBuf>, mime_type: String) -> crate::Result<()> {
        let req = ShareRequest { paths, mime_type };
        self.0.run_mobile_plugin::<serde::de::IgnoredAny>("shareFiles", req)?;
        Ok(())
    }
}
