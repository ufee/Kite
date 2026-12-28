# User guide

**English** · [Русский](user-guide.ru.md)

Kite is one window with three parts: the server list on the left, two file panes, and a terminal below them. **Ctrl 1 / 2 / 3** switches between files only, both, and terminal only.

## Servers

**+** in the sidebar opens a menu: **New server**, **New group** (an empty one that waits for servers dragged, moved or imported into it), **Paste from clipboard** and **Import from file**. **New server** opens the server card:

| Field | Meaning |
|---|---|
| Name | Short unique name: Latin letters, digits, hyphen. Shown everywhere instead of the address (`code` in [servers.json](servers-json.md)) |
| Group | Group in the sidebar |
| Description | What runs on the server, also searchable |
| Address, Port | IP or domain, port 22 by default |
| Connection | **Direct** by default, or **Via** another saved server (ProxyJump) |
| Users | One or more logins; one is the default. Each user can have its own key: one from `~/.ssh` or any file. **Default** takes the default key below |
| Default key | **Auto**: the OpenSSH agent, then `~/.ssh/id_ed25519`. **Key file**: a chosen file |
| Advanced | Start folder (home by default), keepalive interval |

**Test** checks the connection and login. Kite never sends a password to an unverified host. **Save** works even after a failed test. It only connects if you ask Kite to install an SSH key.

While the list is empty, **Import** under **Add server** brings in a [servers.json](servers-json.md) from another machine.

### Jump hosts (ProxyJump)

Save `office` as **Direct**, choose **Via office** on `edge`, then **Via edge** on `db`. Hover over **Connection** on `db` to see the full route. Kite uses each jump's default user and credentials, then your selected user on `db`. Private keys stay local. Each jump must allow SSH TCP forwarding to the next address. The jump resolves the next host name, so private names work.

**Test** follows the selected route. If a jump's key is unknown, connect to that jump in Kite to verify it first. If any step fails, Kite stops rather than trying a direct connection. A jump cannot point back to the destination or be removed while in use. Reconnect open sessions after changing the route. Transfers to a destination with a jump always pass through Kite, even with direct copying enabled.

### Logging in

- **Key** (recommended). Kite uses the OpenSSH agent and the keys in `~/.ssh`. An encrypted key asks for its passphrase once; tick **Add to the OpenSSH agent** and ssh, git and Kite stop asking. Kite never stores passphrases.
- **Password.** For the default user, saved in Windows Credential Manager, the Linux Secret Service or the macOS Keychain, never in Kite files.
- **Add my SSH key.** Kite uses the password once, adds the selected user's public key to `authorized_keys` and checks login with that key. OpenSSH key files do not need a separate `.pub` file. If installation or login fails, you can still save the server without retrying. Kite discards the password you entered and keeps any previously saved password for the same user.

Two-factor logins (more than one prompt) are not supported.

### Host keys

On the first connection Kite shows the server fingerprint and the command to verify it. Trusted keys go to `~/.ssh/known_hosts`, the same file OpenSSH uses. If a key changes, Kite stops and shows both fingerprints: after a reinstall that is expected, otherwise the connection may be intercepted.

### Groups and search

Servers are sorted by name, by recent use or manually, grouped, and filtered by the search field (code, description, address). Hover a group to get **+** on the right: the new server goes straight into it. Drag a server onto another group to move it there, or between servers to set the order: the sort turns **Manual**. Drag a group by its header to reorder it; the order is kept.

Right-click a group to add a server, collapse or expand it, rename it (an existing name merges the two), export it, import a file into it, copy it as JSON, paste servers into it from the clipboard, or delete it: its servers move to **No group** or go with it. **Paste from clipboard** is live only while the clipboard holds a server list, and it shows the changes before applying them; the sort menu has the same pair for the whole list. Right-click a server to connect as another user, edit, move it to a group (an existing or a new one), copy the address or JSON, disconnect or remove it from the list. Removing touches nothing on the server.

Many servers at once? Import them from a file, see [servers.json](servers-json.md).

### Local tunnels

Right-click a server → **Tunnels** → **Add tunnel**. Choose a name and a TCP destination **as seen by the final SSH server**. For example, `127.0.0.1:5432` means PostgreSQL on that server, not on a jump host. The SSH server must allow forwarding. Local address is always `127.0.0.1`; other programs on this computer can use the port. No LAN, remote or dynamic forwarding.

