#!/usr/bin/env bash
set -eu
repo_root=$(cd "$(dirname "$0")/.." && pwd)
receiver_target="$repo_root/target"
cargo build --manifest-path "$repo_root/Cargo.toml" --locked --release --target wasm32-unknown-unknown --target-dir "$receiver_target" --example browser-receiver
install -Dm644 "$receiver_target/wasm32-unknown-unknown/release/examples/browser_receiver.wasm" "$TRUNK_STAGING_DIR/reports/browser-receiver.wasm"
web_root="$repo_root/viewer/web"
if [[ -d "$web_root/ephemerides" ]]; then
  mkdir -p "$TRUNK_STAGING_DIR/ephemerides"
  cp -R "$web_root/ephemerides/." "$TRUNK_STAGING_DIR/ephemerides/"
fi
if [[ -f "$web_root/starlink.tle" ]]; then
  cp "$web_root/starlink.tle" "$TRUNK_STAGING_DIR/"
fi
capture_name=Starlink_Downlink_IQ_250MSps
cargo run --quiet --locked --release --manifest-path "$repo_root/Cargo.toml" --target-dir "$receiver_target" --example capture_waterfall -- "$repo_root/data" "$TRUNK_STAGING_DIR/reports/reference-waterfall.bin" "$TRUNK_STAGING_DIR/reports/reference-symbols"
if [[ -f "$repo_root/data/$capture_name.bin" && -f "$repo_root/data/$capture_name.sigmf-meta" ]]; then
  mkdir -p "$TRUNK_STAGING_DIR/captures"
  cp "$repo_root/data/$capture_name.bin" "$repo_root/data/$capture_name.sigmf-meta" "$TRUNK_STAGING_DIR/captures/"
fi
