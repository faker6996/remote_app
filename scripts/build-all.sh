#!/usr/bin/env bash
# Builds the server and the installers of the app for this system.
#   VITE_SIGNALING_URL=wss://rd.example.com scripts/build-all.sh     # the app uses this server
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --locked -p rd-signaling
(cd rd-desktop && npm ci && npx tauri build)
echo
echo "Server:     target/release/rd-signaling"
echo "Installers: rd-desktop/src-tauri/target/release/bundle/"
