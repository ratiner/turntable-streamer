//! turntable-streamer daemon: API server + input watcher in one process.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use clap::{Parser, ValueEnum};
use tracing_subscriber::EnvFilter;
use tt_api::AppState;
use tt_config::ConfigStore;
use tt_pipewire::{AudioBackend, MockBackend, PipeWireBackend, PipeWireCommands};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Backend {
    /// Real PipeWire / WirePlumber CLI tools.
    Pipewire,
    /// Fake audio graph with a simulated record – for development.
    Mock,
}

#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Address to listen on.
    #[arg(long, env = "TTS_LISTEN", default_value = "0.0.0.0:8080")]
    listen: SocketAddr,

    /// Directory for persistent data (settings.json). Created if missing.
    /// Default: `data/` next to the executable, e.g. /opt/app/turntable-streamer/data
    #[arg(long, env = "TTS_DATA_DIR")]
    data_dir: Option<PathBuf>,

    /// Directory with the built web client. Default: `web/` next to the executable, if present.
    #[arg(long, env = "TTS_WEB_DIR")]
    web_dir: Option<PathBuf>,

    #[arg(long, env = "TTS_BACKEND", value_enum, default_value = "pipewire")]
    backend: Backend,

    #[arg(long, env = "TTS_WPCTL", default_value = "wpctl")]
    wpctl: String,
    #[arg(long, env = "TTS_PW_DUMP", default_value = "pw-dump")]
    pw_dump: String,
    #[arg(long, env = "TTS_PW_LOOPBACK", default_value = "pw-loopback")]
    pw_loopback: String,
    #[arg(long, env = "TTS_PW_RECORD", default_value = "pw-record")]
    pw_record: String,
    /// GStreamer launcher used for Icecast streaming.
    #[arg(long, env = "TTS_GST_LAUNCH", default_value = "gst-launch-1.0")]
    gst_launch: String,
}

/// Directory containing the running executable (symlinks resolved), so an
/// install in /opt/app/turntable-streamer keeps its data in
/// /opt/app/turntable-streamer/data no matter what the working directory is.
fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    exe.parent().map(PathBuf::from)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let args = Args::parse();

    let backend: Arc<dyn AudioBackend> = match args.backend {
        Backend::Pipewire => Arc::new(PipeWireBackend::new(PipeWireCommands {
            wpctl: args.wpctl,
            pw_dump: args.pw_dump,
            pw_loopback: args.pw_loopback,
            pw_record: args.pw_record,
            gst_launch: args.gst_launch,
        })),
        Backend::Mock => Arc::new(MockBackend::default()),
    };

    let base = exe_dir().unwrap_or_else(|| PathBuf::from("."));
    let data_dir = args.data_dir.unwrap_or_else(|| base.join("data"));
    // Never fails: creates the file, repairs or replaces a broken one.
    let config = Arc::new(ConfigStore::open(&data_dir));
    tracing::info!(path = %config.path().display(), backend = backend.name(), "settings loaded");

    // One shared scanner of the audio graph for the watcher, API, live events and volume keeper.
    let nodes = tt_watcher::NodeFeed::spawn(backend.clone(), tt_watcher::NODE_SCAN_INTERVAL);
    let watcher = tt_watcher::spawn(backend.clone(), config.subscribe(), nodes.subscribe());
    let volume_keeper = tt_watcher::spawn_volume_keeper(backend.clone(), nodes.clone(), config.subscribe());

    let web_dir = args.web_dir.or_else(|| Some(base.join("web")).filter(|d| d.join("index.html").exists()));
    match &web_dir {
        Some(dir) if !dir.join("index.html").exists() => {
            tracing::warn!(dir = %dir.display(), "web dir has no index.html – did you build the web client?")
        }
        Some(dir) => tracing::info!(dir = %dir.display(), "serving web client"),
        None => tracing::warn!("no web client found – serving the API only"),
    }
    let state = AppState { backend, config, status: watcher.status(), nodes };
    let app = tt_api::router(state, web_dir);

    // Keep trying rather than exiting if the port is busy (e.g. during a restart).
    let listener = loop {
        match tokio::net::TcpListener::bind(args.listen).await {
            Ok(l) => break l,
            Err(e) => {
                tracing::error!("cannot listen on {}: {e} – retrying in 3s", args.listen);
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        }
    };
    tracing::info!("listening on http://{}", args.listen);

    let served = axum::serve(listener, app).with_graceful_shutdown(shutdown_signal()).await;

    tracing::info!("shutting down – stopping loopbacks");
    volume_keeper.abort();
    watcher.shutdown().await;
    served.context("http server")
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
}
