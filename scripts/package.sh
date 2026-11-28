#!/usr/bin/env sh
# Build a release tarball (binary + web client + systemd unit) into ./dist.
#
#   scripts/package.sh                              # x86_64
#   scripts/package.sh aarch64-unknown-linux-gnu    # Raspberry Pi 4/5 (64-bit OS)
#
# Runs everything in Docker, so it works from Linux, macOS and Windows (Git Bash / WSL).
# The tarball is assembled inside the Linux container so file permissions
# (the executable bit) survive even when the repo lives on a Windows drive.
set -eu

TARGET="${1:-x86_64-unknown-linux-gnu}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export MSYS_NO_PATHCONV=1

echo ">> building web client"
docker compose run --rm -T --no-deps web sh -c "npm ci --no-audit --no-fund && npm run build"

echo ">> building turntable-streamer for $TARGET"
docker compose run --rm -T --no-deps rust sh -euc "
  cargo build --release --target $TARGET -p turntable-streamer
  STAGE=\$(mktemp -d)/$TARGET
  mkdir -p \$STAGE
  install -m 755 /cargo-target/$TARGET/release/turntable-streamer \$STAGE/
  cp -r web/dist \$STAGE/web
  install -m 644 packaging/systemd/turntable-streamer.service README.md LICENSE \$STAGE/
  find \$STAGE/web -type d -exec chmod 755 {} + && find \$STAGE/web -type f -exec chmod 644 {} +
  mkdir -p dist
  tar -C \$(dirname \$STAGE) --owner=0 --group=0 -czf dist/turntable-streamer-$TARGET.tar.gz $TARGET
"
echo ">> dist/turntable-streamer-$TARGET.tar.gz"
