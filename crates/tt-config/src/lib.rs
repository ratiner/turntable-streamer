//! Persistent settings for turntable-streamer.
//!
//! Everything the user can change in the UI (input, outputs, per-node volume
//! and mute, watcher tuning, Icecast settings, the streaming switch) lives in
//! one JSON document, `settings.json`, inside the data directory.
//!
//! [`ConfigStore`] owns that file:
//!
//! * **Never stops the app from starting.** A missing file is created with
//!   defaults; a corrupt file is moved aside (`settings.json.corrupt-<time>`)
//!   and replaced with defaults; invalid values are reset to their defaults.
//!   If the file can't be written at all, the app keeps running with the
//!   settings in memory and reports the problem via [`ConfigStore::last_error`].
//! * **Atomic writes**: write to a temp file, fsync, rename. A power cut never
//!   leaves a half-written file behind.
//! * **Change broadcast** through a `tokio::sync::watch` channel so the input
//!   watcher reacts immediately.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::{watch, Mutex};

/// File name of the settings document inside the data directory.
pub const SETTINGS_FILE: &str = "settings.json";

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("invalid value: {0}")]
    Invalid(String),
}

/// The whole persisted state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Master switch. When `false` the watcher never starts loopbacks.
    pub streaming_enabled: bool,
    /// `node.name` of the input (turntable / phono preamp / USB codec).
    pub input: Option<String>,
    /// `node.name`s of the outputs to stream to.
    pub outputs: Vec<String>,
    /// Last volume / mute set from the UI, keyed by `node.name`. Re-applied
    /// at startup and whenever the node (re)appears.
    pub volumes: BTreeMap<String, NodeVolume>,
    pub watcher: WatcherSettings,
    pub icecast: IcecastSettings,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            streaming_enabled: true,
            input: None,
            outputs: Vec::new(),
            volumes: BTreeMap::new(),
            watcher: WatcherSettings::default(),
            icecast: IcecastSettings::default(),
        }
    }
}

/// Saved volume state of one node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeVolume {
    /// `wpctl` volume, 1.0 == 100 %.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
}

/// Highest volume accepted (matches `wpctl set-volume --limit`).
pub const MAX_VOLUME: f32 = 1.5;

/// Tuning of the input watcher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WatcherSettings {
    /// RMS level (dBFS) above which the input counts as "playing".
    pub threshold_db: f32,
    /// How long the level must stay above the threshold before streaming starts.
    pub attack_ms: u64,
    /// How long the input must be silent before the loopbacks are stopped.
    pub silence_timeout_secs: u64,
    /// `pw-loopback --latency`.
    pub latency_ms: u32,
}

impl Default for WatcherSettings {
    fn default() -> Self {
        Self { threshold_db: -50.0, attack_ms: 300, silence_timeout_secs: 15, latency_ms: 60 }
    }
}

impl WatcherSettings {
    pub fn validate(&self) -> Result<(), ConfigError> {
        let bad = |m: &str| Err(ConfigError::Invalid(m.into()));
        if !self.threshold_db.is_finite() || !(-100.0..=0.0).contains(&self.threshold_db) {
            return bad("threshold_db must be between -100 and 0");
        }
        if self.attack_ms > 10_000 {
            return bad("attack_ms must be at most 10000");
        }
        if !(1..=3600).contains(&self.silence_timeout_secs) {
            return bad("silence_timeout_secs must be between 1 and 3600");
        }
        if !(1..=2000).contains(&self.latency_ms) {
            return bad("latency_ms must be between 1 and 2000");
        }
        Ok(())
    }
}

/// Icecast2 settings. While streaming is on and these are enabled, the input is
/// encoded to MP3 and sent to the server as a source client.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IcecastSettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub mount: String,
    pub bitrate_kbps: u32,
    /// Source password of the Icecast server. Never logged, never sent to the web client.
    pub password: String,
}

impl std::fmt::Debug for IcecastSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IcecastSettings")
            .field("enabled", &self.enabled)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("mount", &self.mount)
            .field("bitrate_kbps", &self.bitrate_kbps)
            .field("password", &if self.password.is_empty() { "" } else { "***" })
            .finish()
    }
}

impl Default for IcecastSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            host: "127.0.0.1".into(),
            port: 8000,
            mount: "/listen".into(),
            bitrate_kbps: 320,
            password: String::new(),
        }
    }
}

impl IcecastSettings {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.host.trim().is_empty() {
            return Err(ConfigError::Invalid("icecast host must not be empty".into()));
        }
        if !self.mount.starts_with('/') {
            return Err(ConfigError::Invalid("icecast mount must start with '/'".into()));
        }
        if !(32..=320).contains(&self.bitrate_kbps) {
            return Err(ConfigError::Invalid("icecast bitrate must be between 32 and 320 kbps".into()));
        }
        if self.port == 0 {
            return Err(ConfigError::Invalid("icecast port must be between 1 and 65535".into()));
        }
        if self.host.chars().chain(self.mount.chars()).chain(self.password.chars()).any(char::is_control) {
            return Err(ConfigError::Invalid("icecast settings must not contain control characters".into()));
        }
        Ok(())
    }
}

