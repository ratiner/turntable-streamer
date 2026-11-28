//! `pw-loopback` process management.

use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use crate::command::spawn_error;
use crate::error::Result;
use crate::types::LoopbackSpec;

/// A running loopback (capture → playback route).
#[async_trait]
pub trait LoopbackProcess: Send + Sync {
    fn spec(&self) -> &LoopbackSpec;
    /// OS process id, if there is one.
    fn pid(&self) -> Option<u32>;
    /// `false` once the loopback has exited (crashed, target vanished, ...).
    fn is_running(&mut self) -> bool;
    /// Stop the loopback and wait for it to go away.
    async fn stop(&mut self);
}

/// Build the argument list for `pw-loopback`, equivalent to:
///
/// ```text
/// pw-loopback \
///   --capture-props='node.target="<capture>"' \
///   --playback-props='node.target="<playback>"' \
///   --latency=<n>ms
/// ```
pub fn loopback_args(spec: &LoopbackSpec) -> Vec<String> {
    vec![
        format!("--capture-props=node.target=\"{}\"", escape(&spec.capture)),
        format!("--playback-props=node.target=\"{}\"", escape(&spec.playback)),
        format!("--latency={}ms", spec.latency_ms),
    ]
}

/// Node names never legitimately contain quotes; strip them so a hostile
/// name can't break out of the SPA-JSON string.
fn escape(s: &str) -> String {
    s.chars().filter(|c| *c != '"' && *c != '\\').collect()
}

/// A real `pw-loopback` child process.
pub struct PwLoopback {
    spec: LoopbackSpec,
    child: Child,
    exited: bool,
}

impl PwLoopback {
    pub fn spawn(program: &str, spec: &LoopbackSpec) -> Result<Self> {
        let args = loopback_args(spec);
        tracing::info!(capture = %spec.capture, playback = %spec.playback, "starting {program} {}", args.join(" "));

        let mut child = Command::new(program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| spawn_error(program, e))?;

        if let Some(stderr) = child.stderr.take() {
            let target = spec.playback.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::warn!(playback = %target, "pw-loopback: {line}");
                }
            });
        }

        Ok(Self { spec: spec.clone(), child, exited: false })
    }
}

#[async_trait]
impl LoopbackProcess for PwLoopback {
    fn spec(&self) -> &LoopbackSpec {
        &self.spec
    }

    fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    fn is_running(&mut self) -> bool {
        if self.exited {
            return false;
        }
        match self.child.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => {
                tracing::warn!(playback = %self.spec.playback, %status, "pw-loopback exited");
                self.exited = true;
                false
            }
            Err(e) => {
                tracing::warn!(playback = %self.spec.playback, "pw-loopback wait failed: {e}");
                self.exited = true;
                false
            }
        }
    }

    async fn stop(&mut self) {
        if self.exited {
            return;
        }
        tracing::info!(playback = %self.spec.playback, pid = ?self.pid(), "stopping pw-loopback");
        terminate(&mut self.child).await;
        self.exited = true;
    }
}

/// SIGTERM, wait a bit, then SIGKILL.
pub(crate) async fn terminate(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // SAFETY: plain kill(2) on a pid we own.
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
        if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_ok() {
            return;
        }
    }
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_expected_arguments() {
        let spec = LoopbackSpec {
            capture: "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo"
                .into(),
            playback: "raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.42.7000".into(),
            latency_ms: 60,
        };
        assert_eq!(
            loopback_args(&spec),
            vec![
                r#"--capture-props=node.target="alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo""#,
                r#"--playback-props=node.target="raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.42.7000""#,
                "--latency=60ms",
            ]
        );
    }

    #[test]
    fn strips_quotes_from_names() {
        let spec = LoopbackSpec { capture: r#"a" evil="1"#.into(), playback: "b".into(), latency_ms: 10 };
        assert_eq!(loopback_args(&spec)[0], r#"--capture-props=node.target="a evil=1""#);
    }
}
