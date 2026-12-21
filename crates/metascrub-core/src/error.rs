use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("unsupported file type: {0}")]
    Unsupported(String),
    #[error("could not read {format} data: {message}")]
    Malformed { format: &'static str, message: String },
    #[error("{0} already exists")]
    Exists(PathBuf),
}

impl Error {
    pub(crate) fn malformed(format: &'static str, err: impl std::fmt::Display) -> Self {
        Error::Malformed { format, message: err.to_string() }
    }

    /// Like [`Error::malformed`], but includes the chain of underlying causes.
    pub(crate) fn malformed_chain(format: &'static str, err: &(dyn std::error::Error + 'static)) -> Self {
        let mut message = err.to_string();
        let mut source = err.source();
        while let Some(s) = source {
            message.push_str(": ");
            message.push_str(&s.to_string());
            source = s.source();
        }
        Error::Malformed { format, message }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
