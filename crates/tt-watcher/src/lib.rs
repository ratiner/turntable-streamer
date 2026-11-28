//! # tt-watcher
//!
//! Background task that
//!
//! 1. meters the configured input,
//! 2. decides whether a record is playing ([`SignalDetector`]),
//! 3. starts one `pw-loopback` per configured output while it is, and
//! 4. stops every loopback it started once the input has been silent for
//!    `silence_timeout_secs`.
//!
//! It reacts to configuration changes immediately and restarts crashed
//! loopbacks with a back-off. Its state is published as a [`Status`] through a
//! `watch` channel.

mod detector;
mod nodes;
mod status;
mod volumes;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tt_config::{same_device, Config};
use tt_icecast::{Desired, IcecastState, IcecastStreamer};
use tt_pipewire::{AudioBackend, Direction, LevelMeter, LevelReading, LoopbackProcess, LoopbackSpec};

pub use detector::SignalDetector;
pub use nodes::{NodeFeed, NodeSnapshot, NODE_SCAN_INTERVAL};
use status::unix_ms;
pub use status::{LoopbackStatus, Status, StreamState};
pub use volumes::spawn_volume_keeper;

const TICK: Duration = Duration::from_millis(250);
const METER_RETRY: Duration = Duration::from_secs(3);
/// Restart the meter if it stays silent (no readings at all) this long.
const METER_STALL: Duration = Duration::from_secs(5);
const LOOPBACK_BACKOFF: Duration = Duration::from_secs(2);
const LOOPBACK_BACKOFF_MAX: Duration = Duration::from_secs(30);

/// Handle to the running watcher task.
pub struct WatcherHandle {
    status: watch::Receiver<Status>,
    shutdown: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl WatcherHandle {
    pub fn status(&self) -> watch::Receiver<Status> {
        self.status.clone()
    }

    /// Stop the watcher and every loopback it started.
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        let _ = (&mut self.task).await;
    }
}

/// Start the watcher.
///
/// `nodes` is the live view of the audio graph ([`NodeFeed::subscribe`]): loopbacks
/// are only started for selected outputs that currently exist.
pub fn spawn(
    backend: Arc<dyn AudioBackend>,
    config: watch::Receiver<Config>,
    nodes: watch::Receiver<NodeSnapshot>,
) -> WatcherHandle {
    let cfg = config.borrow().clone();
    let engine = Engine::new(backend, cfg, nodes);
    let (status_tx, status_rx) = watch::channel(engine.snapshot(Instant::now()));
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let task = tokio::spawn(engine.run(config, status_tx, shutdown_rx));
    WatcherHandle { status: status_rx, shutdown: Some(shutdown_tx), task }
}

/// One output route and its `pw-loopback` process.
struct Route {
    process: Option<Box<dyn LoopbackProcess>>,
    started_at: Option<SystemTime>,
    retry_at: Instant,
    restarts: u32,
    error: Option<String>,
}

impl Route {
    fn new(now: Instant) -> Self {
        Self { process: None, started_at: None, retry_at: now, restarts: 0, error: None }
    }

    fn fail(&mut self, now: Instant, error: String) {
        self.process = None;
        self.started_at = None;
        self.restarts += 1;
        let backoff = (LOOPBACK_BACKOFF * self.restarts).min(LOOPBACK_BACKOFF_MAX);
        self.retry_at = now + backoff;
        self.error = Some(error);
    }
}

struct Engine {
    backend: Arc<dyn AudioBackend>,
    config: Config,
    meter: Option<LevelMeter>,
    /// The node name the meter is recording from.
    meter_target: Option<String>,
    /// The capture node name the running loopbacks use.
    route_capture: Option<String>,
    meter_retry_at: Instant,
    meter_error: Option<String>,
    last_reading: Option<(LevelReading, Instant)>,
    detector: SignalDetector,
    routes: BTreeMap<String, Route>,
    icecast: IcecastStreamer,
    streaming_since: Option<SystemTime>,
    /// Live audio graph – which outputs exist right now.
    nodes: watch::Receiver<NodeSnapshot>,
}

