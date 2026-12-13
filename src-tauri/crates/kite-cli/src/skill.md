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
kite-cli add --group '<group>' < servers.json   # add servers; the person may review them in Kite first
```

Pass the command as one quoted argument after `--`. It runs in the user's login shell on the
server, without a terminal: no prompts, no pagers, no editors. Use `sudo -n`, `apt-get -y`,
`systemctl --no-pager`, `git --no-pager`. Timeout is 1–600 s (default 60).

Group modes in `kite-cli servers`: **list only** — no commands; **ask** — the person confirms
each command in Kite, so the call waits; **trusted** — runs at once. Servers you do not see are
not for you: do not look for other ways in.

`servers.json` for `add`: `{"servers":[{"code":"web2","host":"203.0.113.7","port":22,
"description":"…","users":[{"name":"deploy","default":true}]}]}`. Codes are new short names
(letters, digits, dashes); the group must already exist.

## Exit codes

The remote command's own code, or: 124 timed out, 130 stopped by the person, 2 bad usage,
3 Kite is not running or agents are off (ask the person to start Kite and turn on AI agents),
4 refused (`denied`, `no_answer`, `list_only`, `not_found`, `host_check_off`, `hostkey_changed`,
`busy`…: the reason is on stderr; do not retry a `denied`), 5 connection or Kite error.

## Good manners

- One command per logical step; read output before the next step.
- Prefer reading (status, logs, `df -h`) before changing anything; say what you are about to
  change when the group asks the person.
- Never print or copy secrets from servers into the conversation unless the person asks.
