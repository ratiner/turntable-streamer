//! # tt-api
//!
//! HTTP/JSON API used by the web client. All audio operations go through the
//! [`AudioBackend`] trait; this crate never runs PipeWire commands itself.
//!
//! | Method | Path                     | Description                                        |
//! |--------|--------------------------|----------------------------------------------------|
//! | GET    | `/api/events`            | **Server-sent events**: live status/config/nodes   |
//! | GET    | `/api/health`            | Liveness, backend, version, settings file          |
//! | GET    | `/api/status`            | Watcher status (streaming / no_signal / disabled)  |
//! | GET    | `/api/nodes`             | Inputs & outputs with volume and selection         |
//! | PUT    | `/api/nodes/{id}/volume` | `{"volume": 0.8}` → `wpctl set-volume`             |
//! | PUT    | `/api/nodes/{id}/mute`   | `{"muted": true}` → `wpctl set-mute`               |
//! | PUT    | `/api/outputs/volume`    | `{"volume": 0.6}` master volume of active outputs  |
//! | GET    | `/api/config`            | Current configuration                              |
//! | PATCH  | `/api/config`            | Partial update of the configuration                |

mod events;

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::watch;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use tt_config::{
    device_key, same_device, Config, ConfigError, ConfigStore, IcecastSettings, NodeVolume, WatcherSettings,
};
use tt_pipewire::{AudioBackend, AudioNode, BackendError, Direction};
use tt_watcher::{NodeFeed, NodeSnapshot, Status};

#[derive(Clone)]
pub struct AppState {
    pub backend: Arc<dyn AudioBackend>,
    pub config: Arc<ConfigStore>,
    pub status: watch::Receiver<Status>,
    pub nodes: NodeFeed,
}

/// Build the router. If `web_dir` is given, the built web client is served
/// from it (with an SPA fallback to `index.html`).
pub fn router(state: AppState, web_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/events", get(events::events))
        .route("/health", get(health))
        .route("/status", get(status))
        .route("/nodes", get(nodes))
        .route("/nodes/{id}/volume", put(set_volume))
        .route("/nodes/{id}/mute", put(set_mute))
        .route("/outputs/volume", put(set_master_volume))
        .route("/config", get(get_config).patch(patch_config))
        .fallback(|| async { ApiError::not_found("no such endpoint") });

    let mut app = Router::new().nest("/api", api);
    if let Some(dir) = web_dir {
        let index = dir.join("index.html");
        let web = Router::new()
            .fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
            .layer(middleware::from_fn(web_cache_headers));
        app = app.merge(web);
    }
    app.layer(TraceLayer::new_for_http()).with_state(state)
}

/// Cache policy for the web client: hashed build assets are immutable; every
/// other file (index.html, sw.js, manifest, icons) is revalidated on each load
/// so an upgrade shows up immediately and the installed app (PWA) updates.
async fn web_cache_headers(req: Request, next: Next) -> Response {
    let immutable = req.uri().path().starts_with("/assets/");
    let mut res = next.run(req).await;
    if res.status().is_success() {
        let value = if immutable { "public, max-age=31536000, immutable" } else { "no-cache" };
        res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
    }
    res
}

// ---------------------------------------------------------------------------
// Errors

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }
    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }
    fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

impl From<BackendError> for ApiError {
    fn from(e: BackendError) -> Self {
        let status = match e {
            BackendError::InvalidArgument(_) => StatusCode::BAD_REQUEST,
            BackendError::NodeNotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::BAD_GATEWAY,
        };
        Self::new(status, e.to_string())
    }
}

