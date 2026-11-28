//! A fake audio graph for development and tests.
//!
//! The mock input simulates a record side: a period of "music" followed by a
//! period of silence, repeating, so the whole start/stop flow can be exercised
//! without hardware.
//!
//! The mock Icecast stream "connects" to any server, except when the password
//! is `wrong`: then it fails after a second, like a rejected source client.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::mpsc;

use crate::error::{BackendError, Result};
use crate::gstreamer::IcecastProcess;
use crate::loopback::LoopbackProcess;
use crate::meter::{LevelMeter, LevelReading};
use crate::types::{AudioNode, Direction, IcecastSpec, LoopbackSpec, NodeKind};
use crate::wpctl::MAX_VOLUME;
use crate::AudioBackend;

/// Timing of the synthetic signal.
#[derive(Debug, Clone, Copy)]
pub struct MockSignal {
    pub playing: Duration,
    pub silent: Duration,
}

impl Default for MockSignal {
    fn default() -> Self {
        Self { playing: Duration::from_secs(40), silent: Duration::from_secs(30) }
    }
}

#[derive(Debug, Clone)]
pub struct MockBackend {
    nodes: Arc<Mutex<Vec<AudioNode>>>,
    signal: MockSignal,
}

impl Default for MockBackend {
    fn default() -> Self {
        Self::new(MockSignal::default())
    }
}

fn node(id: u32, name: &str, description: &str, direction: Direction, kind: NodeKind) -> AudioNode {
    AudioNode {
        id,
        name: name.into(),
        description: description.into(),
        direction,
        kind,
        media_class: match direction {
            Direction::Input => "Audio/Source".into(),
            Direction::Output => "Audio/Sink".into(),
        },
        volume: Some(0.8),
        muted: Some(false),
    }
}

impl MockBackend {
    pub fn new(signal: MockSignal) -> Self {
        use Direction::*;
        use NodeKind::*;
        let nodes = vec![
            node(
                40,
                "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo",
                "USB AUDIO CODEC (Turntable)",
                Input,
                Local,
            ),
            node(41, "alsa_input.platform-soc_sound.stereo-fallback", "Onboard Line In", Input, Local),
            node(
                50,
                "alsa_output.platform-bcm2835_audio.stereo-fallback",
                "Built-in Audio Headphones",
                Output,
                Local,
            ),
            node(
                51,
                "alsa_output.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo",
                "USB AUDIO CODEC Line Out",
                Output,
                Local,
            ),
            node(
                57,
                "raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.42.7000",
                "Sonos Living Room",
                Output,
                Network,
            ),
            node(
                58,
                "raop_sink.Sonos-5CAAFD000001.local.192.168.1.43.7000",
                "Sonos Kitchen",
                Output,
                Network,
            ),
            node(60, "bluez_output.00_11_22_33_44_55.1", "JBL Flip 5", Output, Bluetooth),
        ];
        Self { nodes: Arc::new(Mutex::new(nodes)), signal }
    }

    /// Replace a node as PipeWire does when a device comes back under another
    /// name (e.g. an AirPlay speaker with a new IP address): new id, new name.
    pub fn replace_node(&self, old_id: u32, new_id: u32, new_name: &str) {
        let mut nodes = self.nodes.lock().unwrap();
        if let Some(n) = nodes.iter_mut().find(|n| n.id == old_id) {
            n.id = new_id;
            n.name = new_name.into();
            n.volume = Some(0.8); // a fresh node starts at the default volume
        }
    }

    fn with_node<T>(&self, id: u32, f: impl FnOnce(&mut AudioNode) -> T) -> Result<T> {
        let mut nodes = self.nodes.lock().unwrap();
        nodes.iter_mut().find(|n| n.id == id).map(f).ok_or(BackendError::NodeNotFound(id))
    }
}

