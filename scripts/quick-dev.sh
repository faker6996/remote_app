#!/usr/bin/env bash
# Starts the signaling server and the app, which reloads when the code changes. Ctrl+C stops both.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build -p rd-signaling
target/debug/rd-signaling &
server=$!
trap 'kill "$server" 2>/dev/null || true' EXIT
cd rd-desktop
npm run tauri dev
