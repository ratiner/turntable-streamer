//! Small helpers for running external commands.

use std::process::Stdio;

use tokio::process::Command;

use crate::error::{BackendError, Result};

/// Map spawn errors so "binary missing" gets a helpful message.
pub(crate) fn spawn_error(program: &str, err: std::io::Error) -> BackendError {
    if err.kind() == std::io::ErrorKind::NotFound {
        BackendError::CommandNotFound(program.to_string())
    } else {
        BackendError::Io(err)
    }
}

/// Run a command to completion and return its stdout.
pub(crate) async fn run(program: &str, args: &[&str]) -> Result<String> {
    tracing::trace!(program, ?args, "exec");
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| spawn_error(program, e))?;

    if !output.status.success() {
        return Err(BackendError::CommandFailed {
            cmd: format!("{program} {}", args.join(" ")),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
