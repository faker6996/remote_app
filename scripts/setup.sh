#!/usr/bin/env bash
# Installs what is needed to build the project. On Linux this uses apt and asks for sudo.
#   scripts/setup.sh [--packages-only]
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "$(uname)" = Linux ]; then
    if ! command -v apt-get >/dev/null; then
        echo "Install these packages with your package manager; the names below are for Debian and Ubuntu:"
        sudo="echo"
    elif [ "$(id -u)" = 0 ]; then
        sudo=
    else
        sudo=sudo
    fi
    ${sudo:+"$sudo"} apt-get update
    ${sudo:+"$sudo"} apt-get install -y build-essential clang pkg-config patchelf rpm xvfb \
        libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev \
        libasound2-dev libpipewire-0.3-dev \
        gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
fi
[ "${1:-}" = --packages-only ] && exit

for tool in cargo npm; do
    if ! command -v "$tool" >/dev/null; then
        echo "Missing $tool. Install Rust from https://rustup.rs and Node.js 22 from https://nodejs.org" >&2
        exit 1
    fi
done
(cd rd-desktop && npm ci)
echo "Ready. Start everything with scripts/quick-dev.sh"