impl Engine {
    fn new(backend: Arc<dyn AudioBackend>, config: Config, nodes: watch::Receiver<NodeSnapshot>) -> Self {
        Self {
            detector: SignalDetector::new(&config.watcher),
            icecast: IcecastStreamer::new(backend.clone()),
            backend,
            config,
            meter: None,
            meter_target: None,
            route_capture: None,
            meter_retry_at: Instant::now(),
            meter_error: None,
            last_reading: None,
            routes: BTreeMap::new(),
            streaming_since: None,
            nodes,
        }
    }

    async fn run(
        mut self,
        mut config_rx: watch::Receiver<Config>,
        status_tx: watch::Sender<Status>,
        mut shutdown: oneshot::Receiver<()>,
    ) {
        tracing::info!(backend = self.backend.name(), "input watcher started");
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                changed = config_rx.changed() => {
                    if changed.is_err() { break; }
                    let cfg = config_rx.borrow_and_update().clone();
                    self.apply_config(cfg).await;
                }
                reading = next_reading(&mut self.meter) => match reading {
                    Some(r) => {
                        let now = Instant::now();
                        self.last_reading = Some((r, now));
                        self.detector.feed(&r, now);
                    }
                    None => {
                        tracing::warn!("level meter stopped, restarting in {METER_RETRY:?}");
                        self.meter = None;
                        self.last_reading = None;
                        self.meter_error = Some("level meter stopped unexpectedly".into());
                        self.meter_retry_at = Instant::now() + METER_RETRY;
                    }
                },
                _ = tick.tick() => {}
            }

