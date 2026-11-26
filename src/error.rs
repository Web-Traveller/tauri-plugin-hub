use serde::Serialize;
use thiserror::Error;

/// Typed errors returned by `tauri-plugin-hub` commands and internal services.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("Storage I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("HTTP transport error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Hub server returned error ({status}): {message}")]
    Server { status: u16, message: String },

    #[error("Invalid configuration: {0}")]
    Config(String),

    #[error("Licensing feature is not enabled for this app")]
    LicensingDisabled,

    #[error("License validation failed: {0}")]
    License(String),

    #[error("State lock poisoned")]
    LockPoisoned,
}

impl Serialize for PluginError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type PluginResult<T> = Result<T, PluginError>;
