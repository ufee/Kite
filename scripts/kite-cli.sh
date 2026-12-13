#!/bin/sh
# Builds kite-cli, the AI agents' client (docs/ai-agents.md), in release and puts a copy where `tauri build`
# takes external binaries from: src-tauri/binaries/kite-cli-<target triple>[.exe]. The build lists it only
# through src-tauri/tauri.kite-cli.conf.json, so `tauri dev` and a plain build do not need it.
# Usage: scripts/kite-cli.sh   (run from anywhere, before `npx tauri build`)
set -eu

cd "$(dirname "$0")/../src-tauri"
cargo build --release --locked -p kite-cli
triple=$(rustc -vV | sed -n 's/^host: //p')
ext=
case "$triple" in *windows*) ext=.exe ;; esac
mkdir -p binaries
cp "target/release/kite-cli$ext" "binaries/kite-cli-$triple$ext"
echo "binaries/kite-cli-$triple$ext"
