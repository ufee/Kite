#!/bin/sh
# Packs a macOS release build into the files that go to GitHub Releases:
#   Kite-v<version>-macos-arm64.dmg   Kite.app from `tauri build --bundles app` and a link to /Applications
#   SHA256SUMS.txt
# Usage: scripts/package-macos.sh [out]   (run from the repository root after `npx tauri build --bundles app`)
#
# The dmg is made with dmgbuild (scripts/dmg-settings.py: background, window, icon places), not Tauri's dmg
# bundler: that one lays out the window through Finder with AppleScript, which times out without automation
# rights (CI runners, a session over SSH). dmgbuild 2 needs macOS 15+ to build; the dmg opens on macOS 11+.
# The app is signed ad hoc only (`signingIdentity: "-"` in tauri.conf.json), without notarization.
# There is no .app.tar.gz: Kite on macOS does not update itself, it opens the release page (src-tauri/src/update.rs).
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${1:-release}"
out=$(cd "${1:-release}" && pwd)
version=$(node -p "require('$root/src-tauri/tauri.conf.json').version")
app="$root/src-tauri/target/release/bundle/macos/Kite.app"
dmg="$out/Kite-v$version-macos-arm64.dmg"

[ -d "$app" ] || { echo "No $app: run npx tauri build --bundles app first" >&2; exit 1; }
command -v dmgbuild >/dev/null || { echo "No dmgbuild: pipx install dmgbuild==2.0.0 (the version release.yml uses)" >&2; exit 1; }
codesign --verify --strict "$app"

rm -rf "$out"
mkdir -p "$out"

dmgbuild -s "$root/scripts/dmg-settings.py" -D app="$app" -D root="$root" Kite "$dmg"

# The app inside the image must still carry its signature.
mnt=$(mktemp -d)
hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "$dmg" >/dev/null
trap 'hdiutil detach -quiet "$mnt" || true; rmdir "$mnt" 2>/dev/null || true' EXIT
codesign --verify --strict "$mnt/Kite.app"

cd "$out"
shasum -a 256 Kite-* > SHA256SUMS.txt
ls -l
