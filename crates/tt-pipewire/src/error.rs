use thiserror::Error;

pub type Result<T, E = BackendError> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum BackendError {
    #[error("command `{0}` not found – is PipeWire / WirePlumber installed and on PATH?")]
    CommandNotFound(String),

    #[error("`{cmd}` failed ({status}): {stderr}")]
    CommandFailed { cmd: String, status: String, stderr: String },

    #[error("could not parse output of `{cmd}`: {reason}")]
    Parse { cmd: String, reason: String },

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("node {0} not found")]
    NodeNotFound(u32),

    #[error(transparent)]
    Io(#[from] std::io::Error),
}
