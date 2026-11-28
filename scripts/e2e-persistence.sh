#!/usr/bin/env sh
# End-to-end check of settings persistence, run inside the rust dev container:
#   docker compose run --rm --no-deps rust sh scripts/e2e-persistence.sh
# Installs the release binary like a real deployment (/opt/app/turntable-streamer),
# runs it with the mock backend from an unrelated working directory, changes
# settings through the API, restarts it and checks everything came back.
set -eu

APP=/opt/app/turntable-streamer
API=http://127.0.0.1:8099/api
SONOS=raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.42.7000
SONOS_KEY=raop_sink.Sonos-5E8D2A7C91B3.local   # stored without the IP address and port
INPUT=alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo

cargo build --release -q -p turntable-streamer
rm -rf "$APP" && mkdir -p "$APP"
cp /cargo-target/release/turntable-streamer "$APP/"
[ -d web/dist ] && cp -r web/dist "$APP/web"

start() {
  (cd / && "$APP/turntable-streamer" --backend mock --listen 127.0.0.1:8099 >"/tmp/tts-$1.log" 2>&1 &)
  for _ in $(seq 1 50); do curl -sf "$API/health" >/dev/null && return 0; sleep 0.2; done
  echo "server did not start"; cat "/tmp/tts-$1.log"; exit 1
}
stop() { pkill -f "$APP/turntable-streamer"; sleep 0.5; }
check() { if eval "$2"; then echo "  ok   $1"; else echo "  FAIL $1"; FAILED=1; fi; }
FAILED=0
json() { curl -s "$@" -H 'content-type: application/json'; }

echo "== first start (no data dir yet)"
start 1
check "data dir and settings.json created next to the binary" "[ -f $APP/data/settings.json ]"
check "health reports the settings path" "curl -s $API/health | grep -q '\"settings_file\":\"$APP/data/settings.json\"'"

json -X PATCH "$API/config" -d "{\"input\":\"$INPUT\",\"outputs\":[\"$SONOS\"],\"streaming_enabled\":false,
  \"watcher\":{\"threshold_db\":-42,\"silence_timeout_secs\":33,\"attack_ms\":500,\"latency_ms\":80},
  \"icecast\":{\"enabled\":true,\"host\":\"radio.lan\",\"port\":8010,\"mount\":\"/vinyl\",\"bitrate_kbps\":256,\"password\":\"e2e-secret\"}}" >/dev/null
json -X PUT "$API/nodes/57/volume" -d '{"volume":0.35}' >/dev/null
json -X PUT "$API/nodes/57/mute" -d '{"muted":true}' >/dev/null
json -X PUT "$API/nodes/40/volume" -d '{"volume":1.2}' >/dev/null
stop

echo "== settings.json after first run"
cat "$APP/data/settings.json"

echo "== restart"
start 2
sleep 0.5 # let the volume keeper run its first scan
CFG=$(curl -s "$API/config")
NODES=$(curl -s "$API/nodes")
check "input persisted"            "echo '$CFG' | grep -q '\"input\":\"$INPUT\"'"
check "outputs persisted (no IP)"  "echo '$CFG' | grep -q '\"outputs\":\[\"$SONOS_KEY\"\]'"
check "streaming switch persisted" "echo '$CFG' | grep -q '\"streaming_enabled\":false'"
has_all() { for kv in "$@"; do echo "$CFG" | grep -qF "$kv" || return 1; done; }
check "watcher params persisted"   "has_all '\"threshold_db\":-42.0' '\"attack_ms\":500' '\"silence_timeout_secs\":33' '\"latency_ms\":80'"
check "icecast params persisted"   "has_all '\"host\":\"radio.lan\"' '\"port\":8010' '\"mount\":\"/vinyl\"' '\"bitrate_kbps\":256' '\"password_set\":true'"
check "icecast password saved, never served" "grep -q e2e-secret $APP/data/settings.json && ! echo '$CFG' | grep -q e2e-secret"
check "settings.json is owner-only (0600)" "[ \"$(stat -c %a $APP/data/settings.json)\" = 600 ]"
check "output volume+mute restored to the device" "echo '$NODES' | grep -q '\"id\":57,[^}]*\"volume\":0.35,\"muted\":true'"
check "input volume restored to the device"       "echo '$NODES' | grep -q '\"id\":40,[^}]*\"volume\":1.2,'"
stop

echo "== corrupt settings file"
echo '{ broken' > "$APP/data/settings.json"
start 3
check "app still starts and serves" "curl -sf $API/status >/dev/null"
check "corrupt file backed up" "ls $APP/data | grep -q 'settings.json.corrupt-'"
check "fresh valid settings written" "grep -q streaming_enabled $APP/data/settings.json"
stop

echo "== read-only data dir"
rm -rf "$APP/data" && mkdir "$APP/data" && chmod 555 "$APP/data"
if [ "$(id -u)" = 0 ]; then echo "  skip (running as root, permissions not enforced)"; else
  start 4
  check "app still runs with unwritable data dir" "curl -s $API/health | grep -q 'settings_error\":\"could not save'"
  stop
fi
chmod 755 "$APP/data"

[ "$FAILED" = 0 ] && echo "ALL CHECKS PASSED" || { echo "SOME CHECKS FAILED"; exit 1; }
