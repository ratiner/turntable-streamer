//! Restores saved volume / mute settings.
//!
//! PipeWire forgets nothing on its own for long-lived ALSA devices, but
//! network sinks (AirPlay speakers going to sleep and waking up), Bluetooth
//! devices and USB codecs that get re-plugged come back with default volumes.
//! This task follows the [`NodeFeed`] and re-applies the volume the user last
//! set in the UI whenever a node appears – including at startup.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tt_config::{same_device, Config, NodeVolume};
use tt_pipewire::{AudioBackend, AudioNode};

use crate::nodes::NodeFeed;

/// How often failed restores are retried.
const RETRY_INTERVAL: Duration = Duration::from_secs(5);

/// Start the volume keeper. Abort the returned handle to stop it.
pub fn spawn_volume_keeper(
    backend: Arc<dyn AudioBackend>,
    feed: NodeFeed,
    config: watch::Receiver<Config>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut nodes_rx = feed.subscribe();
        let mut seen: HashSet<(u32, String)> = HashSet::new();
        let mut retry = tokio::time::interval(RETRY_INTERVAL);
        retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                changed = nodes_rx.changed() => if changed.is_err() { break },
                _ = retry.tick() => {}
            }
            let snapshot = nodes_rx.borrow_and_update().clone();
            if !snapshot.scanned || snapshot.error.is_some() {
                continue;
            }
            let saved = config.borrow().volumes.clone();

            let mut current = HashSet::with_capacity(snapshot.nodes.len());
            let mut touched = false;
            for node in &snapshot.nodes {
                let key = (node.id, node.name.clone());
                let restored = match (
                    seen.contains(&key),
                    saved.iter().find(|(k, _)| same_device(k, &node.name)).map(|(_, v)| v),
                ) {
                    (false, Some(want)) => {
                        touched = true;
                        restore(backend.as_ref(), node, want).await
                    }
                    _ => true,
                };
                // On failure leave it "unseen" so the next round retries.
                if restored {
                    current.insert(key);
                }
            }
            seen = current;
            if touched {
                feed.refresh();
            }
        }
    })
}

async fn restore(backend: &dyn AudioBackend, node: &AudioNode, want: &NodeVolume) -> bool {
    let mut ok = true;
    if let Some(volume) = want.volume {
        if node.volume.is_none_or(|cur| (cur - volume).abs() > 0.005) {
            match backend.set_volume(node.id, volume).await {
                Ok(()) => tracing::info!(node = %node.name, volume, "restored saved volume"),
                Err(e) => {
                    tracing::warn!(node = %node.name, "could not restore volume: {e}");
                    ok = false;
                }
            }
        }
    }
    if let Some(muted) = want.muted {
        if node.muted != Some(muted) {
            match backend.set_mute(node.id, muted).await {
                Ok(()) => tracing::info!(node = %node.name, muted, "restored saved mute state"),
                Err(e) => {
                    tracing::warn!(node = %node.name, "could not restore mute: {e}");
                    ok = false;
                }
            }
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use tt_pipewire::MockBackend;

    #[tokio::test(start_paused = true)]
    async fn restores_saved_volumes_on_startup() {
        let backend = Arc::new(MockBackend::default());
        let sonos = "raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.42.7000";
        let mut cfg = Config::default();
        cfg.volumes.insert(sonos.into(), NodeVolume { volume: Some(0.3), muted: Some(true) });
        cfg.volumes.insert("gone.node".into(), NodeVolume { volume: Some(0.1), muted: None });
        let (_tx, rx) = watch::channel(cfg);

        let feed = NodeFeed::spawn(backend.clone(), Duration::from_secs(2));
        let task = spawn_volume_keeper(backend.clone(), feed.clone(), rx);
        tokio::time::sleep(Duration::from_millis(100)).await;

        let nodes = backend.list_nodes().await.unwrap();
        let node = nodes.iter().find(|n| n.name == sonos).unwrap();
        assert_eq!(node.volume, Some(0.3));
        assert_eq!(node.muted, Some(true));
        let untouched = nodes.iter().find(|n| n.id == 58).unwrap();
        assert_eq!(untouched.volume, Some(0.8));

        // The feed is refreshed so clients see the restored values.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(feed.find(node.id).unwrap().volume, Some(0.3));

        // A change made outside the app after the node was seen is left alone.
        backend.set_volume(node.id, 0.9).await.unwrap();
        tokio::time::sleep(Duration::from_secs(11)).await;
        assert_eq!(backend.node(node.id).await.unwrap().volume, Some(0.9));
        task.abort();
    }
}