#[async_trait]
impl AudioBackend for MockBackend {
    fn name(&self) -> &'static str {
        "mock"
    }

    async fn list_nodes(&self) -> Result<Vec<AudioNode>> {
        Ok(self.nodes.lock().unwrap().clone())
    }

    async fn set_volume(&self, node_id: u32, volume: f32) -> Result<()> {
        if !volume.is_finite() || !(0.0..=MAX_VOLUME).contains(&volume) {
            return Err(BackendError::InvalidArgument(format!("volume out of range: {volume}")));
        }
        tracing::info!(node_id, volume, "[mock] wpctl set-volume");
        self.with_node(node_id, |n| n.volume = Some(volume))
    }

    async fn set_mute(&self, node_id: u32, muted: bool) -> Result<()> {
        tracing::info!(node_id, muted, "[mock] wpctl set-mute");
        self.with_node(node_id, |n| n.muted = Some(muted))
    }

    async fn spawn_loopback(&self, spec: &LoopbackSpec) -> Result<Box<dyn LoopbackProcess>> {
        tracing::info!(capture = %spec.capture, playback = %spec.playback, "[mock] pw-loopback start");
        Ok(Box::new(MockLoopback { spec: spec.clone(), running: true }))
    }

    async fn spawn_level_meter(&self, target: &str) -> Result<LevelMeter> {
        tracing::info!(target, "[mock] level meter start");
        let signal = self.signal;
        let (tx, rx) = mpsc::channel(32);
        let task = tokio::spawn(async move {
            let started = tokio::time::Instant::now();
            let period = signal.playing + signal.silent;
            let mut tick = tokio::time::interval(Duration::from_millis(100));
            let mut rng = 0x2545_f491_u32;
            loop {
                tick.tick().await;
                // xorshift – cheap pseudo-random wobble
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let noise = (rng % 1000) as f32 / 1000.0; // 0..1

                let t = started.elapsed().as_millis() % period.as_millis().max(1);
                let reading = if t < signal.playing.as_millis() {
                    let rms = -24.0 + noise * 10.0;
                    LevelReading { rms_db: rms, peak_db: rms + 8.0 + noise * 4.0 }
                } else {
                    let rms = -72.0 + noise * 4.0;
                    LevelReading { rms_db: rms, peak_db: rms + 10.0 }
                };
                if tx.send(reading).await.is_err() {
                    break;
                }
            }
        });
        Ok(LevelMeter::new(rx, task))
    }

    async fn spawn_icecast(&self, spec: &IcecastSpec) -> Result<Box<dyn IcecastProcess>> {
        tracing::info!(capture = %spec.capture, host = %spec.host, mount = %spec.mount, "[mock] gst-launch icecast start");
        let fails_at = (spec.password == MOCK_WRONG_PASSWORD)
            .then(|| tokio::time::Instant::now() + Duration::from_secs(1));
        Ok(Box::new(MockIcecast { running: true, fails_at, error: None }))
    }
}

/// Password that makes the mock Icecast stream fail like a rejected login.
pub const MOCK_WRONG_PASSWORD: &str = "wrong";

struct MockIcecast {
    running: bool,
    fails_at: Option<tokio::time::Instant>,
    error: Option<String>,
}

#[async_trait]
impl IcecastProcess for MockIcecast {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn is_running(&mut self) -> bool {
        if self.running && self.fails_at.is_some_and(|t| tokio::time::Instant::now() >= t) {
            self.running = false;
            self.error = Some("Could not connect to server. (mock: wrong password)".into());
        }
        self.running
    }

    fn last_error(&self) -> Option<String> {
        self.error.clone()
    }

    async fn stop(&mut self) {
        if self.running {
            tracing::info!("[mock] gst-launch icecast stop");
            self.running = false;
        }
    }
}

struct MockLoopback {
    spec: LoopbackSpec,
    running: bool,
}

#[async_trait]
impl LoopbackProcess for MockLoopback {
    fn spec(&self) -> &LoopbackSpec {
        &self.spec
    }

    fn pid(&self) -> Option<u32> {
        None
    }

    fn is_running(&mut self) -> bool {
        self.running
    }

    async fn stop(&mut self) {
        if self.running {
            tracing::info!(playback = %self.spec.playback, "[mock] pw-loopback stop");
            self.running = false;
        }
    }
}
