//! Cross-platform metadata inspection and removal.
//!
//! `metascrub-core` is the engine shared by the MetaScrub CLI and desktop app.
//! It detects a file's format from its contents, lists the metadata it carries,
//! and writes a scrubbed copy (or replaces the original atomically).
//!
//! ```no_run
//! use metascrub_core::{inspect, scrub, ScrubOptions};
//!
//! let report = inspect("photo.jpg".as_ref())?;
//! for entry in &report.entries {
//!     println!("{} / {}: {}", entry.group, entry.key, entry.value);
//! }
//! let outcome = scrub("photo.jpg".as_ref(), &ScrubOptions::default())?;
//! println!("clean copy written to {}", outcome.output.display());
//! # Ok::<(), metascrub_core::Error>(())
//! ```

mod detect;
mod error;
mod formats;
mod output;
mod walk;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use detect::{detect, FileKind};
pub use error::{Error, Result};
pub use walk::expand_paths;

/// A single piece of metadata found in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataEntry {
    /// Where the value lives, e.g. `EXIF`, `GPS`, `XMP`, `PDF Info`, `Document`.
    pub group: String,
    pub key: String,
    pub value: String,
    /// True for values that commonly identify a person, device or place
    /// (location, author, serial numbers, ...).
    pub sensitive: bool,
}

impl MetadataEntry {
    pub(crate) fn new(group: impl Into<String>, key: impl Into<String>, value: impl Into<String>) -> Self {
        let group = group.into();
        let key = key.into();
        let sensitive = is_sensitive(&group, &key);
        Self { group, key, value: value.into(), sensitive }
    }
}

fn is_sensitive(group: &str, key: &str) -> bool {
    const NEEDLES: &[&str] = &[
        "gps",
        "location",
        "latitude",
        "longitude",
        "author",
        "creator",
        "artist",
        "owner",
        "serial",
        "lastmodifiedby",
        "last_modified_by",
        "company",
        "manager",
        "user",
        "copyright",
        "make",
        "model",
        "lens",
        "software",
        "host",
        "email",
        "comment",
        "producer",
    ];
    let g = group.to_ascii_lowercase();
    let k = key.to_ascii_lowercase().replace([' ', ':', '-'], "");
    g == "gps" || NEEDLES.iter().any(|n| k.contains(n))
}

/// Metadata found in one file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub path: PathBuf,
    pub kind: FileKind,
    pub entries: Vec<MetadataEntry>,
}

/// Where the scrubbed file is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum OutputMode {
    /// Write `name<suffix>.ext` next to the original, never overwriting an existing file.
    Copy { suffix: String },
    /// Atomically replace the original file. File-system extras attached to the
    /// original (macOS extended attributes such as "Where from", Windows
    /// Zone.Identifier streams) do not survive the replacement.
    InPlace,
    /// Write into the given directory, keeping the file name.
    Directory { path: PathBuf },
}

impl Default for OutputMode {
    fn default() -> Self {
        OutputMode::Copy { suffix: ".clean".into() }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScrubOptions {
    #[serde(default)]
    pub output: OutputMode,
}

/// The result of scrubbing one file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrubOutcome {
    pub source: PathBuf,
    pub output: PathBuf,
    pub kind: FileKind,
    /// Number of metadata entries found before scrubbing.
    pub removed: usize,
    /// Entries still present after scrubbing (normally empty; a few formats keep
    /// harmless technical fields such as image orientation).
    pub remaining: Vec<MetadataEntry>,
}

/// List the metadata in a file.
pub fn inspect(path: &Path) -> Result<Report> {
    let kind = detect(path)?;
    let entries = formats::inspect(kind, path)?;
    Ok(Report { path: path.to_path_buf(), kind, entries })
}

/// Remove the metadata from a file according to `options`.
pub fn scrub(path: &Path, options: &ScrubOptions) -> Result<ScrubOutcome> {
    let kind = detect(path)?;
    if !kind.can_scrub() {
        return Err(Error::Unsupported(format!("{} files can be inspected but not scrubbed yet", kind.label())));
    }
    let before = formats::inspect(kind, path).unwrap_or_default();

    let target = output::target_path(path, &options.output)?;
    let mut staged = output::Staged::new(&target)?;
    formats::scrub(kind, path, staged.path())?;
    output::copy_permissions(path, staged.path());

    let remaining = formats::inspect(kind, staged.path())?;
    let output = staged.commit(&target, matches!(options.output, OutputMode::InPlace))?;

    Ok(ScrubOutcome {
        source: path.to_path_buf(),
        output,
        kind,
        removed: before.len().saturating_sub(remaining.len()),
        remaining,
    })
}
