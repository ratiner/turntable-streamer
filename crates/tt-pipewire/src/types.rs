use serde::{Deserialize, Serialize};

/// Whether a node produces audio (input / source) or consumes it (output / sink).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Input,
    Output,
}

/// Rough classification of where a node lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    /// A sound card attached to this machine (ALSA).
    Local,
    /// A Bluetooth device (bluez).
    Bluetooth,
    /// A network target: AirPlay / RAOP, PulseAudio tunnel, ROC, ...
    Network,
    /// Anything else: null sinks, filter chains, combine sinks, ...
    Virtual,
}

/// A PipeWire node that can be used as an input or an output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioNode {
    /// PipeWire object id. Changes across restarts – use `name` to persist.
    pub id: u32,
    /// `node.name` – stable identifier, used as `node.target` for pw-loopback.
    pub name: String,
    /// Human friendly `node.description` (falls back to `node.nick` / name).
    pub description: String,
    pub direction: Direction,
    pub kind: NodeKind,
    /// `media.class`, e.g. `Audio/Sink`.
    pub media_class: String,
    /// Volume as reported by `wpctl get-volume` (1.0 == 100 %).
    pub volume: Option<f32>,
    pub muted: Option<bool>,
}

/// Parameters for one `pw-loopback` process.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LoopbackSpec {
    /// `node.name` of the node to capture from (the turntable input).
    pub capture: String,
    /// `node.name` of the node to play to (an output).
    pub playback: String,
    /// `--latency` in milliseconds.
    pub latency_ms: u32,
}

/// Parameters for streaming an input to an Icecast2 server (`gst-launch-1.0`).
#[derive(Clone, PartialEq, Eq)]
pub struct IcecastSpec {
    /// `node.name` of the node to capture from (the turntable input).
    pub capture: String,
    pub host: String,
    pub port: u16,
    /// Mount point, e.g. `/listen`.
    pub mount: String,
    /// Source password of the Icecast server.
    pub password: String,
    /// Constant MP3 bitrate.
    pub bitrate_kbps: u32,
}

impl std::fmt::Debug for IcecastSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IcecastSpec")
            .field("capture", &self.capture)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("mount", &self.mount)
            .field("password", &"***")
            .field("bitrate_kbps", &self.bitrate_kbps)
            .finish()
    }
}
