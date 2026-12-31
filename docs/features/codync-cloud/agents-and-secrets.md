---
description: Read before you change the users on a cloud computer, its keeper, or which secrets its agents can use or read; or when the keeper is locked or missing.
---
# Codync Cloud: agents and secrets

Part of [Codync Cloud](../codync-cloud.md). Agents on a cloud computer have no sudo, and its secrets are held by a process of another user, the **keeper**: agents can use most of them, but not read them. A computer of the user's own is unchanged; everything here is gated on the cloud's claim ticket (`remote::managed::is_managed`). The keeper is in `host/src/keeper/`. How to check it on a real machine: [the keeper and the agents' user](../../guides/cloud-computer-testing.md#the-keeper-and-the-agents-user).

Why it is built this way and which alternatives were considered: the [plan](../../plans/codync-cloud.md#agents-and-the-hosts-secrets).

## Contents

- [Three users](#three-users)
- [The vault key](#the-vault-key)
- [Use without seeing](#use-without-seeing)
- [Which secrets are which](#which-secrets-are-which)
- [Grants](#grants)
- [Updates and checks](#updates-and-checks)

## Three users

| User | Runs | Can |
|---|---|---|
| the provider's own (`user`, `boxd`) | the provider's machine agent, and the setup once | passwordless sudo, which it keeps: Boat's agent needs it for its snapshots. Codync never runs agents as it, since whatever does could drive that agent |
| `codync-agent` | the host, its agents, the desktop | no sudo, no group but its own. Its home is beside the provider user's, on the disk the provider keeps |
| `codync` (system user) | the keeper, a systemd system unit | its state in `/var/lib/codync-keeper` (0700), with its own copy of the binary, which only it replaces |

The first-boot setup (`cloud/src/cloud-setup.ts`) makes the last two, as the provider's user while it has sudo, and moves the claim ticket into the agents' user's home. It also sets `kernel.yama.ptrace_scope = 1` where the kernel has Yama, and the host makes itself non-dumpable, so that its agents can't attach to it or read its memory.

Agents install into their home only (`npm`, `uv`, a venv, `cargo`, `~/.local/bin`), on top of what the image ships in `/usr`.

## The vault key

- The Cloudflare Worker makes one 32-byte key per cloud computer when it is created, sealed with `CLOUD_SECRET_KEYS`. The machine's claim names the keeper's Ed25519 key, once, before any agent ran there, and only a request that key signs gets the vault key (`GET /v1/keeper/vault-key`).
- The keeper fetches it at each start and keeps it in memory: every few seconds for its first ten minutes, while a new computer's claim may land, then up to every minute.
- Its records, `secrets.json`, are sealed with that key (XChaCha20-Poly1305, bound to slot and kind), so the disk and every snapshot hold ciphertext. Deleting the computer erases the key.
- Until it has the key, an operation that needs a secret waits up to 15 seconds, then says the keeper is still getting its key.

## Use without seeing

The host talks to the keeper over a unix socket at a fixed path, `/run/codync-keeper/keeper.sock`, never one from its environment. A record is **visible**, which can be read back, or **proxied**, which never leaves the keeper.

For a proxied one a client gets a grant, `http://127.0.0.1:19230/t/<token>`. The keeper sends each request through it to the record's fixed upstream, over https, with the real header added (`proxy.rs`):

- credentials, cookies and the query parameters a record names are dropped from the client's request;
- only the methods an API takes go through, so no `TRACE` echoes the key;
- redirects are returned, not followed, so a key never follows one;
- answers are streamed;
- an OAuth access token is refreshed by the keeper a minute before it expires (one with no refresh token is left alone until it has), and once on a 401. A sign-in that can't be renewed is dropped, and the host shows it as signed out.

## Which secrets are which

| Proxied | Visible: a process has to receive them, so agents can read them |
|---|---|
| Agents' `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, unless the user set that provider's base URL themselves | Every other agent variable, and a key saved with its own base URL |
| Voice keys, the Composio key | Website logins, the 1Password token, `op://` references |
| Remote connectors' headers and OAuth tokens | Stdio connectors' environment, OAuth client registrations, remote connectors' URLs with any token in them, the headers of a connector on plain `http://` |

A proxied variable reads `codync-keeper` in the agent's environment, with the provider's base-URL variable pointed at a grant (`host/src/agent/auth/proxied.rs`). The `codync-host mcp remote` bridge runs as the agents' user and gets only a grant (`host/src/market/connector_keeper.rs`).

Also readable by agents, on purpose: their own subscription sign-ins (`~/.claude`, `~/.codex`), which their CLIs need, and the workspace.

## Grants

An agent's grants last as long as its process and are revoked when it ends. The host's own calls (voice, Composio, a connector's bridge) get ten minutes. Any local process may ask for a grant to a proxied secret: it can use it, never read it.

Grants live in the keeper's memory. When the keeper starts again, the host notices within 30 seconds and restarts the agents that held some (`keeper_checks.rs`). Editing a connector retires its grants.

## Updates and checks

- A host newer than its keeper asks it to `update`: the keeper takes only a newer, signed release, replaces its own binary and exits for systemd to start it.
- At start the host reports `cloud_keeper_checked`: whether the keeper is unlocked, locked or missing, and whether `sudo -n true` works for it, which it also logs as a warning.
- Computers made before the keeper have none: delete and make them again.
