# Changelog

## v26.12.14

Reach a private service through a local SSH tunnel in Kite, `kite-cli` or MCP.

- Right-click a server and choose **Tunnels** to save a TCP destination and start forwarding through the server’s SSH route, including jump hosts. Set the local port to `0` to pick a free port on each start.
- Kite listens only on `127.0.0.1`. Other programs on this computer can use the port. Click the active address to copy it, or open the status bar’s tunnel list to stop a tunnel.
- `kite-cli tunnel` and MCP can list, start and stop temporary tunnels. Access is off by default. Allow it separately for each group in **Settings → AI agents → Tunnels**.
- Tunnel presets stay on this computer and are not exported. Back up `servers.json` before downgrading: older versions can drop presets when saving.

## v26.12.13

Kite installs the SSH key you selected and lets you save a server even when it is offline.

- **Add my SSH key** uses the default user's key and verifies login with that same key. An OpenSSH key no longer needs a matching `.pub` file. If you used this feature before, review `authorized_keys` on the affected servers: this update does not remove previously added keys.
- **Save** no longer tests the connection. Use **Test** when you want to check it. If you ask Kite to install a key and that fails, you can still save the card without storing the password you entered.
- When opening an SFTP folder or going up takes longer than 100 ms, the row icon fades into a small spinner.
- The empty terminal message and button are centered in the whole panel.

## v26.12.12

Reach private servers through one or more saved SSH jump hosts (ProxyJump).

- Choose **Direct** or **Via** next to the address and port in the server card. Hover over **Connection** to see the full route. Existing connections stay direct.
- **Test**, terminals, SFTP and `kite-cli` follow the same route. If a jump fails, Kite stops instead of trying a direct connection.
- Transfers to a server behind a jump go through Kite, even with direct copying enabled.
- Export and import routes by server code with `jumpServer`. Kite checks for loops and prevents deletion of a jump host still in use.
- `kite-cli --version` now matches the app version.

## v26.12.11

Two small fixes in Settings and the server card.

- **Open history folder** under **Save terminal history** shows the saved terminal history in the file manager.
- A server card that cannot be saved scrolls to the field with the error, such as a taken name, and puts the cursor there, instead of Save looking dead.

## v26.12.10

Agent commands no longer hang on a host key.

- A new host key met by an agent command waits 60 seconds for the trust dialog in Kite, then the command fails with the address and what to do (255 under `--ssh-exit`) instead of waiting forever.
- On a non-standard port a key recorded in `known_hosts` for the plain host name (`host`, not `[host]:port`) counts as known, as in OpenSSH.
- Fixed: after a `kite-cli run` cut off at the host key dialog, the next run on that server failed with a closed connection.

## v26.12.9

AI agents keep server cards current and deploy through `kite-cli run`.

- Every server has a stable id (`kite-cli servers --json`); `--id` works in place of the code and survives a rename.
- `kite-cli update <server>` changes only the host, port or users you name, through the same dialog as adding servers. Users are only added; a host or port change closes open sessions.
- `--stdin` streams binary input up to 1 GiB, so `tar c … | kite-cli run … -- 'tar x …'` works. The dialog says when a command gets a stream.
- `--timeout 0` means no limit, `--no-limit` lifts the 16 MB output cap, `--fresh` runs on a separate SSH session, `--wait-slot` waits for a free slot instead of failing busy.
- `--ssh-exit` gives exit codes like `ssh`: the remote code, or 255 when Kite itself failed.
- The agent log keeps up to 8 MB and on Windows is readable only by you.
- kite-cli 26.12.8 and MCP clients keep working with this Kite; a newer kite-cli against an older Kite says to update.

## v26.12.8

Connect the agent you use.

- **Settings → AI agents** asks which agent you connect: Claude Code, Codex, Cursor, Gemini CLI, VS Code (Copilot) or another one, and shows its own lines to copy.
- `kite-cli skill --install agents` puts the skill into `~/.agents/skills`, read by Codex, Cursor, Gemini CLI and OpenCode; `--install claude` (the default) is for Claude Code.
- Fixed: the skill called `kite-cli` by name, which is not on PATH. It now names the full path.
- The switch reads **Allow AI agents to connect**.

## v26.12.7

AI agents on your servers without your keys, Kite at startup.

- AI agents (Claude Code, Codex, Cursor) run commands on your servers through Kite: the keys and passwords stay in Kite. `kite-cli` comes with Kite and works as a command line with a skill for the agent, or as an MCP server (`kite-cli mcp`).
- **Settings → AI agents**, off by default. Each group is Hidden, List only, Ask, Ask with **Allow for 30 minutes**, or No questions. **Ask to confirm** off lets the Ask groups work without the dialog.
- The dialog shows who asks, the server, the user and the whole command, with invisible and control characters marked. Agents can also propose new servers for a group.
- The status bar shows the agent commands running and stops them in one click. Every agent call is written to `agent-log.jsonl`.
- The tray menu has **Launch at startup** (Windows): Kite starts with the system and waits in the tray.

## v26.12.6

New groups and pastes from the **+** button.

