//! The real backend, driving the PipeWire / WirePlumber CLI tools.

use async_trait::async_trait;
use tokio::task::JoinSet;

use crate::command::run;
use crate::error::Result;
use crate::gstreamer::{GstIcecast, IcecastProcess};
use crate::loopback::{LoopbackProcess, PwLoopback};
use crate::meter::{spawn_pw_record, LevelMeter};
use crate::types::{AudioNode, IcecastSpec, LoopbackSpec};
use crate::{dump, wpctl, AudioBackend};

/// Names / paths of the CLI tools. Override if they aren't on `PATH`.
#[derive(Debug, Clone)]
pub struct PipeWireCommands {
    pub wpctl: String,
    pub pw_dump: String,
    pub pw_loopback: String,
    pub pw_record: String,
    pub gst_launch: String,
}

impl Default for PipeWireCommands {
    fn default() -> Self {
        Self {
            wpctl: "wpctl".into(),
            pw_dump: "pw-dump".into(),
            pw_loopback: "pw-loopback".into(),
            pw_record: "pw-record".into(),
            gst_launch: "gst-launch-1.0".into(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PipeWireBackend {
    cmds: PipeWireCommands,
}

impl PipeWireBackend {
    pub fn new(cmds: PipeWireCommands) -> Self {
        Self { cmds }
    }
}

#[async_trait]
impl AudioBackend for PipeWireBackend {
    fn name(&self) -> &'static str {
        "pipewire"
    }

    async fn list_nodes(&self) -> Result<Vec<AudioNode>> {
        let json = run(&self.cmds.pw_dump, &[]).await?;
        let mut nodes = dump::parse_nodes(&json)?;

        // Fetch volumes concurrently; one failing node shouldn't hide the rest.
        let mut set = JoinSet::new();
        for (idx, node) in nodes.iter().enumerate() {
            let wpctl = self.cmds.wpctl.clone();
            let id = node.id;
            set.spawn(async move { (idx, wpctl::get_volume(&wpctl, id).await) });
        }
        while let Some(joined) = set.join_next().await {
            let Ok((idx, result)) = joined else { continue };
            match result {
                Ok((volume, muted)) => {
                    nodes[idx].volume = Some(volume);
                    nodes[idx].muted = Some(muted);
                }
                Err(e) => tracing::debug!(node = %nodes[idx].name, "get-volume failed: {e}"),
            }
        }
        Ok(nodes)
    }

    async fn node(&self, node_id: u32) -> Result<AudioNode> {
        // pw-dump only – skips the per-node `wpctl get-volume` calls.
        let json = run(&self.cmds.pw_dump, &[]).await?;
        dump::parse_nodes(&json)?
            .into_iter()
            .find(|n| n.id == node_id)
            .ok_or(crate::BackendError::NodeNotFound(node_id))
    }

    async fn set_volume(&self, node_id: u32, volume: f32) -> Result<()> {
        wpctl::set_volume(&self.cmds.wpctl, node_id, volume).await
    }

    async fn set_mute(&self, node_id: u32, muted: bool) -> Result<()> {
        wpctl::set_mute(&self.cmds.wpctl, node_id, muted).await
    }

    async fn spawn_loopback(&self, spec: &LoopbackSpec) -> Result<Box<dyn LoopbackProcess>> {
        Ok(Box::new(PwLoopback::spawn(&self.cmds.pw_loopback, spec)?))
    }

    async fn spawn_level_meter(&self, target: &str) -> Result<LevelMeter> {
        spawn_pw_record(&self.cmds.pw_record, target)
    }

    async fn spawn_icecast(&self, spec: &IcecastSpec) -> Result<Box<dyn IcecastProcess>> {
        Ok(Box::new(GstIcecast::spawn(&self.cmds.gst_launch, spec)?))
    }
}
