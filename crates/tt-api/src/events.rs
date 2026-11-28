//! `GET /api/events` – live updates as server-sent events.
//!
//! SSE rather than WebSocket: the data flows one way (server → browser), all
//! commands are plain REST calls, and `EventSource` gives automatic reconnects
//! over ordinary HTTP for free.
//!
//! Events (each `data:` is JSON):
//!
//! | event    | payload                  | sent                                   |
//! |----------|--------------------------|----------------------------------------|
//! | `status` | [`Status`]               | on change, at most every 200 ms        |
//! | `config` | [`config_view`]          | on change (password replaced)          |
//! | `nodes`  | [`NodesResponse`]        | when devices/volumes or selection change |
//! | `health` | [`Health`]               | on connect and after config changes    |
//!
//! A full snapshot of all four is sent right after connecting, so a client
//! never needs to fetch anything else to render.
//!
//! [`Status`]: tt_watcher::Status
//! [`config_view`]: crate::config_view
//! [`NodesResponse`]: crate::NodesResponse
//! [`Health`]: crate::Health

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream};
use serde::Serialize;
use tokio::sync::mpsc;

use crate::{config_view, health_view, nodes_view, AppState};

/// Upper bound on status updates per client (level meter runs at 10 Hz).
const STATUS_MIN_INTERVAL: Duration = Duration::from_millis(200);

pub async fn events(State(st): State<AppState>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let (tx, rx) = mpsc::channel::<Event>(32);
    tokio::spawn(pump(st, tx));
    let stream = stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|ev| (Ok(ev), rx)) });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

fn event(name: &str, data: &impl Serialize) -> Option<Event> {
    match Event::default().event(name).json_data(data) {
        Ok(ev) => Some(ev),
        Err(e) => {
            tracing::error!("cannot serialize {name} event: {e}");
            None
        }
    }
}

/// Feeds one client until it disconnects.
async fn pump(st: AppState, tx: mpsc::Sender<Event>) {
    let mut status_rx = st.status.clone();
    let mut config_rx = st.config.subscribe();
    let mut nodes_rx = st.nodes.subscribe();

    macro_rules! send {
        ($name:expr, $data:expr) => {
            if let Some(ev) = event($name, $data) {
                if tx.send(ev).await.is_err() {
                    return;
                }
            }
        };
    }

    tracing::debug!("event stream client connected");
    let cfg = config_rx.borrow_and_update().clone();
    let snap = nodes_rx.borrow_and_update().clone();
    let status = status_rx.borrow_and_update().clone();
    send!("health", &health_view(&st));
    send!("config", &config_view(&cfg));
    send!("nodes", &nodes_view(&cfg, &snap));
    send!("status", &status);

    let mut tick = tokio::time::interval(STATUS_MIN_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = tx.closed() => break,
            changed = config_rx.changed() => {
                if changed.is_err() { break; }
                let cfg = config_rx.borrow_and_update().clone();
                // Selection flags / master volume depend on the config too.
                let nodes = nodes_view(&cfg, &nodes_rx.borrow().clone());
                send!("config", &config_view(&cfg));
                send!("nodes", &nodes);
                send!("health", &health_view(&st));
            }
            changed = nodes_rx.changed() => {
                if changed.is_err() { break; }
                let snap = nodes_rx.borrow_and_update().clone();
                let cfg = config_rx.borrow().clone();
                send!("nodes", &nodes_view(&cfg, &snap));
            }
            _ = tick.tick() => {
                if status_rx.has_changed().unwrap_or(false) {
                    let status = status_rx.borrow_and_update().clone();
                    send!("status", &status);
                }
            }
        }
    }
    tracing::debug!("event stream client disconnected");
}
