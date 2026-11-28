//! The status snapshot published by the watcher.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tt_icecast::IcecastStatus;
use tt_pipewire::LevelReading;

/// Traffic-light state shown in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamState {
    /// Grey – streaming switched off, or nothing to stream from / to.
    Disabled,
    /// Red – armed, but there is no audio on the input.
    NoSignal,
    /// Green – audio detected, loopbacks running.
    Streaming,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoopbackStatus {
    /// `node.name` of the output.
    pub output: String,
    pub running: bool,
    pub pid: Option<u32>,
    /// Unix time (ms) the current process was started.
    pub started_at: Option<u64>,
    pub restarts: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub state: StreamState,
    /// Human readable explanation of `state`.
    pub reason: String,
    pub input: Option<String>,
    pub outputs: Vec<String>,
    pub signal_present: bool,
    /// Latest level reading of the input, if the meter is running.
    pub level: Option<LevelReading>,
    pub threshold_db: f32,
    pub meter_running: bool,
    pub meter_error: Option<String>,
    /// Seconds the input has been quiet while streaming (counts towards the timeout).
    pub silent_secs: Option<f32>,
    pub silence_timeout_secs: u64,
    /// Unix time (ms) streaming started.
    pub streaming_since: Option<u64>,
    pub loopbacks: Vec<LoopbackStatus>,
    pub icecast: IcecastStatus,
    pub updated_at: u64,
}

pub(crate) fn unix_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
