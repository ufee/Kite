# AI agents

**English** · [Русский](ai-agents.ru.md)

Kite lets an AI agent (Claude Code, Codex, Cursor, any MCP client or anything with a shell) use the servers already in the sidebar: list them, run a command over SSH, propose new servers. The agent never gets a password, a key or a passphrase: Kite logs in itself and hands back only the output.

Two ways in, one gateway behind them, in the running Kite:

- **`kite-cli`**, a small command-line program, plus a **skill** (a page of instructions the agent loads only when it needs it). Costs no context until used; works in any agent with a shell and in scripts.
- **MCP**: `kite-cli mcp` is a stdio MCP server with six tools, for agents that prefer tools.

The feature is **off by default**. Kite must be running: `kite-cli` talks to it and does nothing on its own.

## Turning it on

**Settings → AI agents**:

- **Allow AI agents to connect** turns the gateway on. Off, `kite-cli` gets nothing and every running agent command stops.
- **Ask to confirm**, on by default. Off, the groups set to Ask behave as No questions groups: the agent runs commands and adds servers without the dialog.
- **A mode for each group.** Every group starts Hidden: an agent sees nothing until you open groups one by one.

| Mode | Listed | Commands |
|---|---|---|
| Hidden | no | refused |
| List only | yes | refused |
| Ask | yes | a dialog for each command |
| Ask, 30 minutes allowed | yes | the dialog also offers **Allow for 30 minutes** |
| No questions | yes | run without asking |

