//! A single, shared view of the audio graph.
//!
//! One background task lists the nodes (`pw-dump` + `wpctl get-volume`)
//! periodically and publishes the result through a `watch` channel. The API,
//! the live event stream and the volume keeper all read from it, so the graph
//! is scanned once no matter how many browsers are connected.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{watch, Notify};
use tt_pipewire::{AudioBackend, AudioNode};

/// Default interval between scans.
pub const NODE_SCAN_INTERVAL: Duration = Duration::from_secs(2);

/// Latest scan result.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct NodeSnapshot {
    pub nodes: Vec<AudioNode>,
    /// Error of the last scan, if it failed (the previous nodes are kept).
    pub error: Option<String>,
    /// `false` until the first scan has completed.
    pub scanned: bool,
}

#[derive(Clone)]
pub struct NodeFeed {
    tx: Arc<watch::Sender<NodeSnapshot>>,
    refresh: Arc<Notify>,
}

impl NodeFeed {
    /// Start scanning `backend` every `interval`.
    pub fn spawn(backend: Arc<dyn AudioBackend>, interval: Duration) -> Self {
        let feed = Self {
            tx: Arc::new(watch::channel(NodeSnapshot::default()).0),
            refresh: Arc::new(Notify::new()),
        };
        let task_feed = feed.clone();
        tokio::spawn(async move {
            loop {
                let result = backend.list_nodes().await;
                task_feed.tx.send_if_modified(|snap| {
                    let next = match result {
                        Ok(nodes) => NodeSnapshot { nodes, error: None, scanned: true },
                        Err(e) => NodeSnapshot {
                            nodes: snap.nodes.clone(),
                            error: Some(e.to_string()),
                            scanned: true,
                        },
                    };
                    let changed = *snap != next;
                    *snap = next;
                    changed
                });
                // Stop once every handle (and receiver) is gone.
                if Arc::strong_count(&task_feed.tx) == 1 && task_feed.tx.receiver_count() == 0 {
                    break;
                }
                tokio::select! {
                    _ = tokio::time::sleep(interval) => {}
                    _ = task_feed.refresh.notified() => {}
                }
            }
        });
        feed
    }

    pub fn subscribe(&self) -> watch::Receiver<NodeSnapshot> {
        self.tx.subscribe()
    }

    pub fn current(&self) -> NodeSnapshot {
        self.tx.borrow().clone()
    }

    pub fn find(&self, id: u32) -> Option<AudioNode> {
        self.tx.borrow().nodes.iter().find(|n| n.id == id).cloned()
    }

    /// Ask for a rescan as soon as possible.
    pub fn refresh(&self) {
        self.refresh.notify_one();
    }

    /// Update the cached view right away (e.g. after setting a volume), so
    /// clients see the change without waiting for the next scan.
    pub fn patch(&self, f: impl FnOnce(&mut Vec<AudioNode>)) {
        self.tx.send_modify(|snap| f(&mut snap.nodes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tt_pipewire::MockBackend;

    #[tokio::test(start_paused = true)]
    async fn publishes_scans_and_patches() {
        let backend = Arc::new(MockBackend::default());
        let feed = NodeFeed::spawn(backend.clone(), Duration::from_secs(2));
        let mut rx = feed.subscribe();
        rx.changed().await.unwrap();
        assert!(rx.borrow().scanned);
        assert!(feed.find(57).is_some());

        feed.patch(|nodes| nodes.iter_mut().for_each(|n| n.volume = Some(0.1)));
        assert_eq!(feed.find(57).unwrap().volume, Some(0.1));

        // The next scan brings back the backend's real state.
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(feed.find(57).unwrap().volume, Some(0.8));
    }
}
