use std::ffi::OsString;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::{Error, OutputMode, Result};

/// Work out where the scrubbed file should end up.
pub(crate) fn target_path(source: &Path, mode: &OutputMode) -> Result<PathBuf> {
    match mode {
        OutputMode::InPlace => Ok(source.to_path_buf()),
        OutputMode::Copy { suffix } => {
            let stem = source.file_stem().unwrap_or_default();
            let mut name = OsString::from(stem);
            name.push(suffix);
            if let Some(ext) = source.extension() {
                name.push(".");
                name.push(ext);
            }
            Ok(source.with_file_name(name))
        }
        OutputMode::Directory { path } => {
            std::fs::create_dir_all(path)?;
            let name = source.file_name().ok_or_else(|| Error::Unsupported("path has no file name".into()))?;
            let target = path.join(name);
            if same_file(&target, source) {
                return Err(Error::Exists(target));
            }
            Ok(target)
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// A temporary file in the destination directory, so the final move is an
/// atomic rename on the same volume.
pub(crate) struct Staged {
    file: Option<NamedTempFile>,
}

impl Staged {
    pub(crate) fn new(target: &Path) -> Result<Self> {
        let dir = match target.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let file = tempfile::Builder::new().prefix(".metascrub-").suffix(".tmp").tempfile_in(dir)?;
        Ok(Self { file: Some(file) })
    }

    pub(crate) fn path(&self) -> &Path {
        self.file.as_ref().expect("staged file already committed").path()
    }

    /// Move the staged file into place. When `overwrite` is false and the
    /// target exists, a numbered name (`name-2.ext`, ...) is used instead.
    pub(crate) fn commit(&mut self, target: &Path, overwrite: bool) -> Result<PathBuf> {
        let file = self.file.take().expect("staged file already committed");
        file.as_file().sync_all()?;
        if overwrite {
            file.persist(target).map_err(|e| e.error)?;
            return Ok(target.to_path_buf());
        }
        let mut file = file;
        for n in 1.. {
            let candidate = if n == 1 { target.to_path_buf() } else { numbered(target, n) };
            match file.persist_noclobber(&candidate) {
                Ok(_) => return Ok(candidate),
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => file = e.file,
                Err(e) => return Err(e.error.into()),
            }
        }
        unreachable!()
    }
}

fn numbered(path: &Path, n: u32) -> PathBuf {
    let mut name = OsString::from(path.file_stem().unwrap_or_default());
    name.push(format!("-{n}"));
    if let Some(ext) = path.extension() {
        name.push(".");
        name.push(ext);
    }
    path.with_file_name(name)
}

/// Give the scrubbed file the same permission bits as the original
/// (temporary files are created owner-only).
pub(crate) fn copy_permissions(from: &Path, to: &Path) {
    if let Ok(meta) = std::fs::metadata(from) {
        let _ = std::fs::set_permissions(to, meta.permissions());
    }
}
