# Development

**English** · [Русский](development.ru.md)

## Requirements

- Node.js 22.12+
- Stable Rust and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) (for the desktop app only)
- Windows 10 or 11 with WebView2, or Linux with WebKitGTK 4.1: on Debian and Ubuntu `libwebkit2gtk-4.1-dev libxdo-dev librsvg2-dev build-essential`, on Arch `webkit2gtk-4.1 base-devel`; or macOS 11+ on Apple Silicon with the Xcode Command Line Tools

## Commands

```bash
npm install
npm run ui      # interface only, browser at http://localhost:5174, mock backend
npm run dev     # desktop app with hot reload of the UI
npm run check   # UI type check
npm run build   # release build; on Windows also the NSIS installer
npx tauri build --bundles appimage   # Linux AppImage; scripts/package.sh adds the tar.gz
npx tauri build --bundles app        # macOS Kite.app, signed ad hoc; scripts/package-macos.sh packs the dmg (needs dmgbuild 2.0.0 and macOS 15+)
```

`npm run dev` and the builds first run `scripts/third-party.mjs`; a bare `cargo` in `src-tauri/` needs it once, since the bundle resources include `THIRD_PARTY_LICENSES.txt`.

Core checks, from `src-tauri/`:

```bash
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Conventions

- Code comments in English.
- Interface strings are written in Russian in the code and translated in `ui/src/i18n/en.ts`. A new string needs an entry there.
- Errors from the core carry a code and values; the UI words them.
- Dependencies are pinned; `--locked` everywhere.
- Changes go through a pull request; see [CONTRIBUTING.md](../CONTRIBUTING.md).

## CI

Every push to `main` and every pull request runs:

1. Secret scan.
2. UI build, third-party license generation (`scripts/third-party.mjs`), Clippy and tests on Windows, Linux and macOS.

## Release

1. Set the version in `src-tauri/tauri.conf.json` (the tag is checked against it) and the same in `src-tauri/Cargo.toml`, `src-tauri/crates/kite-cli/Cargo.toml` and `src-tauri/crates/kite-agent-proto/Cargo.toml` (`kite-cli --version` and MCP report it), then run `cargo check` in `src-tauri` to update `Cargo.lock`.
2. Add a `## v<version>` section to `CHANGELOG.md` (a trailing `.0` is dropped: `## v26.11`). It becomes the release notes; without it the build fails.
3. Push a tag `v<version>`. A tag that does not match the version fails the build.
4. GitHub Actions builds from a clean state (no caches) and opens a draft release with:
   - `Kite-v<version>-setup.exe`: per-user NSIS installer;
   - `Kite-v<version>-portable.zip`: `Kite.exe` with `data\.kite-portable` (`scripts/package.ps1`);
   - `Kite-v<version>-amd64.AppImage` and `Kite-v<version>-amd64.tar.gz`: `Kite/kite`, without the portable marker (`scripts/package.sh`);
   - `Kite-v<version>-macos-arm64.dmg`: `Kite.app` signed ad hoc, not notarized, in a window with the background `brand/dmg-background.svg` (rendered to the PNGs next to it) and an arrow to Applications (`scripts/package-macos.sh` with dmgbuild and `scripts/dmg-settings.py`; Tauri's dmg bundler drives Finder through AppleScript and times out on CI). Optional: if the macOS build fails, the release goes out without it, with a warning in the run and a line in the notes, and Macs stay on their version;
   - `SHA256SUMS.txt` for all of them;
   - `latest.json`: the version, the notes and the updater signatures of the installer, the AppImage and the macOS dmg (when there is one); macOS only reads the version and opens the release page (`scripts/updater.mjs`, with the `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` secrets).
5. Check the draft and publish it. Installed copies see the new version only once it is published: they read `latest.json` of the latest release.
