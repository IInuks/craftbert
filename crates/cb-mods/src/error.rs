use std::path::PathBuf;

/// Errors of cb-mods.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("{source_name} API returned {status} for {url}: {body}")]
    Api {
        source_name: &'static str,
        status: u16,
        url: String,
        body: String,
    },
    #[error("source {0} is disabled (no API key configured)")]
    SourceDisabled(&'static str),
    #[error("io error at {path}: {err}")]
    Io { path: PathBuf, err: std::io::Error },
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("toml parse: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("toml write: {0}")]
    TomlSer(#[from] toml::ser::Error),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("hash mismatch for {file}: expected {expected}, got {actual}")]
    HashMismatch {
        file: String,
        expected: String,
        actual: String,
    },
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid modpack: {0}")]
    InvalidPack(String),
    #[error("unsafe path in archive: {0}")]
    UnsafePath(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) trait IoCtx<T> {
    fn ctx(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> IoCtx<T> for std::io::Result<T> {
    fn ctx(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|err| Error::Io {
            path: path.into(),
            err,
        })
    }
}