impl From<ConfigError> for ApiError {
    fn from(e: ConfigError) -> Self {
        // Write failures never reach here (the store keeps running in memory),
        // so every ConfigError is a rejected value.
        Self::bad_request(e.to_string())
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

// ---------------------------------------------------------------------------
// Views

#[derive(Debug, Serialize)]
pub struct Health {
    pub ok: bool,
    pub backend: &'static str,
    pub version: &'static str,
    pub settings_file: PathBuf,
    pub settings_error: Option<String>,
}

fn health_view(st: &AppState) -> Health {
    Health {
        ok: true,
        backend: st.backend.name(),
        version: env!("CARGO_PKG_VERSION"),
        settings_file: st.config.path().to_path_buf(),
        settings_error: st.config.last_error(),
    }
}

#[derive(Debug, Serialize)]
pub struct NodeView {
    #[serde(flatten)]
    pub node: AudioNode,
    /// The name settings use for this device ([`device_key`]): `name` without
    /// a network address, so it survives DHCP handing out a new IP.
    pub key: String,
    /// Selected as the input / one of the outputs in the config.
    pub selected: bool,
}

#[derive(Debug, Serialize)]
pub struct NodesResponse {
    pub inputs: Vec<NodeView>,
    pub outputs: Vec<NodeView>,
    /// Configured devices (by `key`) that are not currently present in the graph
    /// (device switched off, AirPlay speaker asleep, ...).
    pub missing: Vec<String>,
    /// Master volume of the active (selected and present) outputs: the
    /// loudest of them. `None` when there are no active outputs.
    pub master_volume: Option<f32>,
    /// Set when the last scan of the audio graph failed.
    pub error: Option<String>,
}

fn nodes_view(cfg: &Config, snap: &NodeSnapshot) -> NodesResponse {
    let all = &snap.nodes;
    let mut missing: Vec<String> = cfg
        .input
        .iter()
        .chain(cfg.outputs.iter())
        .filter(|key| !all.iter().any(|n| same_device(&n.name, key)))
        .cloned()
        .collect();
    missing.dedup();

    let (mut inputs, mut outputs) = (Vec::new(), Vec::new());
    for node in all.iter().cloned() {
        let key = device_key(&node.name).to_string();
        match node.direction {
            Direction::Input => {
                let selected = cfg.input.as_deref().is_some_and(|i| same_device(i, &key));
                inputs.push(NodeView { node, key, selected });
            }
            Direction::Output => {
                let selected = cfg.outputs.iter().any(|o| same_device(o, &key));
                outputs.push(NodeView { node, key, selected });
            }
        }
    }
    let master_volume =
        outputs.iter().filter(|o| o.selected).map(|o| o.node.volume.unwrap_or(0.0)).reduce(f32::max);
    NodesResponse { inputs, outputs, missing, master_volume, error: snap.error.clone() }
}

// ---------------------------------------------------------------------------
// Handlers

async fn health(State(st): State<AppState>) -> Json<Health> {
    Json(health_view(&st))
}

async fn status(State(st): State<AppState>) -> Json<Status> {
    Json(st.status.borrow().clone())
}

async fn nodes(State(st): State<AppState>) -> ApiResult<NodesResponse> {
    let mut snap = st.nodes.current();
    if !snap.scanned {
        // Very first request after startup: don't wait for the feed.
        snap = NodeSnapshot { nodes: st.backend.list_nodes().await?, error: None, scanned: true };
    }
    Ok(Json(nodes_view(&st.config.get(), &snap)))
}

/// Find a node by id in the shared feed, falling back to asking the backend.
async fn find_node(st: &AppState, id: u32) -> Result<AudioNode, ApiError> {
    match st.nodes.find(id) {
        Some(n) => Ok(n),
        None => Ok(st.backend.node(id).await?),
    }
}

fn round_volume(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

#[derive(Debug, Deserialize)]
struct VolumeBody {
    volume: f32,
}

async fn set_volume(
    State(st): State<AppState>,
    Path(id): Path<u32>,
    Json(body): Json<VolumeBody>,
) -> ApiResult<serde_json::Value> {
    let node = find_node(&st, id).await?;
    st.backend.set_volume(id, body.volume).await?;
    let volume = round_volume(body.volume);
    st.nodes.patch(|nodes| nodes.iter_mut().filter(|n| n.id == id).for_each(|n| n.volume = Some(volume)));
    remember(&st, [(node.name, NodeVolume { volume: Some(volume), muted: None })]).await;
    Ok(Json(json!({ "id": id, "volume": json_f32(volume) })))
}

/// Persist volume state under each node's stable `node.name` (only the
/// fields that are `Some`). The change is already applied to PipeWire, so a
/// validation hiccup here is only logged.
async fn remember(st: &AppState, changes: impl IntoIterator<Item = (String, NodeVolume)>) {
    let result = st
        .config
        .update(|c| {
            for (name, change) in changes {
                let saved = c.volumes.entry(device_key(&name).to_string()).or_default();
                if change.volume.is_some() {
                    saved.volume = change.volume;
                }
                if change.muted.is_some() {
                    saved.muted = change.muted;
                }
            }
        })
        .await;
    if let Err(e) = result {
        tracing::warn!("could not save volume: {e}");
    }
}

#[derive(Debug, Deserialize)]
struct MuteBody {
    muted: bool,
}

async fn set_mute(
    State(st): State<AppState>,
    Path(id): Path<u32>,
    Json(body): Json<MuteBody>,
) -> ApiResult<serde_json::Value> {
    let node = find_node(&st, id).await?;
    st.backend.set_mute(id, body.muted).await?;
    st.nodes.patch(|nodes| nodes.iter_mut().filter(|n| n.id == id).for_each(|n| n.muted = Some(body.muted)));
    remember(&st, [(node.name, NodeVolume { volume: None, muted: Some(body.muted) })]).await;
    Ok(Json(json!({ "id": id, "muted": body.muted })))
}

/// Scale every active output so the loudest one ends up at `target`,
/// keeping the balance between them. If they are all silent, set each to
/// `target`.
pub fn scale_volumes(current: &[Option<f32>], target: f32) -> Vec<f32> {
    let master = current.iter().map(|v| v.unwrap_or(0.0)).fold(0.0, f32::max);
    current
        .iter()
        .map(|v| match v {
            Some(v) if master > 0.001 => round_volume((v * target / master).clamp(0.0, 1.5)),
            _ => round_volume(target),
        })
        .collect()
}

async fn set_master_volume(
    State(st): State<AppState>,
    Json(body): Json<VolumeBody>,
) -> ApiResult<serde_json::Value> {
    if !body.volume.is_finite() || !(0.0..=1.5).contains(&body.volume) {
        return Err(ApiError::bad_request("volume must be between 0.0 and 1.5"));
    }
    let cfg = st.config.get();
    let mut snap = st.nodes.current();
    if !snap.scanned {
        snap.nodes = st.backend.list_nodes().await?;
    }
    let active: Vec<AudioNode> = snap
        .nodes
        .into_iter()
        .filter(|n| n.direction == Direction::Output && cfg.outputs.iter().any(|o| same_device(o, &n.name)))
        .collect();
    if active.is_empty() {
        return Err(ApiError::new(StatusCode::CONFLICT, "no active outputs"));
    }

    let current: Vec<Option<f32>> = active.iter().map(|n| n.volume).collect();
    let targets = scale_volumes(&current, body.volume);

    let mut applied = Vec::new();
    let mut errors = Vec::new();
    for (node, volume) in active.iter().zip(targets) {
        match st.backend.set_volume(node.id, volume).await {
            Ok(()) => applied.push((node.id, node.name.clone(), volume)),
            Err(e) => errors.push(format!("{}: {e}", node.description)),
        }
    }

    st.nodes.patch(|nodes| {
        for (id, _, volume) in &applied {
            nodes.iter_mut().filter(|n| n.id == *id).for_each(|n| n.volume = Some(*volume));
        }
    });
    remember(
        &st,
        applied.iter().map(|(_, name, v)| (name.clone(), NodeVolume { volume: Some(*v), muted: None })),
    )
    .await;

    if !errors.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, errors.join("; ")));
    }
    let outputs: Vec<_> =
        applied.iter().map(|(id, _, v)| json!({ "id": id, "volume": json_f32(*v) })).collect();
    Ok(Json(json!({ "volume": json_f32(round_volume(body.volume)), "outputs": outputs })))
}