            let now = Instant::now();
            self.ensure_meter(now).await;
            self.detector.update(now);
            self.reconcile(now).await;
            self.reconcile_icecast(now).await;
            status_tx.send_replace(self.snapshot(now));
        }

        tracing::info!("input watcher stopping");
        self.stop_all().await;
        self.icecast.stop().await;
        status_tx.send_replace(self.snapshot(Instant::now()));
    }

    async fn apply_config(&mut self, cfg: Config) {
        let input_changed = cfg.input != self.config.input;
        let latency_changed = cfg.watcher.latency_ms != self.config.watcher.latency_ms;

        if input_changed {
            tracing::info!(input = ?cfg.input, "input changed");
            self.meter = None;
            self.last_reading = None;
            self.meter_error = None;
            self.meter_retry_at = Instant::now();
            self.detector.reset();
        }
        if input_changed || latency_changed {
            // Every route depends on the capture node and latency: rebuild them.
            self.stop_all().await;
        }
        self.detector.apply(&cfg.watcher);
        self.config = cfg;
    }

    /// The current `node.name` of the selected input, if it is in the graph.
    /// Settings store a [`device_key`]; the live name may carry an address.
    fn live_input(&self) -> Option<String> {
        let key = self.config.input.as_deref()?;
        let snap = self.nodes.borrow();
        snap.nodes
            .iter()
            .find(|n| n.direction == Direction::Input && same_device(&n.name, key))
            .map(|n| n.name.clone())
    }

    /// What to capture from: the live input, or the saved name while the graph
    /// hasn't been scanned / the device is absent.
    fn capture_target(&self) -> Option<String> {
        self.live_input().or_else(|| self.config.input.clone())
    }

    async fn ensure_meter(&mut self, now: Instant) {
        let Some(input) = self.capture_target() else {
            self.meter = None;
            self.meter_target = None;
            return;
        };

        if self.meter.is_some() && self.meter_target.as_ref() != Some(&input) {
            tracing::info!(input, "input device renamed, restarting level meter");
            self.meter = None;
            self.last_reading = None;
            self.meter_retry_at = now;
        }
        if self.meter.is_some() {
            let stalled = self.last_reading.is_some_and(|(_, at)| now.duration_since(at) > METER_STALL);
            if !stalled {
                return;
            }
            tracing::warn!("level meter stalled, restarting");
            self.meter = None;
            self.last_reading = None;
        }
        if now < self.meter_retry_at {
            return;
        }

        match self.backend.spawn_level_meter(&input).await {
            Ok(meter) => {
                self.meter = Some(meter);
                self.meter_target = Some(input);
                self.meter_error = None;
                // Give it a grace period before the stall check kicks in.
                self.last_reading = Some((LevelReading::SILENT, now));
            }
            Err(e) => {
                tracing::warn!("could not start level meter: {e}");
                self.meter_error = Some(e.to_string());
                self.meter_retry_at = now + METER_RETRY;
            }
        }
    }

    /// The outputs that should currently have a running loopback.
    fn desired_outputs(&self) -> Vec<String> {
        let cfg = &self.config;
        match &cfg.input {
            Some(input) if cfg.streaming_enabled && self.detector.present() => {
                // Never start a loopback to a target that isn't there: PipeWire
                // could link it to the default sink instead.
                let mut outs: Vec<String> =
                    self.available_outputs().into_iter().filter(|o| !same_device(o, input)).collect();
                outs.sort();
                outs.dedup();
                outs
            }
            _ => Vec::new(),
        }
    }

    /// Current `node.name`s of the selected outputs that exist in the audio
    /// graph right now. Matched by [`device_key`], so an AirPlay speaker that
    /// came back with a new IP address is found under its new name.
    fn available_outputs(&self) -> Vec<String> {
        let snap = self.nodes.borrow();
        snap.nodes
            .iter()
            .filter(|n| n.direction == Direction::Output)
            .filter(|n| self.config.outputs.iter().any(|o| same_device(o, &n.name)))
            .map(|n| n.name.clone())
            .collect()
    }

    async fn reconcile(&mut self, now: Instant) {
        let desired = self.desired_outputs();

        // The input came back under another name: every route needs the new one.
        let capture = self.capture_target();
        if !self.routes.is_empty() && self.route_capture != capture {
            self.stop_all().await;
        }
        self.route_capture = capture.clone();

        // Stop routes that are no longer wanted.
        let unwanted: Vec<String> = self.routes.keys().filter(|k| !desired.contains(k)).cloned().collect();
        for output in unwanted {
            if let Some(mut route) = self.routes.remove(&output) {
                if let Some(mut p) = route.process.take() {
                    p.stop().await;
                }
            }
        }

        // Start / supervise wanted ones.
        let Some(capture) = capture else { return };
        for output in &desired {
            let route = self.routes.entry(output.clone()).or_insert_with(|| Route::new(now));

            if let Some(p) = route.process.as_mut() {
                if p.is_running() {
                    continue;
                }
                tracing::warn!(output, "loopback exited unexpectedly");
                route.fail(now, "pw-loopback exited unexpectedly".into());
            }
            if now < route.retry_at {
                continue;
            }

            let spec = LoopbackSpec {
                capture: capture.clone(),
                playback: output.clone(),
                latency_ms: self.config.watcher.latency_ms,
            };
            match self.backend.spawn_loopback(&spec).await {
                Ok(p) => {
                    route.process = Some(p);
                    route.started_at = Some(SystemTime::now());
                    route.error = None;
                }
                Err(e) => {
                    tracing::warn!(output, "could not start loopback: {e}");
                    route.fail(now, e.to_string());
                }
            }
        }

        let active = !desired.is_empty();
        match (active, self.streaming_since.is_some()) {
            (true, false) => self.streaming_since = Some(SystemTime::now()),
            (false, true) => self.streaming_since = None,
            _ => {}
        }
    }

    /// Icecast follows the streaming switch (not the signal), so listeners stay
    /// connected between records.
    async fn reconcile_icecast(&mut self, now: Instant) {
        let live = self.live_input();
        let capture = live.clone().or_else(|| self.config.input.clone());
        let cfg = &self.config;
        let desired =
            Desired::from_config(&cfg.icecast, cfg.streaming_enabled, capture.as_deref(), live.is_some());
        self.icecast.reconcile(desired, now).await;
    }

    async fn stop_all(&mut self) {
        for (_, mut route) in std::mem::take(&mut self.routes) {
            if let Some(mut p) = route.process.take() {
                p.stop().await;
            }
        }
        self.streaming_since = None;
    }

    fn snapshot(&self, now: Instant) -> Status {
        let cfg = &self.config;
        let loopbacks: Vec<LoopbackStatus> = self
            .routes
            .iter()
            .map(|(output, r)| LoopbackStatus {
                output: output.clone(),
                running: r.process.is_some(),
                pid: r.process.as_ref().and_then(|p| p.pid()),
                started_at: r.started_at.map(unix_ms),
                restarts: r.restarts,
                error: r.error.clone(),
            })
            .collect();

        let signal = self.detector.present();
        let icecast = self.icecast.status(now);
        // Icecast counts as a destination: with it enabled, having no (available)
        // outputs doesn't make the whole thing "disabled".
        let icecast_on = cfg.icecast.enabled;
        let (state, reason) = if !cfg.streaming_enabled {
            (StreamState::Disabled, "Streaming is disabled".to_string())
        } else if cfg.input.is_none() {
            (StreamState::Disabled, "No input selected".to_string())
        } else if cfg.outputs.is_empty() && !icecast_on {
            (StreamState::Disabled, "No outputs selected".to_string())
        } else if self.available_outputs().is_empty() && !icecast_on {
            (StreamState::Disabled, "None of the selected outputs are available".to_string())
        } else if signal {
            let mut targets = Vec::new();
            if !loopbacks.is_empty() {
                let running = loopbacks.iter().filter(|l| l.running).count();
                targets.push(if running == loopbacks.len() {
                    format!("{running} output(s)")
                } else {
                    format!("{running} of {} output(s)", loopbacks.len())
                });
            }
            if matches!(icecast.state, IcecastState::Streaming | IcecastState::Connecting) {
                targets.push("Icecast".to_string());
            }
            let reason = if targets.is_empty() {
                "Audio detected, but nothing is receiving it".to_string()
            } else {
                format!("Streaming to {}", targets.join(" and "))
            };
            (StreamState::Streaming, reason)
        } else if let Some(err) = &self.meter_error {
            (StreamState::NoSignal, format!("Input meter unavailable: {err}"))
        } else {
            (StreamState::NoSignal, "No audio on input".to_string())
        };

        Status {
            state,
            reason,
            input: cfg.input.clone(),
            outputs: cfg.outputs.clone(),
            signal_present: signal,
            level: self.meter.as_ref().and(self.last_reading.map(|(r, _)| r)),
            threshold_db: cfg.watcher.threshold_db,
            meter_running: self.meter.is_some(),
            meter_error: self.meter_error.clone(),
            silent_secs: self.detector.silent_for(now).map(|d| d.as_secs_f32()),
            silence_timeout_secs: cfg.watcher.silence_timeout_secs,
            streaming_since: self.streaming_since.map(unix_ms),
            loopbacks,
            icecast,
            updated_at: unix_ms(SystemTime::now()),
        }
    }
}

