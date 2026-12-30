#!/usr/bin/env bash
# Builds the server and the installers of the app for this system.
#   VITE_SIGNALING_URL=wss://rd.example.com scripts/build-all.sh
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -z "${VITE_SIGNALING_URL:-}" ]; then
    echo "Note: VITE_SIGNALING_URL is not set, so the app will look for its server on this computer."
fi
cargo build --release --locked -p rd-signaling
(cd rd-desktop && npm ci && npx tauri build)
echo
echo "Server:     target/release/rd-signaling"
echo "Installers: rd-desktop/src-tauri/target/release/bundle/"