fn valid_volume(v: &NodeVolume) -> bool {
    v.volume.is_none_or(|x| x.is_finite() && (0.0..=MAX_VOLUME).contains(&x))
}

impl Config {
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.watcher.validate()?;
        self.icecast.validate()?;
        if let Some((name, _)) = self.volumes.iter().find(|(_, v)| !valid_volume(v)) {
            return Err(ConfigError::Invalid(format!("volume of {name} must be between 0 and {MAX_VOLUME}")));
        }
        Ok(())
    }

    /// Reset whatever is invalid to defaults instead of failing.
    /// Returns a description of each fix applied.
    pub fn sanitize(&mut self) -> Vec<String> {
        let mut fixed = Vec::new();
        if let Err(e) = self.watcher.validate() {
            fixed.push(format!("watcher settings reset to defaults ({e})"));
            self.watcher = WatcherSettings::default();
        }
        if let Err(e) = self.icecast.validate() {
            fixed.push(format!("icecast settings reset to defaults ({e})"));
            self.icecast = IcecastSettings::default();
        }
        let before = self.volumes.len();
        self.volumes.retain(|_, v| valid_volume(v));
        if self.volumes.len() != before {
            fixed.push(format!("dropped {} invalid saved volume(s)", before - self.volumes.len()));
        }
        if self.input.as_deref().is_some_and(|s| s.trim().is_empty()) {
            self.input = None;
        }
        self.outputs.retain(|o| !o.trim().is_empty());
        let migrated = self.normalize_devices();
        if migrated > 0 {
            fixed.push(format!("stored {migrated} device name(s) without their network address"));
        }
        fixed
    }

    /// Store every device under its [`device_key`], so a speaker that gets a
    /// new IP address from DHCP is still recognised. Merges duplicates.
    /// Returns how many names changed.
    pub fn normalize_devices(&mut self) -> usize {
        let mut changed = 0;
        let mut key = |name: &str| {
            let k = device_key(name);
            if k != name {
                changed += 1;
            }
            k.to_string()
        };
        if let Some(input) = self.input.take() {
            self.input = Some(key(&input));
        }
        let mut outputs: Vec<String> = Vec::with_capacity(self.outputs.len());
        for o in std::mem::take(&mut self.outputs) {
            let k = key(&o);
            if !outputs.contains(&k) {
                outputs.push(k);
            }
        }
        self.outputs = outputs;
        let mut volumes = BTreeMap::new();
        for (name, v) in std::mem::take(&mut self.volumes) {
            let k = key(&name);
            // On a clash keep the entry saved under the exact key (the newest one).
            if k == name || !volumes.contains_key(&k) {
                volumes.insert(k, v);
            }
        }
        self.volumes = volumes;
        changed
    }
}

/// Whether two node names refer to the same device (see [`device_key`]).
pub fn same_device(a: &str, b: &str) -> bool {
    device_key(a) == device_key(b)
}

/// The part of a PipeWire `node.name` that identifies a device for good.
///
/// Network sinks found by PipeWire's AirPlay discovery are named
/// `raop_sink.<host>.<IP address>.<port>`, e.g.
/// `raop_sink.Sonos-7F3A9C2E64D1.local.192.168.1.57.7000`. The address
/// changes whenever DHCP hands out a new one, so it is cut off:
/// `raop_sink.Sonos-7F3A9C2E64D1.local`. This applies to any device whose name
/// ends in an IPv4 / IPv6 address and a port, whatever the brand. Other names
/// (USB, Bluetooth, onboard audio) are returned unchanged.
pub fn device_key(name: &str) -> &str {
    let Some((head, port)) = name.rsplit_once('.') else { return name };
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
        return name;
    }
    // IPv6: one segment with colons, possibly with a %scope.
    if let Some((host, addr)) = head.rsplit_once('.') {
        let ip = addr.split('%').next().unwrap_or(addr);
        if addr.contains(':') && ip.parse::<std::net::Ipv6Addr>().is_ok() && !host.is_empty() {
            return host;
        }
    }
    // IPv4: the last four segments.
    let mut parts = head.rsplitn(5, '.');
    let octets: Vec<&str> = parts.by_ref().take(4).collect();
    match parts.next() {
        Some(host)
            if !host.is_empty()
                && octets.len() == 4
                && octets.iter().all(|o| !o.is_empty() && o.len() <= 3 && o.parse::<u8>().is_ok()) =>
        {
            host
        }
        _ => name,
    }
}

