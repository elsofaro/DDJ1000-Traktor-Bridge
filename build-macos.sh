#!/bin/bash
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$HERE/build" "$HERE/dist"
# Avoid embedding absolute source and local Cargo paths in published artifacts.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build-home"
export CARGO_TARGET_DIR="$HERE/build/target"
cd "$HERE/bridge"
cargo build --locked --release --target aarch64-apple-darwin
cargo build --locked --release --target x86_64-apple-darwin
lipo -create "$CARGO_TARGET_DIR/aarch64-apple-darwin/release/ddj1000_bridge" "$CARGO_TARGET_DIR/x86_64-apple-darwin/release/ddj1000_bridge" -output "$HERE/build/ddj1000-bridge-1.1"
codesign --force --sign - "$HERE/build/ddj1000-bridge-1.1"
"$HERE/gui/build.sh" "$HERE/build/ddj1000-bridge-1.1" "$HERE/dist/DDJ-1000 Bridge.app"
