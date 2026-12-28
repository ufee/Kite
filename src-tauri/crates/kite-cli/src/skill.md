---
name: kite
description: Run shell commands on the person's SSH servers through Kite, list those servers, add new ones. Use when a task needs a remote server (logs, services, deploys, disk, configs) and the person keeps their servers in Kite.
---

# Kite: the person's SSH servers

Kite is the person's SSH client. `kite-cli` talks to the Kite running on this computer: Kite holds
the keys and passwords and connects for you. You never see or ask for secrets.

## Commands

```sh
kite-cli servers                     # servers you may use: code, user@host:port, users, group mode
kite-cli run <server> -- '<command>' # run a command, stream its output, return its exit code
kite-cli run <server> --user deploy --timeout 300 -- 'journalctl -u app -n 200 --no-pager'
printf '%s' "$text" | kite-cli run <server> --stdin -- 'cat > /tmp/note'
tar c dist | kite-cli run <server> --stdin --timeout 0 -- 'tar x -C /srv/app'   # binary stream, up to 1 GiB
kite-cli add --group '<group>' < servers.json   # add servers; the person may review them in Kite first
kite-cli update <server> --host 203.0.113.8 --add-user deploy   # change only the named fields
```

Pass the command as one quoted argument after `--`. It runs in the user's login shell on the
server, without a terminal: no prompts, no pagers, no editors. Use `sudo -n`, `apt-get -y`,
`systemctl --no-pager`, `git --no-pager`. Timeout is 1–600 s (default 60); `--timeout 0` means
no limit and, with `--stdin`, counts from the end of the input.

Every server has a stable id (`kite-cli servers --json`): `--id <id>` works in place of the code
and survives a rename. `update` only adds users; a host or port change closes open sessions.

Long or bulky runs: `--no-limit` lifts the 16 MB output cap; `--fresh` runs on a separate SSH
session; `--wait-slot <s>` waits for a free slot instead of failing `busy`; `--ssh-exit` (implies
`--no-limit`) gives exit codes like `ssh`: the remote code, or 255 with `kite: …` on stderr when
Kite itself failed.

Group modes in `kite-cli servers`: **list only** — no commands; **ask** — the person confirms
each command in Kite, so the call waits; **trusted** — runs at once. Servers you do not see are
not for you: do not look for other ways in.

`servers.json` for `add`: `{"servers":[{"code":"web2","host":"203.0.113.7","port":22,
"description":"…","users":[{"name":"deploy","default":true}]}]}`. Codes are new short names
(letters, digits, dashes); the group must already exist.

## Local TCP tunnels

With the person's approval, use a stable server id and choose **one** start form:

```sh
kite-cli servers --json
kite-cli tunnel list --id <id>
kite-cli tunnel start --id <id> --local-port 0 --remote-host 127.0.0.1 --remote-port 5432
kite-cli tunnel start --id <id> --preset <preset-id>
kite-cli tunnel stop <tunnel-id>
```

Keep the foreground process alive, use the actual loopback address and port printed as JSON,
then stop your CLI run from a second process. Other local processes can reach the port too.
The destination is relative to the final SSH server. Never assume a command grant allows a
tunnel or work around a refusal. MCP equivalents: `list_tunnels`, `start_tunnel`, `stop_tunnel`;
the MCP session owns its runs.

## Exit codes

The remote command's own code, or: 124 timed out, 130 stopped by the person, 2 bad usage,
3 Kite is not running or agents are off (ask the person to start Kite and turn on AI agents),
4 refused (`denied`, `no_answer`, `list_only`, `not_found`, `host_check_off`, `hostkey_changed`,
`busy`…: the reason is on stderr; do not retry a `denied`), 5 connection or Kite error.
Under `--ssh-exit` all of Kite's own failures are 255.

## Good manners

- One command per logical step; read output before the next step.
- Prefer reading (status, logs, `df -h`) before changing anything; say what you are about to
  change when the group asks the person.
- Never print or copy secrets from servers into the conversation unless the person asks.
