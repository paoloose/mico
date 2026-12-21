#!/bin/sh
# The full gate: formatting, lints, all tests, and the integration tests with the real-time
# allocation check, and macOS and Windows compile checks when those targets are installed. Plugin tests are skipped unless scripts/fetch-test-plugins.sh ran.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets -q -- -D warnings
cargo test --workspace -q
cargo test -p mico-daemon --features rt-check --test pipewire --test routing_audio -q
if rustup target list --installed 2>/dev/null | grep -q aarch64-apple-darwin; then
    sh scripts/check-macos.sh
else
    echo "skipping the macOS check: rustup target add aarch64-apple-darwin"
fi
if rustup target list --installed 2>/dev/null | grep -q x86_64-pc-windows-msvc; then
    sh scripts/check-windows.sh
else
    echo "skipping the Windows check: rustup target add x86_64-pc-windows-msvc"
fi
if rustup target list --installed 2>/dev/null | grep -q aarch64-pc-windows-msvc; then
    sh scripts/check-windows.sh aarch64-pc-windows-msvc
fi
if [ "$(uname -sm)" = "Linux x86_64" ]; then
    sh scripts/test-update-recovery.sh
    if command -v xvfb-run >/dev/null && command -v xdotool >/dev/null &&
        command -v xprop >/dev/null && command -v import >/dev/null &&
        command -v desktop-file-validate >/dev/null && command -v python3 >/dev/null &&
        command -v openssl >/dev/null; then
        cargo build -q -p mico-gui
        xvfb-run -a -s '-screen 0 1360x900x24' sh scripts/test-updates.sh
    else
        echo "skipping graphical updater smoke (see docs/development.md)"
    fi
fi
echo "all checks passed"
