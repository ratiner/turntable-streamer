# 🎶 turntable-streamer

Stream your turntable to AirPlay speakers, local sound cards, Bluetooth and other network outputs with **PipeWire**,
and control all of it from a small web app.

Drop the needle and the music starts playing on every speaker you picked. Lift it and, after a short timeout,
everything stops again. No buttons to press.

<table>
  <tr>
    <th>Home</th>
    <th>Settings</th>
  </tr>
  <tr>
    <td valign="top"><img src="docs/screenshots/home.png" alt="Home page: status Streaming, streaming switch on, master volume and two active Sonos outputs, Icecast on air"></td>
    <td valign="top"><img src="docs/screenshots/settings.png" alt="Settings page: live input level meter, input and output selection with volumes, input watcher tuning and Icecast2 settings"></td>
  </tr>
</table>

<sub>A record playing to two AirPlay speakers and Icecast. Captured with the built-in mock backend.</sub>

```
 ┌───────────┐   USB / line-in   ┌───────────────────────── turntable-streamer ─────────────────────────┐
 │ Turntable │ ────────────────▶ │  input watcher ──(signal?)──▶ pw-loopback ─▶ Sonos (AirPlay / RAOP)  │
 └───────────┘                   │        ▲                      pw-loopback ─▶ local sound card        │
                                 │        │ level (pw-record)    pw-loopback ─▶ Bluetooth speaker       │
                                 │  REST API ◀──▶ web app (Vue)    gst-launch ─▶ Icecast2               │
                                 └──────────────────────────────────────────────────────────────────────┘
```

## Features

- **A simple home page** for everyday use:
  - the streaming on/off switch
  - the status: 🟢 **Streaming** (audio detected, loopbacks running), 🔴 **No Signal** (armed, but the input is
    silent), or ⚪ **Disabled** (switched off, or nothing to stream to)
  - the active outputs with their volumes, plus a **master volume** that moves them all together and keeps their
    balance
- **A settings page** for everything else: the live input level meter, input and output selection, volume and mute
  for every device, the input watcher tuning, and Icecast2.
- **Live updates** via server-sent events. The UI never polls, and every open browser sees changes instantly.
- **Pick an input**: any PipeWire source (USB phono preamp, USB codec, line-in, ...).
- **Pick any number of outputs**, grouped as *Network / AirPlay*, *Local*, *Bluetooth* and *Virtual*.
- **Automatic start/stop**: a background watcher meters the input. When the level stays above a threshold it starts
  one `pw-loopback` per output. When the input has been silent for a while it stops every loopback it started.
  Outputs that are offline get no loopback until they reappear, so audio never falls back to the default speaker.
- **Self-healing**: crashed loopbacks restart with back-off. A dead or stalled level meter restarts too. Changes to
  the outputs apply immediately, even mid-record.
- **Icecast2**: while streaming is on, the input is also encoded to MP3 (up to 320 kbps CBR) and sent to your Icecast2
  server with GStreamer. It keeps running between records so listeners stay connected, reconnects by itself if the
  server goes away, and shows its state (*On air*, *Connecting…*, *Not streaming* with the reason) and the listen URL.
- **Installable app (PWA)**: add it to your phone's home screen and it opens full-screen as **Turntable**, with its
  own turntable icon.
- **Mock backend** so you can develop the UI and logic without PipeWire or hardware.
- Ships as one small Rust binary plus static web files. Cross-compiles to arm64 for a Raspberry Pi.

## Requirements (target machine)

Packages on Debian / Raspberry Pi OS (Bookworm or newer):

```sh
# Core: PipeWire, WirePlumber, the RAOP (AirPlay) module and mDNS discovery
sudo apt install pipewire pipewire-audio wireplumber libpipewire-0.3-modules avahi-daemon

# Icecast2 streaming (optional)
sudo apt install icecast2 gstreamer1.0-tools gstreamer1.0-pipewire gstreamer1.0-plugins-base \
  gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly
```

