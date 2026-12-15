# Settings and data

**English** · [Русский](settings.ru.md)

## Settings

Open with **Ctrl ,** or the gear in the title bar.

| Section | Setting | Default |
|---|---|---|
| View | Language | System language (English or Russian) |
| | Theme: dark, light, system | Dark |
| | Window: files, both, terminal | Both |
| | Terminal font (12–16 px) | 13 |
| | Minimize to the tray on close (Windows). Sessions and transfers keep running; quit from the tray icon menu. "Launch at startup" in the same menu starts Kite at sign-in, waiting in the tray | On |
| Connections | Check host keys | On. Off means a spoofed server goes unnoticed |
| | Copy directly between servers | Off. See [direct copy](user-guide.md#direct-copy-between-servers) |
| Servers | Import and export | |
| AI agents | Allow AI agents to connect, confirmation, a mode for each group. See [AI agents](ai-agents.md) | Off; confirm on; every group hidden |
| Transfers | At once (1–5) | 3 |
| | If the name is taken: ask, replace, keep both, skip | Ask |
| | Keep file dates when copying | On |
| View | App: built-in, system default, Notepad++, VS Code. A server file opens as a read-only copy | Built-in |
| Editor | App: system default, Notepad++, VS Code | System default |
| | Upload edits to the server on save | On |
| Terminal | Local shell. Windows: PowerShell 7, Windows PowerShell, Command Prompt. Linux and macOS: path to a shell | Windows: PowerShell 7. Linux and macOS: `$SHELL` |
| | Copy on select | On |
| | Save terminal history | Off |
| Updates | Check for updates on start. Only a request to GitHub, nothing about you | On |

The Connections section also shows whether the OpenSSH agent is running and how many keys it holds.

## Updates

Five seconds after start Kite reads `latest.json` of the latest GitHub release. If there is a newer version, a notice and a button next to the version in the status bar offer it; **Settings › Updates › Check now** checks by hand.

- The Windows installer and the AppImage update themselves: Kite downloads the new version, checks its signature, installs it and restarts. Before that it asks, and warns if transfers are running or edits are not uploaded yet.
- The portable copy, the tar.gz and Kite on macOS only open the release page: download and replace the files yourself (on macOS drag Kite from the new dmg to Applications).

A download without a valid signature from the Kite release key is refused.

## Where data is kept

| What | Where |
|---|---|
| Servers, settings, session, transfer queue, terminal history | `%APPDATA%\io.github.ufee.kite\` |
| Temporary copies of files being edited, WebView cache | `%LOCALAPPDATA%\io.github.ufee.kite\` |
| Passwords | Windows Credential Manager, the Linux Secret Service or the macOS Keychain, one entry per server (its default user) |
| Host keys | `~/.ssh/known_hosts`, shared with OpenSSH |
| Keys | `~/.ssh` and the OpenSSH agent; Kite only reads them |

Files in the data folder:

- `servers.json`: the server list, without passwords
- `settings.json`: settings and window layout
- `session.json`: open panes, folders and terminals
- `transfers.json`: the transfer queue
- `terms/`: terminal history, one `<tab>.ansi` file per tab, only with **Save terminal history** on; **Open history folder** under the setting shows it
- `agent.json`: what AI agents may do; `agent-log.jsonl`: their calls, commands in plain text (see [AI agents](ai-agents.md))

Every write is atomic. A file that no longer parses is renamed aside (`settings.json` → `settings.bad`) and Kite starts without it.

Key passphrases are never saved. The debug log is kept in memory only and is not written to disk.

## Portable mode

The portable archive has `Kite\Kite.exe` and `Kite\data\.kite-portable`. While that marker file exists, everything Kite writes (data, edit copies, WebView cache, window position) stays in `Kite\data`. Passwords and host keys still go to Credential Manager and `~/.ssh/known_hosts`: they belong to the user, not to a copy of the app.

The folder must be writable, so not under Program Files or on a read-only drive; otherwise Kite says so and exits. Delete `data\.kite-portable` and the copy behaves like an installed one.

## Moving to another PC

1. **Import and export → Export** saves `servers.json` (groups, servers, users, key names; no passwords or keys). Start folder, keepalive and the default key mode are not exported: import sets home, 30 s and Auto.
2. Copy your `~/.ssh` keys separately.
3. On the new PC: **Import**, then confirm each new host key on the first connection, and enter passwords again where needed.