async fn next_reading(meter: &mut Option<LevelMeter>) -> Option<LevelReading> {
    match meter {
        Some(m) => m.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tt_pipewire::mock::{MockBackend, MockSignal};

    fn config() -> Config {
        let mut c = Config {
            input: Some(
                "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo".into(),
            ),
            outputs: vec![SONOS.into(), KITCHEN.into(), OFFLINE.into()],
            ..Default::default()
        };
        c.watcher.silence_timeout_secs = 2;
        c.watcher.attack_ms = 300;
        c
    }

    const SONOS: &str = "raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.42.7000";
    const KITCHEN: &str = "raop_sink.Sonos-5CAAFD000001.local.192.168.1.43.7000";
    const OFFLINE: &str = "raop_sink.sleeping-speaker";

    fn start(backend: Arc<MockBackend>, cfg_rx: watch::Receiver<Config>) -> WatcherHandle {
        let feed = NodeFeed::spawn(backend.clone(), Duration::from_secs(2));
        spawn(backend, cfg_rx, feed.subscribe())
    }

    async fn wait(secs: f32) {
        tokio::time::sleep(Duration::from_secs_f32(secs)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn starts_and_stops_loopbacks_with_the_signal() {
        let backend = Arc::new(MockBackend::new(MockSignal {
            playing: Duration::from_secs(3),
            silent: Duration::from_secs(60),
        }));
        let (cfg_tx, cfg_rx) = watch::channel(config());
        let handle = start(backend, cfg_rx);
        let status = handle.status();

        wait(1.5).await;
        let s = status.borrow().clone();
        assert_eq!(s.state, StreamState::Streaming, "{s:?}");
        assert_eq!(s.loopbacks.len(), 2, "the offline output gets no loopback");
        assert!(s.loopbacks.iter().all(|l| l.output != OFFLINE));
        assert!(s.loopbacks.iter().all(|l| l.running));

        // Output list changes while streaming are applied live.
        cfg_tx.send_modify(|c| c.outputs.retain(|o| o == SONOS));
        wait(0.5).await;
        assert_eq!(status.borrow().loopbacks.len(), 1);

        // Music stops at 3 s, timeout is 2 s → idle by ~5.5 s.
        wait(4.0).await;
        let s = status.borrow().clone();
        assert_eq!(s.state, StreamState::NoSignal, "{s:?}");
        assert!(s.loopbacks.is_empty());

        handle.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn disabling_streaming_stops_everything() {
        let backend = Arc::new(MockBackend::new(MockSignal {
            playing: Duration::from_secs(600),
            silent: Duration::from_secs(1),
        }));
        let (cfg_tx, cfg_rx) = watch::channel(config());
        let handle = start(backend, cfg_rx);
        let status = handle.status();

        wait(1.0).await;
        assert_eq!(status.borrow().state, StreamState::Streaming);

        cfg_tx.send_modify(|c| c.streaming_enabled = false);
        wait(0.5).await;
        let s = status.borrow().clone();
        assert_eq!(s.state, StreamState::Disabled);
        assert!(s.loopbacks.is_empty());
        assert!(s.level.is_some(), "meter keeps running so the UI can show levels");

        handle.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn speaker_with_a_new_ip_address_keeps_playing_and_its_volume() {
        let backend = Arc::new(MockBackend::new(MockSignal {
            playing: Duration::from_secs(600),
            silent: Duration::from_secs(1),
        }));
        // Saved the way an older version did: full name including the old address.
        let mut cfg = config();
        cfg.outputs = vec![SONOS.into()];
        cfg.volumes.insert(SONOS.into(), tt_config::NodeVolume { volume: Some(0.12), muted: None });
        cfg.sanitize(); // what loading settings.json does
        assert_eq!(cfg.outputs, vec!["raop_sink.Sonos-5E8D2A7C91B3.local".to_string()]);

        let (_cfg_tx, cfg_rx) = watch::channel(cfg);
        let feed = NodeFeed::spawn(backend.clone(), Duration::from_secs(2));
        let handle = spawn(backend.clone(), cfg_rx.clone(), feed.subscribe());
        let keeper = spawn_volume_keeper(backend.clone(), feed.clone(), cfg_rx);
        let status = handle.status();

        wait(1.0).await;
        let s = status.borrow().clone();
        assert_eq!(s.state, StreamState::Streaming, "{s:?}");
        assert_eq!(s.loopbacks.iter().map(|l| l.output.as_str()).collect::<Vec<_>>(), vec![SONOS]);
        assert_eq!(backend.node(57).await.unwrap().volume, Some(0.12));

        // DHCP hands the speaker a new address: PipeWire re-creates the sink.
        let moved = "raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.88.7000";
        backend.replace_node(57, 157, moved);
        wait(3.0).await;

        let s = status.borrow().clone();
        assert_eq!(s.state, StreamState::Streaming, "{s:?}");
        assert_eq!(s.loopbacks.iter().map(|l| l.output.as_str()).collect::<Vec<_>>(), vec![moved]);
        assert!(s.loopbacks[0].running);
        assert_eq!(backend.node(157).await.unwrap().volume, Some(0.12), "saved volume re-applied");

        keeper.abort();
        handle.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn icecast_follows_the_streaming_switch_not_the_signal() {
        let backend = Arc::new(MockBackend::new(MockSignal {
            playing: Duration::from_secs(1),
            silent: Duration::from_secs(600),
        }));
        let mut cfg = config();
        cfg.outputs.clear(); // Icecast alone is enough to stream.
        cfg.icecast.enabled = true;
        cfg.icecast.password = "hackme".into();
        let (cfg_tx, cfg_rx) = watch::channel(cfg);
        let handle = start(backend, cfg_rx);
        let status = handle.status();

        wait(1.0).await;
        let s = status.borrow().clone();
        assert_eq!(s.state, StreamState::Streaming, "{s:?}");
        assert_eq!(s.reason, "Streaming to Icecast");

        // The record ends; Icecast keeps going while the switch is on.
        wait(5.0).await;
        let s = status.borrow().clone();
        assert_eq!(s.state, StreamState::NoSignal, "{s:?}");
        assert_eq!(s.icecast.state, IcecastState::Streaming);

        cfg_tx.send_modify(|c| c.streaming_enabled = false);
        wait(0.5).await;
        let s = status.borrow().clone();
        assert_eq!(s.state, StreamState::Disabled);
        assert_eq!(s.icecast.state, IcecastState::Standby);
        assert_eq!(s.icecast.pid, None);

        handle.shutdown().await;
    }
}