async fn get_config(State(st): State<AppState>) -> Json<serde_json::Value> {
    Json(config_view(&st.config.get()))
}

/// The configuration as the web client sees it: the Icecast password is
/// replaced by `password_set`, so it never leaves the server.
pub fn config_view(c: &Config) -> serde_json::Value {
    let mut v = serde_json::to_value(c).expect("config is always serializable");
    if let Some(ice) = v.get_mut("icecast").and_then(|i| i.as_object_mut()) {
        ice.remove("password");
        ice.insert("password_set".into(), json!(!c.icecast.password.is_empty()));
    }
    v
}

/// Every field is optional; only the given ones are changed.
/// `input: null` clears the input selection.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigPatch {
    pub streaming_enabled: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub input: Option<Option<String>>,
    pub outputs: Option<Vec<String>>,
    pub watcher: Option<WatcherPatch>,
    pub icecast: Option<IcecastPatch>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatcherPatch {
    pub threshold_db: Option<f32>,
    pub attack_ms: Option<u64>,
    pub silence_timeout_secs: Option<u64>,
    pub latency_ms: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IcecastPatch {
    pub enabled: Option<bool>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub mount: Option<String>,
    pub bitrate_kbps: Option<u32>,
    /// Write-only. `""` clears it.
    pub password: Option<String>,
}

fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

impl ConfigPatch {
    pub fn apply(self, c: &mut Config) {
        if let Some(v) = self.streaming_enabled {
            c.streaming_enabled = v;
        }
        if let Some(v) = self.input {
            c.input = v.filter(|s| !s.trim().is_empty());
        }
        if let Some(mut v) = self.outputs {
            v.retain(|s| !s.trim().is_empty());
            v.dedup();
            c.outputs = v;
        }
        if let Some(w) = self.watcher {
            let WatcherSettings { threshold_db, attack_ms, silence_timeout_secs, latency_ms } =
                &mut c.watcher;
            set(threshold_db, w.threshold_db);
            set(attack_ms, w.attack_ms);
            set(silence_timeout_secs, w.silence_timeout_secs);
            set(latency_ms, w.latency_ms);
        }
        if let Some(i) = self.icecast {
            let IcecastSettings { enabled, host, port, mount, bitrate_kbps, password } = &mut c.icecast;
            set(enabled, i.enabled);
            set(host, i.host);
            set(port, i.port);
            set(mount, i.mount);
            set(bitrate_kbps, i.bitrate_kbps);
            set(password, i.password);
        }
    }
}

fn set<T>(slot: &mut T, value: Option<T>) {
    if let Some(v) = value {
        *slot = v;
    }
}

async fn patch_config(
    State(st): State<AppState>,
    body: Result<Json<ConfigPatch>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<serde_json::Value> {
    let Json(patch) = body.map_err(|e| ApiError::bad_request(e.body_text()))?;
    let updated = st.config.update(|c| patch.apply(c)).await?;
    tracing::info!(?updated, "configuration updated"); // Debug hides the password
    Ok(Json(config_view(&updated)))
}

/// `json!` widens f32 to f64 and exposes float noise (0.4 → 0.4000000059604645).
fn json_f32(v: f32) -> serde_json::Value {
    json!(v.to_string().parse::<f64>().unwrap_or(v as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn master_volume_keeps_the_balance() {
        assert_eq!(scale_volumes(&[Some(0.8), Some(0.4)], 0.4), vec![0.4, 0.2]);
        assert_eq!(scale_volumes(&[Some(0.5), Some(0.25)], 1.0), vec![1.0, 0.5]);
        // All silent / unknown → everyone gets the target.
        assert_eq!(scale_volumes(&[Some(0.0), None], 0.6), vec![0.6, 0.6]);
        // Never exceeds the wpctl limit.
        assert_eq!(scale_volumes(&[Some(0.1), Some(1.0)], 1.5), vec![0.15, 1.5]);
    }

    #[test]
    fn patch_only_touches_given_fields() {
        let mut c = Config { outputs: vec!["a".into()], ..Default::default() };
        let patch: ConfigPatch =
            serde_json::from_str(r#"{"input":"in","watcher":{"latency_ms":100},"icecast":{"enabled":true}}"#)
                .unwrap();
        patch.apply(&mut c);
        assert_eq!(c.input.as_deref(), Some("in"));
        assert_eq!(c.outputs, vec!["a".to_string()]);
        assert_eq!(c.watcher.latency_ms, 100);
        assert_eq!(c.watcher.silence_timeout_secs, 15);
        assert!(c.icecast.enabled);
    }

    #[test]
    fn icecast_password_is_write_only() {
        let mut c = Config::default();
        serde_json::from_str::<ConfigPatch>(r#"{"icecast":{"password":"s3cr3t!"}}"#).unwrap().apply(&mut c);
        assert_eq!(c.icecast.password, "s3cr3t!");

        let view = config_view(&c);
        assert_eq!(view["icecast"]["password_set"], json!(true));
        assert!(!view.to_string().contains("s3cr3t!"), "password must never be sent to clients");
        assert!(!format!("{c:?}").contains("s3cr3t!"), "nor logged");

        // Other icecast changes leave it alone; "" clears it.
        serde_json::from_str::<ConfigPatch>(r#"{"icecast":{"port":8001}}"#).unwrap().apply(&mut c);
        assert_eq!(c.icecast.password, "s3cr3t!");
        serde_json::from_str::<ConfigPatch>(r#"{"icecast":{"password":""}}"#).unwrap().apply(&mut c);
        assert_eq!(config_view(&c)["icecast"]["password_set"], json!(false));
    }

    #[test]
    fn null_input_clears_selection() {
        let mut c = Config { input: Some("x".into()), ..Default::default() };
        serde_json::from_str::<ConfigPatch>(r#"{"input":null}"#).unwrap().apply(&mut c);
        assert_eq!(c.input, None);

        let mut c = Config { input: Some("x".into()), ..Default::default() };
        serde_json::from_str::<ConfigPatch>(r#"{}"#).unwrap().apply(&mut c);
        assert_eq!(c.input.as_deref(), Some("x"), "absent field leaves input alone");
    }

    #[test]
    fn unknown_fields_are_rejected() {
        assert!(serde_json::from_str::<ConfigPatch>(r#"{"bogus":1}"#).is_err());
    }
}