Select **Start**, then click the active address to copy it. Local port `0` chooses a free port on each start; the saved value remains `0`. A running listener does not guarantee that the service accepts connections. A failed client is reported separately. Hover or focus the ring to stop. Stop before editing. The status bar opens all tunnels, including temporary agent runs.

Auto-start runs once when you explicitly connect as the default user, not on session restore or an agent request. Closing a pane or hiding Kite in the tray keeps tunnels alive. Disconnecting the server, changing its route or quitting closes them. A lost SSH connection requires a new start. Tunnels are local settings, not part of portable server exports. Back up `servers.json` before downgrading: older builds can drop these fields on save.

## File panes

Each pane shows **This PC** or a server. Click a server to open it in the focused pane, **Ctrl + click** to open it in the other one. **Tab** moves focus between panes.

- **Ctrl L** edits the path: `D:\folder` locally, `/path` or `~` on a server. Up from a drive root shows the list of drives.
- The pane menu sets visible columns (size, modified, rights, owner, group) and hidden files (**Ctrl H**).
- Right-click a file: send to the other pane, open, view, edit, copy or move to…, rename, permissions, terminal here, delete.
- Click the name of the selected file again to rename it.
- **Permissions…** sets mode bits or an octal code, optionally recursive. Other users' files need root.
- Local deletes go to the Recycle Bin; server deletes are permanent and ask first.

## Copy and move

- **F5** copies the selection to the other pane, **F6** moves it.
- Drag and drop between panes copies; **Shift + drag** moves.
- Files can be dropped from Explorer onto a pane.

Every copy goes to the **transfer queue** (status bar → **Queue**): progress, pause, resume, cancel, retry. 3 items run at once by default (setting **At once**, 1–5). A lost connection is retried after 1, 3, 10 and 30 s; after a restart unfinished items come back paused.

When a name is taken Kite asks: replace, keep both or skip, with **Remember my choice**. The default is in settings.

Kite skips pipes, sockets, devices and links, and on Windows also what Windows cannot hold (forbidden names, names that differ only in case), and says so in the queue.

### Direct copy between servers

With **Copy directly between servers** on, a server-to-server copy runs `rsync` on the source server, which logs in to the target with your forwarded agent: the data never passes your PC. It needs:

- your key loaded in the OpenSSH agent and accepted on the target;
- `rsync` on both servers (a single file can fall back to `scp`);
- the target's host key already trusted in Kite;
- the source able to reach the target.

The forwarded agent only lists keys and signs, and only while the copy runs. During that time root on the source server can log in anywhere with your keys, so turn it on only for servers you trust. If a direct copy cannot start, Kite offers to copy through itself instead.

## Viewing and editing

- **F3** views a text file up to 10 MB right in the app; **Alt Z** turns line wrap on and off. In settings you can pick an external app instead; a server file then opens as a read-only copy.
- **F4** opens the file in your editor (system default, Notepad++ or VS Code, see settings). A server file is downloaded to a temporary copy; each save uploads it back through the queue.
- If the server file changed while you were editing, Kite asks whose version wins.
- With **Upload edits to the server on save** off, each upload asks first.
- On exit Kite warns about edits not yet uploaded.

## Terminal

The terminal panel holds tabs: a local shell (on Windows PowerShell 7, Windows PowerShell or Command Prompt, on Linux and macOS `$SHELL` or the one set in the settings) or a server shell. **Ctrl `** shows or hides it.

- **Terminal here** in a pane opens a tab in that folder.
- The computer button next to **Terminal only** opens a local shell.
- In terminal-only view a click on a server goes to its tab (a dropped one reconnects) or opens one; **Ctrl + click** always opens a new tab.
- A closed connection shows the reason; **Enter** reconnects.
- Selecting text copies it (setting **Copy on select**).
- **Save terminal history** keeps the last 1000 lines of each tab on this PC; **Open history folder** shows the files.

## Command palette

**Ctrl K** finds servers, folders and commands. Type:

- part of a code, description or address to find a server;
- `user@code` to connect as a specific user;
- `>` to show commands only (view, theme, swap panes, hidden files, new server…).

**Enter** opens in the focused pane, **Alt Enter** in the other one.

## Status bar

- **Queue** (while there are transfers) and **Errors**: the transfer queue.
- **Debug**: the operations log, what Kite did and why it failed. The debug log never contains passwords or file contents; still remove host and user names before sharing it.
- The version: click to copy it for a bug report.

The window layout, open folders and terminals are restored at the next start.