- **+** in the sidebar opens a menu: **New server**, **New group**, **Paste from clipboard** and **Import from file**.
- **New group** makes an empty group that waits for servers dragged, moved or imported into it. It is kept until it gets servers or is deleted from its menu.
- The import picks the group: **As in the file**, any existing group, or **New group…** with its name.
- A clearer server icon.

## v26.12.5

Groups you arrange by hand, servers through the clipboard.

- Drag a server onto another group to move it there, or between servers to set the order: the sort turns **Manual**. The server menu has **Move to group** with the existing groups and a new one.
- The group menu renames a group (an existing name merges the two), exports it, imports a file into it and deletes it: its servers move to **No group** or go with it.
- **Copy JSON** on a server, a group and in the sort menu puts it on the clipboard in the `servers.json` format, without passwords. **Paste from clipboard…** on a group and in the sort menu opens the import with it and shows the changes first; it is live only while the clipboard holds a server list.
- Enter confirms and Esc cancels in every dialog.
- Each user in the server card picks a key from `~/.ssh`, or **Default** with the card's key named next to it. Keys without a `.pub` beside them are listed too.
- In the terminal-only view a click on a server opens its tab (a disconnected one reconnects), Ctrl+click a new one. A PowerShell button sits next to full screen in the terminal.
- Picking a server or its console clears the server search.

## v26.12.4

Kite on macOS (Apple Silicon).

- Kite runs on macOS 11+ on Apple Silicon: `Kite-v…-macos-arm64.dmg`, signed ad hoc, not notarized yet. The dmg opens as a window with an arrow from Kite to Applications. Kite checks for new versions and opens the release page; it does not install them itself.
- Native traffic lights over the title bar, without the logo and the name; a rounded-square icon in the Dock. ⌘Q asks before closing when transfers or edits are unfinished.
- Shortcuts use ⌘ and ⌥ and show them; Ctrl stays with the terminal and text fields (Ctrl C interrupts, ⌘C copies). Hidden files are ⌘⇧. as in the Finder, ⌘H hides Kite.
- Passwords in the macOS Keychain; the system text editor is the default one of macOS (`open -t`), VS Code is found in `/Applications` too.
- Folders on This PC ignore case as APFS does: a case-only rename works, and copying `Readme.md` onto `README.md` asks first.

## v26.12.3

Faster uploads on Windows.

- Large uploads are about a third faster: a 1 GB file goes up at 219 MB/s instead of 158, ahead of OpenSSH `sftp` (200) on the same machine. Kite now gives its connection a 4 MiB send buffer instead of the Windows default of 64 KiB.

## v26.12.2

Updates in one click.

- Kite checks for a new version on start and offers it in a notice and next to the version in the status bar. The installer and the AppImage download it, verify its signature, install it and restart; the portable copy and the tar.gz open the release page. **Settings › Updates** turns the check off and has **Check now**. The check asks GitHub for the latest version and sends nothing about you.
- Versions up to v26.12.1 do not update themselves: install this one by hand once.

## v26.12.1

Linux, the tray and a cleaner upgrade.

- Linux x64: an AppImage and a tar.gz.
- Windows: closing the window hides Kite in the tray, and sessions and transfers keep running. Click the icon or start Kite again to bring the window back. To quit, use **Quit** in the icon menu. **View › Minimize to the tray on close** turns this off.
- Installing a new version over an old one keeps the desktop and Start menu shortcuts and the taskbar pin. The installer no longer opens a second uninstall wizard.

## v26.12

Groups you can work with, not just look at.

- The server count on a group turns into **+** on hover: the new server goes straight into that group.
- Drag a group by its header to reorder it; the order is kept across restarts.
- Right-click a group: **Add server**, **Collapse group** / **Expand group**.

## v26.11.2

Import from the empty server list.

- **Import** under **Add server** while there are no servers: opens the import dialog for `servers.json`.

## v26.11.1

Fixes after the first install.

- The first server opens in the right pane.
- Up from a drive root on This PC shows the list of drives.
- Click the name of the selected file again to rename it; the caret goes to the end of the name.
- Line wrap in the viewer (**Alt Z**).
- **View** setting: the built-in viewer or an external app; a server file opens as a read-only copy.
- **Send** is the first item of the file menu: copy to the other pane.
- **Copy to…** opens the folder picker like **Move to…**.
- The setting is now called **Upload edits to the server on save**.
- The bird in the logo and the shortcut icon is white.

## v26.11

First release, Windows x64.

- Two file panes (this PC or a server over SFTP) and a terminal in one window.
- Server list with groups, search, several users per server, command palette.
- Login by OpenSSH agent, key file or password; host keys shared with OpenSSH `known_hosts`; **Add my SSH key** in one step.
- Transfer queue with pause, resume, retry, reconnect and restore after restart.
- Direct copy between servers with rsync and a filtered agent forward.
- Viewer and editing in an external editor with upload back and conflict check.
- Local (PowerShell, Command Prompt) and server terminals.
- Import and export of the server list as `servers.json`.
- English and Russian, light and dark themes.
- Installer and portable archive.

[Documentation](https://github.com/ufee/Kite/blob/main/docs/README.md)
