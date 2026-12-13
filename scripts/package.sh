#!/bin/sh
# Packs a Linux release build into the files that go to GitHub Releases:
#   Kite-v<version>-amd64.AppImage  AppImage built by `tauri build --bundles appimage`, WebKitGTK inside
#   Kite-v<version>-amd64.tar.gz    Kite/kite from the same build and Kite/kite-cli, the AI agents' client;
#                                   WebKitGTK 4.1 comes from the system
#   SHA256SUMS.txt
# Usage: scripts/package.sh [out]   (run from the repository root after `npx tauri build --bundles appimage`
#                                    and scripts/kite-cli.sh)
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out=$(realpath -m "${1:-release}")
version=$(node -p "require('$root/src-tauri/tauri.conf.json').version")
target="$root/src-tauri/target/release"

rm -rf "$out"
mkdir -p "$out"
cp "$target/bundle/appimage/Kite_${version}_amd64.AppImage" "$out/Kite-v$version-amd64.AppImage"

# The archive holds one folder, so unpacking it never spills files next to others.
# No data/.kite-portable: the copy keeps the usual per-user folders and may live in /opt.
stage=$(mktemp -d)
mkdir "$stage/Kite"
cp "$target/kite" "$stage/Kite/kite"
cp "$target/kite-cli" "$stage/Kite/kite-cli"
cp "$root/LICENSE" "$stage/Kite/LICENSE.txt"
cp "$root/THIRD_PARTY_LICENSES.txt" "$stage/Kite/THIRD_PARTY_LICENSES.txt"
tar -czf "$out/Kite-v$version-amd64.tar.gz" -C "$stage" --owner=0 --group=0 Kite
rm -rf "$stage"

cd "$out"
sha256sum Kite-* > SHA256SUMS.txt
ls -l
