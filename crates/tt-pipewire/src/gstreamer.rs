//! Icecast2 source client: a `gst-launch-1.0` pipeline that captures a
//! PipeWire node, encodes MP3 and sends it to an Icecast server.

use std::process::Stdio;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};

use crate::command::spawn_error;
use crate::error::Result;
use crate::loopback::terminate;
use crate::types::IcecastSpec;

/// A running Icecast source stream.
#[async_trait]
pub trait IcecastProcess: Send + Sync {
    /// OS process id, if there is one.
    fn pid(&self) -> Option<u32>;
    /// `false` once the stream has ended (server unreachable, wrong password, ...).
    fn is_running(&mut self) -> bool;
    /// The most recent error the encoder reported, if any.
    fn last_error(&self) -> Option<String>;
    /// Stop streaming and wait for the process to go away.
    async fn stop(&mut self);
}

/// Build the argument list for `gst-launch-1.0`, equivalent to:
///
/// ```text
/// gst-launch-1.0 pipewiresrc target-object="<capture>" ! audioconvert ! audioresample !
///   audio/x-raw,rate=48000,channels=2 ! lamemp3enc cbr=true bitrate=<kbps> !
///   shout2send ip="<host>" port=<port> password="<password>" mount="<mount>"
/// ```
///
/// Every value goes in its own argument and string values are quoted, so
/// spaces, `!` or quotes in a password can't change the pipeline.
pub fn icecast_args(spec: &IcecastSpec) -> Vec<String> {
    vec![
        "pipewiresrc".into(),
        format!("target-object={}", quote(&spec.capture)),
        "!".into(),
        "audioconvert".into(),
        "!".into(),
        "audioresample".into(),
        "!".into(),
        "audio/x-raw,rate=48000,channels=2".into(),
        "!".into(),
        "lamemp3enc".into(),
        "cbr=true".into(),
        format!("bitrate={}", spec.bitrate_kbps),
        "!".into(),
        "shout2send".into(),
        format!("ip={}", quote(&spec.host)),
        format!("port={}", spec.port),
        format!("password={}", quote(&spec.password)),
        format!("mount={}", quote(&spec.mount)),
    ]
}

/// `"value"` with `\` and `"` escaped, as understood by gst-launch.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The arguments with the password masked, for logs.
fn redacted(args: &[String]) -> String {
    args.iter()
        .map(|a| if a.starts_with("password=") { "password=***" } else { a.as_str() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Pull a readable message out of a gst-launch output line, e.g.
/// `ERROR: from element /GstPipeline:pipeline0/GstShout2send:shout2send0: Could not connect to server.`
pub fn parse_gst_error(line: &str) -> Option<String> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix("ERROR: from element ") {
        let msg = rest.split_once(": ").map_or(rest, |(_, m)| m);
        return Some(msg.trim().to_string());
    }
    if let Some(rest) = line.strip_prefix("WARNING: erroneous pipeline: ") {
        return Some(format!("invalid pipeline: {}", rest.trim()));
    }
    if line.contains("libshout error") || line.starts_with("ERROR:") {
        return Some(line.to_string());
    }
    None
}

/// A real `gst-launch-1.0` child process.
pub struct GstIcecast {
    child: Child,
    exited: bool,
    error: Arc<Mutex<Option<String>>>,
}

impl GstIcecast {
    pub fn spawn(program: &str, spec: &IcecastSpec) -> Result<Self> {
        let args = icecast_args(spec);
        tracing::info!(capture = %spec.capture, "starting {program} {}", redacted(&args));

        let mut child = Command::new(program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| spawn_error(program, e))?;

        let error = Arc::new(Mutex::new(None));
        if let Some(out) = child.stdout.take() {
            tokio::spawn(follow(out, error.clone()));
        }
        if let Some(err) = child.stderr.take() {
            tokio::spawn(follow(err, error.clone()));
        }
        Ok(Self { child, exited: false, error })
    }
}

/// Log the encoder's output and remember the first error message of a run.
async fn follow(stream: impl AsyncRead + Unpin, error: Arc<Mutex<Option<String>>>) {
    let mut lines = BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        match parse_gst_error(&line) {
            Some(msg) => {
                tracing::warn!("gst-launch: {line}");
                let mut slot = error.lock().unwrap();
                if slot.is_none() {
                    *slot = Some(msg);
                }
            }
            None => tracing::debug!("gst-launch: {line}"),
        }
    }
}

#[async_trait]
impl IcecastProcess for GstIcecast {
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
                tracing::warn!(%status, "gst-launch-1.0 exited");
                self.exited = true;
                let mut slot = self.error.lock().unwrap();
                if slot.is_none() {
                    *slot = Some(format!("gst-launch-1.0 exited ({status})"));
                }
                false
            }
            Err(e) => {
                tracing::warn!("gst-launch-1.0 wait failed: {e}");
                self.exited = true;
                false
            }
        }
    }

    fn last_error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    async fn stop(&mut self) {
        if self.exited {
            return;
        }
        tracing::info!(pid = ?self.pid(), "stopping gst-launch-1.0");
        terminate(&mut self.child).await;
        self.exited = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(password: &str) -> IcecastSpec {
        IcecastSpec {
            capture: "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo"
                .into(),
            host: "127.0.0.1".into(),
            port: 8000,
            mount: "/listen".into(),
            password: password.into(),
            bitrate_kbps: 320,
        }
    }

    #[test]
    fn builds_the_tested_pipeline() {
        let args = icecast_args(&spec("PASSWORD")).join(" ");
        assert_eq!(
            args,
            r#"pipewiresrc target-object="alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo" ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 ! lamemp3enc cbr=true bitrate=320 ! shout2send ip="127.0.0.1" port=8000 password="PASSWORD" mount="/listen""#
        );
    }

    #[test]
    fn quotes_awkward_passwords_and_hides_them_in_logs() {
        let args = icecast_args(&spec(r#"a b!c"d\e"#));
        assert!(args.contains(&r#"password="a b!c\"d\\e""#.to_string()));
        assert!(!redacted(&args).contains("a b!c"));
        assert!(redacted(&args).contains("password=***"));
        assert!(!format!("{:?}", spec("secret")).contains("secret"));
    }

    #[test]
    fn extracts_error_messages() {
        assert_eq!(
            parse_gst_error(
                "ERROR: from element /GstPipeline:pipeline0/GstShout2send:shout2send0: Could not connect to server."
            )
            .as_deref(),
            Some("Could not connect to server.")
        );
        assert_eq!(
            parse_gst_error(r#"WARNING: erroneous pipeline: no element "shout2send""#).as_deref(),
            Some(r#"invalid pipeline: no element "shout2send""#)
        );
        assert_eq!(parse_gst_error("Setting pipeline to PLAYING ..."), None);
    }
}
