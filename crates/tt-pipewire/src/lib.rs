//! # tt-pipewire
//!
//! Everything that talks to PipeWire (and the GStreamer Icecast encoder) lives in this crate. The outer layers
//! (watcher, API) only ever see the [`AudioBackend`] trait and the plain data
//! types in [`types`]; they never spawn `wpctl` / `pw-loopback` themselves.
//!
//! Two backends are provided:
//!
//! * [`PipeWireBackend`] – the real thing, driving the PipeWire CLI tools.
//! * [`MockBackend`] – a fake audio graph with a synthetic "record playing /
//!   record finished" signal, for UI development and tests on machines
//!   without PipeWire.

mod command;
pub mod dump;
pub mod error;
pub mod gstreamer;
pub mod loopback;
pub mod meter;
pub mod mock;
pub mod pipewire;
pub mod types;
pub mod wpctl;

use async_trait::async_trait;

pub use error::{BackendError, Result};
pub use gstreamer::IcecastProcess;
pub use loopback::LoopbackProcess;
pub use meter::{LevelMeter, LevelReading};
pub use mock::MockBackend;
pub use pipewire::{PipeWireBackend, PipeWireCommands};
pub use types::{AudioNode, Direction, IcecastSpec, LoopbackSpec, NodeKind};

/// Abstraction over the audio system.
#[async_trait]
pub trait AudioBackend: Send + Sync + 'static {
    /// Short identifier, e.g. `"pipewire"` or `"mock"`.
    fn name(&self) -> &'static str;

    /// List audio input (source) and output (sink) nodes, including their
    /// current volume.
    async fn list_nodes(&self) -> Result<Vec<AudioNode>>;

    /// Look up one input / output node by id. `volume` / `muted` may be `None`.
    async fn node(&self, node_id: u32) -> Result<AudioNode> {
        self.list_nodes()
            .await?
            .into_iter()
            .find(|n| n.id == node_id)
            .ok_or(BackendError::NodeNotFound(node_id))
    }

    /// Set a node's volume (`wpctl set-volume`). `1.0` == 100 %.
    async fn set_volume(&self, node_id: u32, volume: f32) -> Result<()>;

    /// Mute / unmute a node (`wpctl set-mute`).
    async fn set_mute(&self, node_id: u32, muted: bool) -> Result<()>;

    /// Start routing `spec.capture` to `spec.playback` (`pw-loopback`).
    /// The loopback is stopped when the returned handle is stopped or dropped.
    async fn spawn_loopback(&self, spec: &LoopbackSpec) -> Result<Box<dyn LoopbackProcess>>;

    /// Start measuring the signal level of the node called `target`.
    /// Readings arrive roughly every 100 ms; the channel closes if the meter dies.
    async fn spawn_level_meter(&self, target: &str) -> Result<LevelMeter>;

    /// Stream the node called `spec.capture` to an Icecast2 server
    /// (`gst-launch-1.0 pipewiresrc … ! lamemp3enc ! shout2send`).
    /// Streaming stops when the returned handle is stopped or dropped.
    async fn spawn_icecast(&self, spec: &IcecastSpec) -> Result<Box<dyn IcecastProcess>>;
}