| Package | Used for |
|---------|----------|
| `pipewire`, `pipewire-audio`, `wireplumber` | the audio graph. `pipewire-audio` pulls in `pipewire-bin` (`pw-dump`, `pw-loopback`, `pw-record`) and WirePlumber's `wpctl` |
| `libpipewire-0.3-modules` | `libpipewire-module-raop-discover`, which turns AirPlay speakers into `raop_sink.*` outputs |
| `avahi-daemon` | mDNS, so the RAOP module can find AirPlay speakers on the network |
| `icecast2` | the Icecast server itself (it can also run on another machine) |
| `gstreamer1.0-tools` | `gst-launch-1.0`, which runs the encoder pipeline |
| `gstreamer1.0-pipewire` | `pipewiresrc`, which captures the turntable input |
| `gstreamer1.0-plugins-base` | `audioconvert`, `audioresample` |
| `gstreamer1.0-plugins-good` | `lamemp3enc` (MP3) and `shout2send` (the Icecast client) |
| `gstreamer1.0-plugins-bad`, `-ugly` | extra codecs; not needed by the current pipeline, but handy if you change it |

Then check that it works for the user the service runs as:

- Linux with **PipeWire** and **WirePlumber**. These must work for that user:
  - `wpctl status` lists your devices
  - `pw-loopback` works when you run it by hand, e.g.
    ```sh
    pw-loopback \
      --capture-props='node.target="alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo"' \
      --playback-props='node.target="raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.42.7000"' \
      --latency=60ms
    ```
  - `pw-dump` and `pw-record` are present (they ship with PipeWire, e.g. Debian's `pipewire-bin`)
- For AirPlay: the PipeWire RAOP module, so AirPlay speakers show up as `raop_sink.*`.
  For example, put this in `~/.config/pipewire/pipewire.conf.d/raop.conf`:
  ```
  context.modules = [ { name = libpipewire-module-raop-discover args = { } } ]
  ```
- For Icecast2: a running Icecast server and its **source password** (`<source-password>` in
  `/etc/icecast2/icecast.xml`). This pipeline should work when you run it by hand:
  ```sh
  gst-launch-1.0 pipewiresrc target-object="alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo" ! \
    audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 ! \
    lamemp3enc cbr=true bitrate=320 ! \
    shout2send ip=127.0.0.1 port=8000 password="PASSWORD" mount="/listen"
  ```
  The app runs exactly this pipeline. Host, port, mount, bitrate and password come from the Icecast settings in the UI.

## Install

### 1. Build a release tarball

Everything builds in Docker, so the build machine only needs Docker:

```sh
scripts/package.sh                             # x86_64
scripts/package.sh aarch64-unknown-linux-gnu   # Raspberry Pi 4/5 with a 64-bit OS
```

This produces `dist/turntable-streamer-<target>.tar.gz`, which contains the binary, the built web app and a systemd unit.

### 2. Install it on the target as a systemd user service

PipeWire runs in the user's session, so turntable-streamer runs as a **user** service too. The app is self-contained
in one directory. It finds its web client in `web/` and keeps its settings in `data/`, both next to the executable:

```
/opt/app/turntable-streamer/
├── turntable-streamer      # the binary
├── web/                    # web client (picked up automatically)
└── data/
    └── settings.json       # created on first start
```

```sh
sudo mkdir -p /opt/app
sudo tar xzf turntable-streamer-aarch64-unknown-linux-gnu.tar.gz -C /opt/app
sudo mv /opt/app/aarch64-unknown-linux-gnu /opt/app/turntable-streamer
sudo chown -R "$USER": /opt/app/turntable-streamer      # the service user must be able to write data/

install -Dm644 /opt/app/turntable-streamer/turntable-streamer.service ~/.config/systemd/user/turntable-streamer.service
systemctl --user daemon-reload
systemctl --user enable --now turntable-streamer
sudo loginctl enable-linger "$USER"   # keep running after logout and start at boot
```

The unit uses `Restart=always`, so systemd brings the app back after a crash. To upgrade, replace the binary and `web/`
and keep `data/`.

Open `http://<host>:8080`, pick the input and your outputs, and drop the needle.

Logs: `journalctl --user -u turntable-streamer -f`

### Put it on your phone

The web client is a Progressive Web App called **Turntable**.

- **iPhone / iPad (Safari)**: Share → *Add to Home Screen*. It opens full-screen, and this works over plain
  `http://<host>:8080`.
- **Android (Chrome)**: ⋮ → *Add to Home screen* / *Install app*. Chrome only fully installs a PWA (its own window,
  in the app drawer) when the page is served over **HTTPS**. Over plain HTTP on your LAN you still get the icon and the
  name, but it opens as a browser tab. For the full app, put the server behind HTTPS, for example
  `tailscale serve 8080` or a reverse proxy such as Caddy with a real certificate.

The app needs the server to work, so offline it opens and shows *Reconnecting…* until the server is back. The
service worker only caches the app's own files. It never caches `/api`, so the status you see is always live.

## Configuration

Everything is set from the web UI and **saved automatically** to `data/settings.json` next to the executable. That
includes the input, the outputs, every volume and mute, the streaming switch, the watcher parameters and the Icecast
settings. There is no save button and nothing to edit by hand, but the file is plain JSON if you want to:

```jsonc
{
  "streaming_enabled": true,
  "input": "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo",
  "outputs": ["raop_sink.Sonos-5E8D2A7C91B3.local"],
  "volumes": {                       // last volume / mute set in the UI, per device
    "raop_sink.Sonos-5E8D2A7C91B3.local": { "volume": 0.35, "muted": false }
  },
  "watcher": {
    "threshold_db": -50.0,           // RMS dBFS above which the input counts as "playing"
    "attack_ms": 300,                // how long it must stay above the threshold before streaming starts
    "silence_timeout_secs": 15,      // how long the input must be silent before loopbacks stop
    "latency_ms": 60                 // pw-loopback --latency
  },
  "icecast": {                       // MP3 stream to an Icecast2 server while streaming is on
    "enabled": true, "host": "127.0.0.1", "port": 8000, "mount": "/listen", "bitrate_kbps": 320,
    "password": "PASSWORD"           // source password; set in the UI, never sent back to the browser
  }
}
```

Because the file holds the Icecast password, the app writes it readable by its owner only (`0600`). The password is
never sent back to the web client (the API only reports `password_set: true`) and is masked in the logs. One caveat:
`gst-launch-1.0` takes the password as a command-line argument, so other users on the same machine can see it in
`ps`. Use a dedicated source password, not one you use anywhere else.

(The real file has no comments. Edit it only while the app is stopped, because the app rewrites it on every change.)

How it is stored:

- **Why a JSON file and not SQLite:** the settings are one small document that changes rarely. A JSON file needs no
  schema or migrations, you can read and back it up with any tool, and it adds no native dependency to the arm64
  cross-build.
- **Created automatically:** on first start the app creates `data/` and writes `settings.json` with defaults.
- **Safe writes:** each change is written to a temp file, flushed to disk, then renamed over the old file. A power cut
  leaves either the old file or the new one, never a half-written file.
- **The app always starts:**
  - A corrupt file is moved aside to `settings.json.corrupt-<timestamp>` and replaced with defaults.
  - Invalid values are reset to their defaults and the rest of the settings are kept.
  - If the file can't be written (for example a read-only disk or wrong permissions), the app keeps running with the
    settings in memory and the UI shows a warning banner.
- **Volumes come back:**
  - Saved volumes and mutes are applied again at startup.
  - They are also applied whenever a device reappears, for example an AirPlay speaker waking up or a USB codec being
    re-plugged.
  - Changes made outside the app (`wpctl`, the Sonos app) are left alone while the device stays connected.

**Devices are remembered by a name that survives DHCP.** PipeWire names AirPlay speakers
`raop_sink.<network name>.<IP address>.<port>`, e.g. `raop_sink.Sonos-7F3A9C2E64D1.local.192.168.1.57.7000`, so the
name changes when the router hands out a new IP. The app therefore stores devices without the address
(`raop_sink.Sonos-7F3A9C2E64D1.local`) and looks up the speaker's current full name whenever it starts a loopback.
When a speaker comes back with a new IP, it is picked up automatically, with its saved volume, and playback carries
on. This works for any device whose name ends in an IPv4 or IPv6 address and a port, whatever the brand. Other
names (USB, Bluetooth, onboard audio) contain no address and are stored as they are. Settings saved by older versions
are converted on the first start. Two limits: a speaker that changes its *network name* (e.g. a renamed shairport-sync
Pi) counts as a new device, and two speakers with the same network name are treated as one. A DHCP reservation for
your speakers is still a good idea, since AirPlay itself copes better with fixed addresses.

A selected device that is currently offline (for example a sleeping AirPlay speaker) stays selected and is shown as
*offline* in the UI.

**Tuning the threshold:** put the needle down on a silent run-in groove and watch the level meter. Set the threshold
a few dB above that noise floor.

### Command-line options

| Flag | Env | Default |
|------|-----|---------|
| `--listen` | `TTS_LISTEN` | `0.0.0.0:8080` |
| `--data-dir` | `TTS_DATA_DIR` | `<executable dir>/data` |
| `--web-dir` | `TTS_WEB_DIR` | `<executable dir>/web` if it exists, otherwise API only |
| `--backend` (`pipewire` / `mock`) | `TTS_BACKEND` | `pipewire` |
| `--wpctl`, `--pw-dump`, `--pw-loopback`, `--pw-record`, `--gst-launch` | `TTS_WPCTL`, ..., `TTS_GST_LAUNCH` | tool names on `PATH` |

Set the log level with `RUST_LOG`, e.g. `RUST_LOG=debug`.

## REST API

| Method | Path | Body | Description |
|--------|------|------|-------------|
| GET | `/api/events` | | **Live updates (server-sent events)**, see below |
| GET | `/api/health` | | `{ ok, backend, version, settings_file, settings_error }` |
| GET | `/api/status` | | Watcher state (`streaming` / `no_signal` / `disabled`), reason, input level, running loopbacks, Icecast status |
| GET | `/api/nodes` | | `{ inputs, outputs, missing, master_volume, error }`. Each node has `id`, `name`, `key` (the name settings use, without a network address), `description`, `kind`, `volume`, `muted`, `selected`. `missing` lists selected keys not present right now |
| PUT | `/api/nodes/{id}/volume` | `{ "volume": 0.8 }` | `wpctl set-volume` (0.0–1.5), saved per device |
| PUT | `/api/nodes/{id}/mute` | `{ "muted": true }` | `wpctl set-mute`, saved per device |
| PUT | `/api/outputs/volume` | `{ "volume": 0.6 }` | Master volume. Scales all active outputs so the loudest one ends up at `volume` and the balance between them stays the same |
| GET | `/api/config` | | Current configuration. `icecast.password` is replaced by `icecast.password_set` |
| PATCH | `/api/config` | any subset, e.g. `{ "outputs": ["raop_sink..."] }` | Validates, saves and applies the change immediately. `{"input": null}` clears the input. `{"icecast": {"password": "..."}}` sets the Icecast password (`""` clears it) |

Errors come back as `{ "error": "..." }` with a matching 4xx or 5xx status.

### Live updates: `GET /api/events`

The UI gets all its state from one [server-sent events](https://developer.mozilla.org/docs/Web/API/Server-sent_events)
stream. Commands are sent as normal REST calls.

**Why SSE and not WebSocket:** data only flows from the server to the browser. SSE is plain HTTP, works through
reverse proxies, and the browser's `EventSource` reconnects on its own.

On connect the server sends a full snapshot. After that it sends changes:

| Event | Payload | Sent |
|-------|---------|------|
| `status` | same as `GET /api/status` | on change, at most 5 times per second |
| `config` | same as `GET /api/config` | when the settings change |
| `nodes` | same as `GET /api/nodes` | when devices, volumes or the selection change |
| `health` | same as `GET /api/health` | on connect and after settings changes |

```sh
curl -N http://<host>:8080/api/events
```

One background task scans the PipeWire graph every 2 seconds for everyone. The watcher, the API, the event stream and
the volume keeper all read that shared scan, so extra browser tabs don't add `pw-dump` calls.

## Architecture

A Cargo workspace with small crates that each do one job:

| Crate | Responsibility |
|-------|----------------|
| [`tt-pipewire`](crates/tt-pipewire) | **The only code that talks to PipeWire.** Wraps `pw-dump` (listing nodes), `wpctl` (volume and mute), `pw-loopback` (routes) and `pw-record` (level metering) and `gst-launch-1.0` (the Icecast encoder) behind the `AudioBackend` trait. Also contains `MockBackend`; its Icecast stream fails with the password `wrong`, so you can test the error display. |
| [`tt-config`](crates/tt-config) | Settings model, validation and repair, atomic JSON persistence in `data/settings.json`, change broadcast (`tokio::watch`). |
| [`tt-watcher`](crates/tt-watcher) | The input watcher: signal detection (threshold, attack, hold), loopback supervision with back-off, and status publishing. Also the shared node feed (one scan of the audio graph for everyone) and the volume keeper, which re-applies saved volumes. |
| [`tt-icecast`](crates/tt-icecast) | Decides when the Icecast stream runs (streaming switch, settings, input present) and supervises it: restarts with back-off, reports `state` and `error`. |
| [`tt-api`](crates/tt-api) | axum REST API and the server-sent events stream. It also serves the built web app. |
| [`turntable-streamer`](crates/turntable-streamer) | The binary that wires everything together, with CLI flags and graceful shutdown (stops all loopbacks). |
| [`web/`](web) | Vue 3 + Vue Router + Vite + Tailwind CSS 4 + axios single-page app. It has a home page and a settings page, and a shared live store fed by `EventSource`. |

How the watcher works:

1. It records the input with `pw-record --format s16 --rate 48000 --channels 2 -` and computes the RMS and peak level
   every 100 ms.
2. When the RMS stays at or above `threshold_db` for `attack_ms`, the signal counts as **present**.
3. While the signal is present and streaming is enabled, it starts one `pw-loopback` per selected output and keeps it
   running.
4. After `silence_timeout_secs` with no level above the threshold, it stops (SIGTERM, then SIGKILL) every loopback it
   started.

Icecast works differently: it follows the **streaming switch**, not the signal. While streaming is on and Icecast is
enabled, one `gst-launch-1.0` pipeline runs all the time and sends silence between records, so listeners don't get
disconnected. It is not started while the input device is missing, so `pipewiresrc` can't fall back to another
microphone. If the encoder exits (server down, wrong password), the error is shown in the UI and it is retried with a
growing back-off (3 s up to 60 s). Changing a setting restarts it right away.

Its child processes are `kill_on_drop`, and loopbacks and the Icecast encoder are stopped on shutdown, so it never
leaves orphan `pw-loopback` or `gst-launch-1.0` processes behind.

## Development

You only need Docker. A Rust toolchain or Node.js on the host is optional.

```sh
# Rust: tests, lints, formatting
docker compose run --rm rust cargo test --workspace
docker compose run --rm rust cargo clippy --workspace --all-targets -- -D warnings
docker compose run --rm rust cargo fmt --all
docker compose run --rm --no-deps rust sh scripts/e2e-persistence.sh   # settings persistence end-to-end

# Build the web app once, then run the daemon with the MOCK backend on http://localhost:8080
docker compose run --rm --no-deps web sh -c "npm install && npm run build"
docker compose up rust

# Or work on the UI with hot reload on http://localhost:5173 (proxies /api to the rust service)
docker compose up
```

The app icons are generated from one piece of artwork in [`web/scripts/icons.mjs`](web/scripts/icons.mjs). After
changing it, run `docker compose run --rm --no-deps web npm run icons` and commit the files it writes to `web/public/`.

On Windows with Git Bash, set `MSYS_NO_PATHCONV=1` so Docker paths aren't rewritten.

The mock backend simulates a turntable: 40 s of "music", then 30 s of silence, repeating. It provides fake inputs and
outputs (USB codec, Sonos via AirPlay, Bluetooth, ...), so you can watch the whole green → red flow without hardware.

## Roadmap

- [x] Icecast2 streaming (MP3 via GStreamer)
- [ ] Icecast: Ogg/Opus option, stream name and description
- [ ] Optional authentication for the web UI
- [ ] Per-output latency and delay compensation for multi-room sync

## Contributing

Issues and pull requests are welcome. Please run `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test` (see
*Development*) before you open a PR.

## License

[MIT](LICENSE)