- An allowance for 30 minutes belongs to the server and user, for any agent, until Kite closes: Kite cannot tell agents apart for real, so it does not pretend to.
- In **Ask, 30 minutes allowed** mode, Kite asks again for the next command if the address, port or jump chain changes.
- A renamed group keeps its mode; a deleted one forgets it.
- Agent commands need **Check host keys** on (Settings → Connections). With it off they are refused.
- The settings live in `agent.json` in the [data folder](settings.md#where-data-is-kept), apart from the UI's own settings.

The CLI from your own terminal follows the same modes: one set of rules, no back door. Kite keeps no list of "safe" commands: `rm -rf` hides behind any alias or `bash -c`. The protection is a person reading the command, and the mode.

## Connecting an agent

`kite-cli` ships next to Kite: `kite-cli.exe` beside `Kite.exe` in the installed and the portable copy, `Kite.app/Contents/MacOS/kite-cli` on macOS, `kite-cli` beside `kite` in the Linux tar.gz. The AppImage has no `kite-cli`: take it from the tar.gz of the same version. With `kite-cli` in place, Settings → AI agents shows the commands for the agent you pick, with its full path and a copy button.

Pick your agent there and copy its lines. One way is enough, MCP or the skill; the skill takes less of the agent's context. The skill names this `kite-cli` by its full path, since Kite does not put it on PATH.

| Agent | MCP | Skill |
|---|---|---|
| Claude Code | `claude mcp add -s user kite -- "<path>/kite-cli" mcp` | `"<path>/kite-cli" skill --install claude` → `~/.claude/skills/kite` |
| Codex | `codex mcp add kite -- "<path>/kite-cli" mcp` | `"<path>/kite-cli" skill --install agents` → `~/.agents/skills/kite` |
| Gemini CLI | `gemini mcp add -s user kite "<path>/kite-cli" mcp` | `--install agents` |
| Cursor | the entry below in `~/.cursor/mcp.json` | `--install agents` |
| VS Code (Copilot) | `{ "servers": { "kite": { "type": "stdio", "command": "<path>/kite-cli", "args": ["mcp"] } } }` in the user MCP settings (**MCP: Open User Configuration**) | |
| Another agent with MCP | the entry below in its settings | `--install agents`, if it reads `~/.agents/skills` (OpenCode does) |

```json
{ "mcpServers": { "kite": { "command": "<path>/kite-cli", "args": ["mcp"] } } }
```

**Any agent with a shell**: `kite-cli skill` prints the skill; put it where the agent reads instructions (`AGENTS.md`, a rules file).

A portable Kite and an installed one keep apart: `kite-cli` talks to the Kite whose data folder it finds, the portable one next to it or the usual per-user one.

## What the agent can do

| CLI | MCP tool | What it does |
|---|---|---|
| `kite-cli servers [--json]` | `kite_servers` | Servers of visible groups: id, code, group, description, host, port, users, default user, the group's mode |
| `kite-cli groups [--json]` | | Visible groups in sidebar order, mode, number of servers |
| `kite-cli run (<server> \| --id <id>) [options] -- <command…>` | `kite_run` | One command over SSH |
| `kite-cli add --group <name> [--file path] [--json]` | `kite_add_servers` | Adds **new** servers in the [`servers.json`](servers-json.md) format; in the asking modes Kite shows them to you before saving |
| `kite-cli update (<server> \| --id <id>) [--host h] [--port p] [--add-user name]` | | Changes a server's address or port, or adds a user to it; nothing else on the card changes |
| `kite-cli mcp` | | stdio MCP server |
| `kite-cli skill [--install [claude\|agents]]` | | Prints the skill, or installs it: `claude` (the default) for Claude Code, `agents` into `~/.agents/skills` for Codex, Cursor, Gemini CLI. The skill calls `kite-cli` by its full path: Kite does not put it on PATH |

- A server is named by its code or by its id (`--id`, from `servers --json`). The id stays when you rename the code in Kite, so scripts that keep it go on working. A server in a hidden group is `not_found` either way.
- `--user` takes only a user listed for that server; without it, the default user.
- `--stdin` streams this program's stdin to the command: binary, up to 1 GB, at the pace the command reads it, so memory stays flat (`tar c . | kite-cli run web1 --stdin -- 'tar x -C /srv/app'`). The dialog says a stream of unknown size goes with the command. MCP keeps `stdin` as up to 64 KB of text, shown in the dialog with the command. The command itself is capped at 16 KB.
- The timeout is 60 s by default. The CLI takes any value, `0` for none, counted from the end of stdin; MCP keeps 1 to 600 s. On timeout or a stop (Ctrl+C in the CLI, a cancelled MCP request, the agent killed) Kite kills the command's whole process group on the server.
- The CLI streams the output as it comes, up to 16 MB per stream; `--no-limit` lifts the cap and sends everything at the pace the client reads it. A client that reads nothing for 30 s gets the command stopped (`stalled`). While Kite waits for the client, the whole SSH connection waits too: for big output, add `--fresh`. MCP output goes straight into the agent's context, so `kite_run` keeps the start and the end of it, 64 KB by default (`max_output`, 1 KB to 1 MB), with a `[… N bytes skipped …]` line in the middle.
- `--fresh` runs the command over a connection of its own, closed after it, instead of the shared session of that server and user.
- `--wait-slot <s>` waits up to that long for a free place (4 agent commands, 2 per session, 8 calls to the gateway) instead of failing with `busy`.
- `--ssh-exit` gives exit codes as `ssh` does, for scripts written for it: the command's own code, `255` for any failure on Kite's side or of the connection (refused, busy, timeout, stopped, a signal, cut output), with the reason on one stderr line, `kite: busy: …`. It implies `--no-limit`.
- `update` changes only what you name. Users are only added; the default user stays. Nothing to change is a success with no write. In the asking modes Kite shows the change first. A new address or port closes the server's open sessions, drops 30-minute allowances, and the next login checks the host key as for a new server; the old address stays in `known_hosts`, as with an edit in Kite (the file is shared with ssh and git).
- A command runs without a terminal, through the user's login shell. `sudo` with a password and interactive programs fail instead of hanging; the skill tells the agent to use `sudo -n` and non-interactive flags.
- Not there on purpose: anything that returns a secret, changes settings, host keys or groups, changes a server beyond its address, port and users, deletes a server, opens a terminal or copies files with SFTP.

Exit codes of `kite-cli`: `run` returns the command's own code; `124` timeout, `130` stopped, `2` usage, `3` Kite is not running, `4` refused or declined, `5` connection or channel error (with `--ssh-exit`: `255` for all of these). A refusal is printed as `code: message`, for example `denied: declined in Kite`.

Commands use the destination's saved route, including with `--fresh`. Kite uses the jump hosts only for forwarding, not for running commands on them. `kite-cli add` cannot assign a jump host: choose it in the server card. `update` preserves the route.

## Temporary local tunnels

**Settings → AI agents → Tunnels** has a separate policy per group: denied by default, ask for each start, or always allow. Hidden and list-only groups cannot use or list tunnels. Command grants, trusted mode and disabling confirmations do not grant tunnel access. Strict host checks are required on every hop. Policy applies to the destination; transit cards provide transport only. Revocation stops affected runs.

- `list_tunnels(server_id?)` or `kite-cli tunnel list [--id <server-id>]` shows permitted presets and runs. `kite_servers` returns stable server ids.
- `start_tunnel(server_id, local_port, remote_host, remote_port, name?)` or `start_tunnel(server_id, preset_id)` returns `local_host`, the actual `local_port` and a new `tunnel_id`. Example: `kite-cli tunnel start --id <server-id> --local-port 0 --remote-host 127.0.0.1 --remote-port 5432` (or `--preset <preset-id>` instead of the three endpoint options). This prints JSON and stays in the foreground. Ctrl+C or closing the connection ends it. No preset is written.
- `stop_tunnel(tunnel_id)` closes only this MCP session’s own run. `kite-cli tunnel stop <tunnel-id>` stops only a CLI run of the same OS account. The operating system protects the gateway; labels and client kinds do not authenticate programs sharing an account. You can also stop any run in Kite.

Always allow gives access to **any** address and port reachable from that SSH server. Other local programs can use the listener. Up to five agent tunnels share the eight gateway slots. MCP holds one gateway connection per run until Stop or session end. A failed or blocked response (3 s) ends that MCP transport and closes its tunnels. Update both Kite and the CLI if tunnel support is missing.

## The confirmation dialog

- **Calls itself**: the name the agent gave, and the program at the other end of the pipe as the OS reports it.
- Server, user, host, port, group.
- The command in full, never cut. Control characters, escapes, bidi marks and zero-width characters show as visible marks (`ESC`, `U+202E`), with a warning: they can disguise a command.
- **Run** is armed 1 s after the dialog appears and takes a click or Ctrl+Enter; Enter alone does nothing, so a keystroke meant for another window cannot approve a command. **Deny**; in the "30 minutes" mode also **Allow for 30 minutes**.
- No answer in 2 minutes → denied. A window reloaded or shown from the tray asks again for the requests still waiting.

For new servers the dialog lists them with the group they go to; **Add** saves them, codes already in Kite are never changed. For a change of a server it shows the old and the new address and the user to add; **Change** saves it. In a No questions group, or with confirmation off, the servers are saved at once and Kite shows a notice.

## Seeing and stopping commands

- While agent commands run, the status bar shows **Agent: N**; its tooltip lists the commands, a click stops them all.
- Every call is written to `agent-log.jsonl` in the data folder (8 MB, two old files kept; readable by your OS user only): time, agent, server, user, the command, the decision, exit code, duration. **Output is not stored. Commands are stored in plain text**, and a command may hold a password typed into it (`mysql -p…`).

## What this protects against, and what not

The confirmation is a **guard rail against a mistaken or misled agent**: a wrong server, a hallucinated `rm`, a command planted by prompt injection in a log or a web page. It is **not a security boundary against the agent itself**: an agent with a shell runs as your OS user and could read `~/.ssh` or Kite's files without Kite.

What is protected for real:

- **Secrets** never cross the gateway in either direction.
- **Other OS users and the network**: a per-user pipe or socket, remote clients refused, nothing on TCP.
- **Host keys**: agent commands run only on sessions whose host key was checked; a changed key is refused. A new key brings up the trust dialog in Kite; with no answer in 60 seconds the command fails (`--ssh-exit`: 255) instead of waiting. On a non-standard port a key recorded for the plain host name (`host`, not `[host]:port`) counts as known, as in OpenSSH.
- **Your own work**: an agent command never stalls the panes and terminals sharing its SSH connection. The one exception is `--no-limit` output to a client that reads slowly, for up to 30 s; `--fresh` keeps even that off your connection.

## How it works

```
agent ─ Bash ──► kite-cli run web1 -- uptime ─┐
                                              ├─ named pipe / unix socket ─► Kite: src-tauri/src/agent/
agent ─ stdio ─► kite-cli mcp ────────────────┘    (gateway protocol)         policy · dialog · exec · log
```

- **One gateway, thin clients.** The running Kite holds the sessions, keys and the host key and passphrase dialogs, so the gateway lives there and speaks a small protocol of its own. `kite-cli` is a separate console program, synchronous, without tokio, Tauri or a WebView: it starts in milliseconds and keeps MCP parsing out of the process that holds the keys. MCP is written by hand (`initialize`, `ping`, `tools/list`, `tools/call`, `notifications/cancelled`; revisions 2024-11-05 to 2025-11-25).
- **Not local HTTP**: a port on 127.0.0.1 is open to every local user and to web pages. A pipe and a unix socket are closed to other users by the OS.
- **Transport.** Windows: the named pipe `\\.\pipe\kite-agent-<hash of the data folder>`, the first instance only, remote clients refused, access for the current user only; the client checks that the pipe's owner is its own user, so a squatter cannot pose as Kite. Linux and macOS: a socket in the user's runtime folder (`$XDG_RUNTIME_DIR`, `$TMPDIR` on macOS), the folder 0700, the socket 0600, the peer's uid checked on both ends. The listener is up only while agents are on.
- **Protocol.** A frame is a 4-byte length (up to 256 KB) and a JSON object. The client sends `hello` within 2 s, then one call: `servers`, `groups`, `run`, `add`, `update`, `list_tunnels`, `start_tunnel` or `stop_tunnel`. `run` answers with `pending`, `started`, `out` (base64 chunks of stdout or stderr) and one `exit` or `error`. A `run` with a stdin stream sends `stdin_data` frames after `started` and one `stdin_eof`; the channel to the server takes them as its window allows, so a slow command holds the client back. One connection is one call; closing it cancels the call. At most 8 connections at once; one more gets a `busy` answer. Protocol 2 (ids, `update`, streams); Kite also takes protocol 1, so an older `kite-cli` keeps working, and an older Kite tells a newer `kite-cli` which versions they are.
- **Order of a `run`.** Policy (agents on, the group visible and not List only, the user listed) → a snapshot of server, address, user and command, which is what the dialog shows and what runs → the dialog, unless No questions or an allowance → connect on the shared session of that server and user, or a new one through the usual login → check that the session still goes to the snapshot's address → exec. A refused call never connects.
- **Exec.** A new channel per command, no PTY. The command starts as a session leader and prints its pid behind a one-time mark, cut from the output; a stop kills that process group (TERM, then KILL after 2 s) through a second channel. Every channel is read without waiting, whatever the client does, so the panes and terminals on the same connection never freeze. At most 2 agent commands per session and 4 in all; the rest get `busy`, or wait with `--wait-slot`. Without the cap on output (`--no-limit`), the channel is read at the pace the client takes it, up to 8 MB on the way: that is the one case where a slow client can hold up its connection, hence `--fresh`.
- **Adding servers.** The gateway parses the JSON with the import parser (`store::import`), refuses codes already in Kite and asks the UI, which shows the dialog and saves `servers.json` itself: the list in memory and on disk never part.
- **Updates.** A `kite-cli mcp` lives as long as the agent's session, so the Windows installer does not overwrite it: it renames the running `kite-cli.exe` aside, writes the new one and deletes the old at the next install or reboot. Nobody is asked to close anything.

| Part | Where |
|---|---|
| Frames, calls, events, limits, pipe and socket, data folder | `src-tauri/crates/kite-agent-proto` |
| CLI, MCP, skill text | `src-tauri/crates/kite-cli` |
| Listener and peer checks | `src-tauri/src/agent/listen.rs` |
| Policy, calls, dialog queue, allowances | `src-tauri/src/agent/mod.rs` |
| Commands: snapshot, drain, stop | `src-tauri/src/agent/exec.rs`, on `Ssh::connect_for_agent` |
| Agent log | `src-tauri/src/agent/journal.rs` |
| Settings, dialog, status bar | `ui/src/components/AiSettings.vue`, `ui/src/components/dialogs/AiAskDlg.vue`, `ui/src/state/ai.ts` |
| Packaging | `scripts/kite-cli.sh`, `src-tauri/tauri.kite-cli.conf.json` |
