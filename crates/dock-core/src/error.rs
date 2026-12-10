use thiserror::Error;

#[derive(Debug, Error)]
pub enum DockError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Database catalog error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("YAML parse error: {0}")]
    Yaml(#[from] serde_yaml::Error),

    #[error("HTTP/Download error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Port conflict: {0}")]
    PortConflict(String),

    #[error("Process error: {0}")]
    Process(String),

    #[error("Database engine error: {0}")]
    DatabaseEngine(String),

    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}

pub type DockResult<T> = Result<T, DockError>;
