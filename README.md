<p align="center">
  <img src="brand/kite.svg" width="104" height="104" alt="Kite logo">
</p>

<h1 align="center">Kite</h1>

<p align="center">
  SSH and SFTP in one window: two file panes and a terminal side by side, for people who keep a lot of servers.
</p>

<p align="center">
  <a href="https://github.com/ufee/Kite/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ufee/Kite?style=flat-square&label=release&color=D4422B"></a>
  <img alt="Windows and Linux, x64; macOS, Apple Silicon" src="https://img.shields.io/badge/Windows%20%7C%20Linux%20%7C%20macOS-x64%20%7C%20arm64-30343F?style=flat-square">
  <img alt="Windows installer of about 3.8 MB" src="https://img.shields.io/badge/setup-3.8%20MB-30343F?style=flat-square">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-30343F?style=flat-square"></a>
</p>

<p align="center"><b>English</b> · <a href="README.ru.md">Русский</a></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-en-dark.png">
  <img alt="Kite: local files and a server side by side, terminal below" src="docs/screenshot-en-light.png">
</picture>

## Strengths

- **Everything in one window.** Two file panes and terminal tabs side by side; one SSH connection per server and user carries both. **Terminal here** opens a shell in the pane's folder.
- **Fast: asynchronous SFTP pipelining.** Kite does not wait for each reply before the next request: up to 128 requests of 64 KiB are in flight per connection, so on a distant server the round trip holds the speed back far less. Folder listings and the viewer read the same way. Measured on v26.12.1 against OpenSSH `sftp` (OpenSSH 10.0 in Docker on the same Windows 11 PC, aes128-gcm, median of 3 runs): a 1 GB download at 174 MB/s vs 164, a download of 1000 files of 4 KB 4.6× faster, 40× faster over a link with a 40 ms round trip. Since v26.12.3 a single 1 GB upload is faster too: 219 MB/s vs 200 (the server writes it to RAM, median of 6 runs).
- **Copying does not block work.** Several files at once, 1–5 queue items in parallel, all on connections of their own, so a big copy does not slow down browsing or typing.
- **Direct server-to-server copy.** `rsync` runs on the source server with your forwarded agent, only while the copy runs: the data never passes your PC. If it cannot start, Kite offers to copy through itself.
- **Edit server files in your own editor.** **F4** opens a server file in the system default editor, Notepad++ or VS Code; every save goes back to the server on its own. If the server copy changed meanwhile, Kite asks whose version wins, and on exit it warns about edits not uploaded yet.
- **From password to key in one step.** **Add my SSH key** takes the server password once: Kite appends your public key to `authorized_keys`, checks a key login and forgets the password.
- **No telemetry.** No account, no analytics. Kite talks only to the servers you add and, to check for updates, to GitHub; the check sends nothing about you and can be turned off.
- **A queue that survives failures.** Pause, resume, cancel, retry; a lost connection is retried after 1, 3, 10 and 30 s, and unfinished items come back after a restart.
- **Made for many servers.** Groups you sort by drag and drop, search by name, description and address, a **Ctrl K** palette, import from [servers.json](docs/servers-json.md) or straight from the clipboard: copy a server or a group as JSON, paste it into another group or another Kite.
- **Switch user in two clicks.** A server keeps several logins, each with its own key. The user chip in the pane header lists them: pick one and the pane reopens as that user. The same from the server's menu in the sidebar, or `user@code` in the palette.
- **Jump hosts (ProxyJump).** Pick another saved server in the [server card](docs/user-guide.md#jump-hosts-proxyjump). Kite follows the chain for terminals, files and CLI commands.
- **Works with your OpenSSH setup.** The same `~/.ssh/known_hosts`, the OpenSSH agent and the keys in `~/.ssh`.
- **Careful with secrets.** Passwords live in the OS keychain, passphrases are never stored, neither reaches the log; the interface has no file system access.
- **Local SSH tunnels.** Reach a private service via a saved route on a loopback-only TCP port. [How to use tunnels](docs/user-guide.md#local-tunnels).
- **AI agents without your keys.** Claude Code, Codex or Cursor list your servers and run commands through Kite: `kite-cli` with a skill, or MCP. Kite logs in itself and returns only the output; off by default, a mode for each group, and a command you confirm in Kite unless you choose otherwise. See [AI agents](docs/ai-agents.md).
- **Small.** A Rust core in the system WebView: v26.12.2 is a 4.8 MB installer on Windows and a 7.6 MB `tar.gz` on Linux.

Not there yet: port forwarding, two-factor logins, signed builds.

## Install

Download from [Releases](https://github.com/ufee/Kite/releases). `SHA256SUMS.txt` in each release lists the checksums of its files.

### Windows

- `Kite-v…-setup.exe` installs for the current user, no administrator rights needed.
- `Kite-v…-portable.zip` runs from any folder. Settings, servers and the session stay in `Kite\data` next to `Kite.exe`; remove that folder and the copy uses the usual per-user folders, like an installed one.

Both use the WebView2 runtime that ships with Windows 10 and 11. Passwords and key passphrases are kept in Windows Credential Manager, host keys in `~/.ssh/known_hosts`, shared with OpenSSH, in both cases.

Until the builds are code-signed, SmartScreen may warn about an unknown publisher: choose **More info**, then **Run anyway**.

### Linux

- `Kite-v…-amd64.AppImage` runs on any distribution and carries WebKitGTK inside: `chmod +x`, then run it.
- `Kite-v…-amd64.tar.gz` is a `Kite` folder with the `kite` binary; unpack it anywhere, `/opt` included. It needs WebKitGTK 4.1 from the distribution: `libwebkit2gtk-4.1-0` on Debian and Ubuntu, `webkit2gtk-4.1` on Arch, `webkit2gtk4.1` on Fedora.

Both need glibc 2.39 or newer (Ubuntu 24.04, Debian 13, Fedora 40 and later) and keep settings, servers and the session in the usual per-user folders.

Passwords are kept by the Secret Service (GNOME Keyring, KWallet); without one, a password is not saved: Kite uses it once to add your SSH key to the server. The local terminal runs `$SHELL` unless the settings name another shell.

Kite finds the OpenSSH agent through `SSH_AUTH_SOCK`, like `ssh` does. If **Settings → Connections** says the agent is not running, start one (the `ssh-agent` user service of your distribution, or the SSH agent of GNOME Keyring), make sure the desktop session exports `SSH_AUTH_SOCK`, then restart Kite. Without the agent, key files still work: pick the file in the server card, since **Auto** only tries `~/.ssh/id_ed25519`. A copy between servers then goes through Kite instead of directly.

To remove Kite, uninstall it in **Settings → Apps**; a portable copy goes away with its folder.

### macOS

- `Kite-v…-macos-arm64.dmg`: open it and drag **Kite** to **Applications**. Apple Silicon (M1 and later), macOS 11 or newer.

The app is not notarized yet: on the first launch macOS says it cannot verify the developer. Open **System Settings → Privacy & Security** and choose **Open Anyway**, or run `xattr -dr com.apple.quarantine /Applications/Kite.app`.

Passwords and key passphrases are kept in the macOS Keychain; after you replace Kite with a new version macOS may ask once more whether Kite may use them. Kite finds the OpenSSH agent through `SSH_AUTH_SOCK`, which macOS sets up itself. The local terminal runs `$SHELL` (zsh by default) as a login shell. Shortcuts use ⌘ where Windows and Linux use Ctrl, and ⌥ for Alt; Ctrl stays with the terminal (Ctrl C interrupts).

Kite tells you about a new version and opens its release page: download the new dmg and drag **Kite** to **Applications** again, replacing the old one. To remove it, move **Kite** from **Applications** to the Bin.

## Documentation

[User guide, shortcuts, settings, import format, architecture](docs/README.md).

## Stack

- [Tauri 2](https://tauri.app) shell, Rust core (`src-tauri/`)
- Vue 3 + TypeScript + Vite interface (`ui/`), [xterm.js](https://xtermjs.org) terminal
- Windows (WebView2), Linux (WebKitGTK) and macOS (WKWebView)

## Development

Requirements: Node.js 22.12+ and, for the desktop shell, a stable Rust toolchain with the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

```bash
npm install
npm run ui      # interface only, in a browser at http://localhost:5174
npm run dev     # desktop app
npm run check   # type check
npm run build   # release build
```

In the browser the app runs on the mock backend, so everything except window controls works without a server.

A tag `v<version>` (it must match the version in `src-tauri/tauri.conf.json`) builds the installer and the portable archive in GitHub Actions and opens a draft release; the steps are in [docs/development.md](docs/development.md#release). See [CONTRIBUTING.md](CONTRIBUTING.md) before sending a change and [SECURITY.md](SECURITY.md) to report a vulnerability.

## Code signing policy

Releases are not code-signed yet. They are built from a tagged commit of this repository by the [Release workflow](.github/workflows/release.yml), and `SHA256SUMS.txt` in each release lists the checksums of its files.

Privacy policy: this program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. Kite connects only to the servers you add and sends no telemetry. On start it asks GitHub Releases for the latest version, sending nothing about the user; **Settings › Updates** turns this off.

## License

The source code is released under the [MIT License](LICENSE).

The fonts Inter and JetBrains Mono are under the SIL Open Font License 1.1. Their license texts, together with those of every Rust crate and npm package in the build, are in `THIRD_PARTY_LICENSES.txt` next to the installed app, generated by `scripts/third-party.mjs`.

The name **Kite** and the logo (files in `brand/` and the application icons in `src-tauri/icons/`) are not covered by the MIT License. You may not use them for your own products or forks without permission; please rename and rebrand a fork you distribute.
