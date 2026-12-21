#![cfg_attr(not(mobile), allow(dead_code))]

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Which system picker to show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickSource {
    /// The document picker (Files on iOS, the Storage Access Framework on Android).
    #[default]
    Files,
    /// The photo library (iOS). Android shows its document picker, which
    /// includes photos, because its photo picker removes the location data
    /// the user wants to see.
    Photos,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PickRequest {
    pub source: PickSource,
    pub dest_dir: PathBuf,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IncomingRequest {
    pub dest_dir: PathBuf,
}

/// A file copied into the app's cache directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedFile {
    /// The local copy.
    pub path: PathBuf,
    /// The name the file had where it came from.
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct FilesResponse {
    #[serde(default)]
    pub files: Vec<ImportedFile>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveRequest {
    pub path: PathBuf,
    pub name: String,
    pub mime_type: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SaveResponse {
    #[serde(default)]
    pub saved: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareRequest {
    pub paths: Vec<PathBuf>,
    pub mime_type: String,
}
