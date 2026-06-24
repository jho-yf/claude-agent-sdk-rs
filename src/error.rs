use thiserror::Error;

/// SDK top-level error type.
#[derive(Debug, Error)]
pub enum ClaudeSdkError {
    /// Connection error: unable to start or connect to CLI.
    #[error("connection error: {0}")]
    Connection(String),

    /// CLI not found: CLI is not installed or path is invalid.
    #[error("CLI not found: {message}")]
    NotFound {
        message: String,
        cli_path: Option<String>,
    },

    /// Process error: CLI exited with non-zero code.
    #[error("process error (exit code {exit_code:?}): {message}")]
    Process {
        message: String,
        exit_code: Option<i32>,
        stderr: Option<String>,
    },

    /// JSON decode error: CLI output format is abnormal.
    #[error("JSON decode error at line: {truncated_line}")]
    JsonDecode {
        truncated_line: String,
        source: serde_json::Error,
    },

    /// Message parse error: unrecognized message structure.
    #[error("message parse error: {message}")]
    MessageParse {
        message: String,
        data: Option<serde_json::Value>,
    },
}

/// Configuration validation error.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("conflicting options: {0}")]
    Conflict(String),
    #[error("invalid value: {0}")]
    InvalidValue(String),
}
