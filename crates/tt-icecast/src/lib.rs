//! # tt-icecast
//!
//! Streams the turntable input to an Icecast2 server.
//!
//! The encoder itself is a `gst-launch-1.0` pipeline started through the
//! [`AudioBackend`] (`pipewiresrc ! … ! lamemp3enc ! shout2send`). This crate
//! decides *when* it runs and supervises it:
//!
//! * it runs while **streaming is on** and Icecast is enabled, whether or not a
//!   record is playing, so listeners stay connected between sides;
//! * it never starts while the input is missing from the audio graph, so
//!   `pipewiresrc` can't fall back to another microphone;
//! * if the encoder exits (server down, wrong password, ...) it is restarted
//!   with a growing back-off and the error is reported in [`IcecastStatus`];
//! * changed settings restart it with the new ones.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::time::Instant;
use tt_config::IcecastSettings;
use tt_pipewire::{AudioBackend, IcecastProcess, IcecastSpec};

const BACKOFF: Duration = Duration::from_secs(3);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// A stream that survives this long counts as connected.
const CONNECT_GRACE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IcecastState {
    /// Icecast is switched off in the settings.
    Disabled,
    /// Enabled, but streaming is switched off.
    Standby,
    /// The encoder just started and is connecting to the server.
    Connecting,
    /// Sending audio to the server.
    Streaming,
    /// Can't stream: see `error`. Retried automatically where that can help.
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IcecastStatus {
    pub enabled: bool,
    pub state: IcecastState,
    /// Why it isn't streaming (missing password, server unreachable, ...).
    pub error: Option<String>,
    pub pid: Option<u32>,
    /// Unix time (ms) the current stream started.
    pub started_at: Option<u64>,
    pub restarts: u32,
    /// Seconds until the next attempt, while waiting to retry.
    pub retry_in_secs: Option<u64>,
}

/// What the watcher wants from the Icecast stream right now.
#[derive(Debug, Clone, PartialEq)]
pub enum Desired {
    /// Icecast is disabled in the settings.
    Disabled,
    /// Streaming is switched off.
    Standby,
    /// Should run, but can't: a setting or the input is missing.
    Blocked(String),
    /// Stream with these parameters.
    Run(IcecastSpec),
}

impl Desired {
    /// Decide from the settings, the streaming switch and the input.
    /// `input_present` says whether `input` exists in the audio graph right now.
    pub fn from_config(
        settings: &IcecastSettings,
        streaming_enabled: bool,
        input: Option<&str>,
        input_present: bool,
    ) -> Self {
        if !settings.enabled {
            return Desired::Disabled;
        }
        if !streaming_enabled {
            return Desired::Standby;
        }
        let Some(input) = input else {
            return Desired::Blocked("No input selected".into());
        };
        if !input_present {
            return Desired::Blocked("The input is not available".into());
        }
        if settings.password.is_empty() {
            return Desired::Blocked("Set the Icecast source password in Settings".into());
        }
        Desired::Run(IcecastSpec {
            capture: input.to_string(),
            host: settings.host.clone(),
            port: settings.port,
            mount: settings.mount.clone(),
            password: settings.password.clone(),
            bitrate_kbps: settings.bitrate_kbps,
        })
    }
}

/// Runs and supervises the Icecast source stream.
pub struct IcecastStreamer {
    backend: Arc<dyn AudioBackend>,
    desired: Desired,
    process: Option<Box<dyn IcecastProcess>>,
    /// The spec the current process (or the last failed one) was started with.
    spec: Option<IcecastSpec>,
    started: Option<(SystemTime, Instant)>,
    retry_at: Instant,
    restarts: u32,
    error: Option<String>,
}

impl IcecastStreamer {
    pub fn new(backend: Arc<dyn AudioBackend>) -> Self {
        Self {
            backend,
            desired: Desired::Disabled,
            process: None,
            spec: None,
            started: None,
            retry_at: Instant::now(),
            restarts: 0,
            error: None,
        }
    }

    /// Bring the stream in line with `desired`. Call this regularly (the
    /// watcher does every 250 ms); it also notices a crashed encoder.
    pub async fn reconcile(&mut self, desired: Desired, now: Instant) {
        let spec = match &desired {
            Desired::Run(spec) => spec.clone(),
            _ => {
                self.stop().await;
                self.desired = desired;
                return;
            }
        };
        self.desired = desired;

        // New settings or input: restart right away with a clean slate.
        if self.spec.as_ref() != Some(&spec) {
            self.stop().await;
            self.spec = Some(spec.clone());
        }

        if let Some(p) = self.process.as_mut() {
            if p.is_running() {
                // Connected long enough: forget earlier failures.
                if self.started.is_some_and(|(_, at)| now.duration_since(at) >= CONNECT_GRACE) {
                    self.restarts = 0;
                    self.error = None;
                }
                return;
            }
            let error = p.last_error().unwrap_or_else(|| "the Icecast encoder stopped".into());
            tracing::warn!("icecast stream ended: {error}");
            self.process = None;
            self.started = None;
            self.restarts += 1;
            self.retry_at = now + (BACKOFF * self.restarts).min(BACKOFF_MAX);
            self.error = Some(error);
        }
        if now < self.retry_at {
            return;
        }

        match self.backend.spawn_icecast(&spec).await {
            Ok(p) => {
                tracing::info!(host = %spec.host, port = spec.port, mount = %spec.mount, "icecast stream started");
                self.process = Some(p);
                self.started = Some((SystemTime::now(), now));
            }
            Err(e) => {
                tracing::warn!("could not start the icecast stream: {e}");
                self.restarts += 1;
                self.retry_at = now + (BACKOFF * self.restarts).min(BACKOFF_MAX);
                self.error = Some(e.to_string());
            }
        }
    }

    /// Stop the stream (streaming switched off, settings changed, shutdown).
    pub async fn stop(&mut self) {
        if let Some(mut p) = self.process.take() {
            p.stop().await;
            tracing::info!("icecast stream stopped");
        }
        self.spec = None;
        self.started = None;
        self.restarts = 0;
        self.error = None;
        self.retry_at = Instant::now();
    }

    pub fn is_streaming(&self) -> bool {
        self.process.is_some()
    }

    pub fn status(&self, now: Instant) -> IcecastStatus {
        let mut status = IcecastStatus {
            enabled: !matches!(self.desired, Desired::Disabled),
            state: IcecastState::Disabled,
            error: None,
            pid: self.process.as_ref().and_then(|p| p.pid()),
            started_at: self.started.map(|(t, _)| unix_ms(t)),
            restarts: self.restarts,
            retry_in_secs: None,
        };
        match &self.desired {
            Desired::Disabled => {}
            Desired::Standby => status.state = IcecastState::Standby,
            Desired::Blocked(why) => {
                status.state = IcecastState::Error;
                status.error = Some(why.clone());
            }
            Desired::Run(_) => match self.started {
                Some((_, at)) if now.duration_since(at) < CONNECT_GRACE => {
                    status.state = IcecastState::Connecting;
                    status.error = self.error.clone();
                }
                Some(_) => status.state = IcecastState::Streaming,
                None if self.error.is_some() => {
                    status.state = IcecastState::Error;
                    status.error = self.error.clone();
                    status.retry_in_secs = Some(self.retry_at.saturating_duration_since(now).as_secs() + 1);
                }
                None => status.state = IcecastState::Connecting,
            },
        }
        status
    }
}

fn unix_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tt_pipewire::mock::MOCK_WRONG_PASSWORD;
    use tt_pipewire::MockBackend;

    const INPUT: &str = "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo";

    fn settings(password: &str) -> IcecastSettings {
        IcecastSettings { enabled: true, password: password.into(), ..Default::default() }
    }

    #[test]
    fn decides_from_switch_settings_and_input() {
        let s = settings("hackme");
        assert_eq!(
            Desired::from_config(&IcecastSettings::default(), true, Some(INPUT), true),
            Desired::Disabled
        );
        assert_eq!(Desired::from_config(&s, false, Some(INPUT), true), Desired::Standby);
        assert!(matches!(Desired::from_config(&s, true, None, false), Desired::Blocked(_)));
        assert!(matches!(Desired::from_config(&s, true, Some(INPUT), false), Desired::Blocked(_)));
        assert!(matches!(Desired::from_config(&settings(""), true, Some(INPUT), true), Desired::Blocked(_)));
        let Desired::Run(spec) = Desired::from_config(&s, true, Some(INPUT), true) else { panic!() };
        assert_eq!((spec.capture.as_str(), spec.mount.as_str(), spec.bitrate_kbps), (INPUT, "/listen", 320));
    }

    async fn tick(s: &mut IcecastStreamer, settings: &IcecastSettings, on: bool, secs: f32) {
        let end = Instant::now() + Duration::from_secs_f32(secs);
        while Instant::now() < end {
            s.reconcile(Desired::from_config(settings, on, Some(INPUT), true), Instant::now()).await;
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn follows_the_streaming_switch() {
        let mut s = IcecastStreamer::new(Arc::new(MockBackend::default()));
        let cfg = settings("hackme");

        tick(&mut s, &cfg, true, 0.5).await;
        assert_eq!(s.status(Instant::now()).state, IcecastState::Connecting);
        tick(&mut s, &cfg, true, 4.0).await;
        assert_eq!(s.status(Instant::now()).state, IcecastState::Streaming);

        tick(&mut s, &cfg, false, 0.5).await;
        assert!(!s.is_streaming());
        assert_eq!(s.status(Instant::now()).state, IcecastState::Standby);
    }

    #[tokio::test(start_paused = true)]
    async fn reports_and_retries_failures() {
        let mut s = IcecastStreamer::new(Arc::new(MockBackend::default()));
        tick(&mut s, &settings(MOCK_WRONG_PASSWORD), true, 1.6).await;
        let st = s.status(Instant::now());
        assert_eq!(st.state, IcecastState::Error, "{st:?}");
        assert!(st.error.unwrap().contains("Could not connect"));
        assert_eq!(st.restarts, 1);
        assert!(st.retry_in_secs.is_some());

        // Fixing the password restarts immediately and clears the error.
        tick(&mut s, &settings("hackme"), true, 4.0).await;
        let st = s.status(Instant::now());
        assert_eq!(st.state, IcecastState::Streaming);
        assert_eq!((st.error, st.restarts), (None, 0));
    }
}