/// Owns the settings file and broadcasts changes.
pub struct ConfigStore {
    path: PathBuf,
    tx: watch::Sender<Config>,
    write_lock: Mutex<()>,
    last_error: StdMutex<Option<String>>,
}

impl ConfigStore {
    /// Open (or create) `<data_dir>/settings.json`. Never fails: problems are
    /// logged, repaired where possible and exposed via [`Self::last_error`].
    pub fn open(data_dir: impl AsRef<Path>) -> Self {
        let dir = data_dir.as_ref();
        let path = dir.join(SETTINGS_FILE);
        let mut error = None;

        if let Err(e) = std::fs::create_dir_all(dir) {
            tracing::error!(dir = %dir.display(), "cannot create data directory: {e}");
            error = Some(format!("cannot create data directory {}: {e}", dir.display()));
        }

        let (mut config, needs_write) = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(cfg) => (cfg, false),
                Err(e) => {
                    let backup = path.with_extension(format!("json.corrupt-{}", unix_secs()));
                    tracing::error!(
                        path = %path.display(), backup = %backup.display(),
                        "settings file is corrupt ({e}); moving it aside and starting with defaults"
                    );
                    if let Err(e) = std::fs::rename(&path, &backup) {
                        tracing::error!("could not back up corrupt settings: {e}");
                    }
                    (Config::default(), true)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!(path = %path.display(), "no settings file yet, creating one with defaults");
                (Config::default(), true)
            }
            Err(e) => {
                // Unreadable (permissions?) – don't overwrite it; run on defaults.
                tracing::error!(path = %path.display(), "cannot read settings: {e}; using defaults");
                error = Some(format!("cannot read {}: {e}", path.display()));
                (Config::default(), false)
            }
        };

        let fixes = config.sanitize();
        for fix in &fixes {
            tracing::warn!("settings: {fix}");
        }

        let store = Self {
            path,
            tx: watch::channel(config).0,
            write_lock: Mutex::new(()),
            last_error: StdMutex::new(error),
        };
        if needs_write || !fixes.is_empty() {
            store.record(write_atomic(&store.path, &store.get()));
        }
        store
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self) -> Config {
        self.tx.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<Config> {
        self.tx.subscribe()
    }

    /// The most recent persistence problem, if the last write failed.
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().unwrap().clone()
    }

    /// Apply `f` to a copy of the settings, validate, broadcast and persist.
    ///
    /// Validation errors reject the change. A failing *write* does not: the
    /// new settings stay active in memory and the error is reported through
    /// [`Self::last_error`] – the app keeps working either way.
    pub async fn update(&self, f: impl FnOnce(&mut Config)) -> Result<Config, ConfigError> {
        let _guard = self.write_lock.lock().await;
        let mut next = self.get();
        f(&mut next);
        next.normalize_devices();
        next.validate()?;
        if next == *self.tx.borrow() {
            return Ok(next);
        }
        self.tx.send_replace(next.clone());

        let path = self.path.clone();
        let snapshot = next.clone();
        let result = tokio::task::spawn_blocking(move || write_atomic(&path, &snapshot))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e)));
        self.record(result);
        Ok(next)
    }

    fn record(&self, result: std::io::Result<()>) {
        let mut slot = self.last_error.lock().unwrap();
        match result {
            Ok(()) => *slot = None,
            Err(e) => {
                tracing::error!(path = %self.path.display(), "could not save settings: {e}");
                *slot = Some(format!("could not save {}: {e}", self.path.display()));
            }
        }
    }
}

fn unix_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// temp file → fsync → rename, so readers only ever see a complete file.
fn write_atomic(path: &Path, config: &Config) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut json = serde_json::to_vec_pretty(config).expect("settings are always serializable");
    json.push(b'\n');
    let tmp = path.with_extension("json.tmp");
    {
        // The file holds the Icecast password: owner read/write only.
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(&json)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_key_drops_network_addresses_only() {
        for (name, key) in [
            ("raop_sink.Sonos-7F3A9C2E64D1.local.192.168.1.57.7000", "raop_sink.Sonos-7F3A9C2E64D1.local"),
            ("raop_sink.Sonos-7F3A9C2E64D1.local.192.168.1.88.7000", "raop_sink.Sonos-7F3A9C2E64D1.local"),
            ("raop_sink.Living-Room.local.fe80::1c2d:3eff:fe4f:5a6b.7000", "raop_sink.Living-Room.local"),
            ("raop_sink.AppleTV.local.fe80::1%wlan0.7000", "raop_sink.AppleTV.local"),
            // Unchanged: no address in the name.
            ("raop_sink.Sonos-7F3A9C2E64D1.local", "raop_sink.Sonos-7F3A9C2E64D1.local"),
            (
                "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo",
                "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo",
            ),
            ("bluez_output.00_11_22_33_44_55.1", "bluez_output.00_11_22_33_44_55.1"),
            ("alsa_output.pci-0000_00_1f.3.analog-stereo", "alsa_output.pci-0000_00_1f.3.analog-stereo"),
            ("tunnel.pi.local.alsa_output.hdmi", "tunnel.pi.local.alsa_output.hdmi"),
            ("192.168.1.57.7000", "192.168.1.57.7000"),
            ("node.300.20.16.167.7000", "node.300.20.16.167.7000"),
        ] {
            assert_eq!(device_key(name), key, "{name}");
        }
    }

    #[test]
    fn saved_names_with_addresses_are_migrated() {
        let old = "raop_sink.Sonos-7F3A9C2E64D1.local.192.168.1.57.7000";
        let mut c = Config {
            input: Some("alsa_input.usb-x".into()),
            outputs: vec![old.into(), "raop_sink.Sonos-7F3A9C2E64D1.local.192.168.1.88.7000".into()],
            ..Default::default()
        };
        c.volumes.insert(old.into(), NodeVolume { volume: Some(0.12), muted: None });
        let fixes = c.sanitize();
        assert_eq!(fixes.len(), 1, "{fixes:?}");
        assert_eq!(c.outputs, vec!["raop_sink.Sonos-7F3A9C2E64D1.local".to_string()]);
        assert_eq!(c.volumes["raop_sink.Sonos-7F3A9C2E64D1.local"].volume, Some(0.12));
        assert_eq!(c.input.as_deref(), Some("alsa_input.usb-x"));
        assert!(c.sanitize().is_empty(), "already migrated");
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tt-config-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[tokio::test]
    async fn creates_missing_file_and_persists_updates() {
        let dir = temp_dir("roundtrip");
        let store = ConfigStore::open(dir.join("nested"));
        assert!(store.path().exists(), "file is created on first start");
        assert_eq!(store.get(), Config::default());
        assert_eq!(store.last_error(), None);

        let rx = store.subscribe();
        store
            .update(|c| {
                c.input = Some("alsa_input.x".into());
                c.outputs = vec!["raop_sink.y".into()];
                c.volumes.insert("raop_sink.y".into(), NodeVolume { volume: Some(0.4), muted: Some(true) });
                c.watcher.silence_timeout_secs = 42;
            })
            .await
            .unwrap();
        assert!(rx.has_changed().unwrap());

        let reloaded = ConfigStore::open(dir.join("nested")).get();
        assert_eq!(reloaded.input.as_deref(), Some("alsa_input.x"));
        assert_eq!(reloaded.outputs, vec!["raop_sink.y".to_string()]);
        assert_eq!(reloaded.volumes["raop_sink.y"].volume, Some(0.4));
        assert_eq!(reloaded.volumes["raop_sink.y"].muted, Some(true));
        assert_eq!(reloaded.watcher.silence_timeout_secs, 42);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn invalid_update_is_rejected_and_not_applied() {
        let dir = temp_dir("invalid");
        let store = ConfigStore::open(&dir);
        assert!(store.update(|c| c.watcher.threshold_db = 10.0).await.is_err());
        assert_eq!(store.get().watcher.threshold_db, -50.0);
        let on_disk: Config = serde_json::from_str(&std::fs::read_to_string(store.path()).unwrap()).unwrap();
        assert_eq!(on_disk.watcher.threshold_db, -50.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_replaced() {
        let dir = temp_dir("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(SETTINGS_FILE), "{ this is not json").unwrap();

        let store = ConfigStore::open(&dir);
        assert_eq!(store.get(), Config::default());
        let names: Vec<String> =
            std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert!(names.iter().any(|n| n.starts_with("settings.json.corrupt-")), "{names:?}");
        assert!(serde_json::from_str::<Config>(&std::fs::read_to_string(store.path()).unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_values_are_reset_but_the_rest_is_kept() {
        let dir = temp_dir("sanitize");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"input":"in","watcher":{"threshold_db":99},"volumes":{"a":{"volume":7},"b":{"volume":0.5}}}"#,
        )
        .unwrap();

        let cfg = ConfigStore::open(&dir).get();
        assert_eq!(cfg.input.as_deref(), Some("in"));
        assert_eq!(cfg.watcher, WatcherSettings::default());
        assert!(!cfg.volumes.contains_key("a"));
        assert_eq!(cfg.volumes["b"].volume, Some(0.5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_file_uses_defaults_for_the_rest() {
        let cfg: Config = serde_json::from_str(r#"{"input":"foo","watcher":{"latency_ms":100}}"#).unwrap();
        assert_eq!(cfg.input.as_deref(), Some("foo"));
        assert_eq!(cfg.watcher.latency_ms, 100);
        assert_eq!(cfg.watcher.silence_timeout_secs, 15);
        assert!(cfg.streaming_enabled);
    }
}
