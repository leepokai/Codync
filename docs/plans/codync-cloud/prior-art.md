---
description: Read when you want how MausBot Cloud sells the same product, or how other agent sandboxes keep secrets from their agents.
---

# Codync Cloud: prior art

Part of [Codync Cloud](../codync-cloud.md).

## MausBot Cloud

OpenMausBot (github.com/milind-soni/OpenMausBot, Apache-2.0, ~5.5k stars, a Grok Bot–style bot app on
Electron) already sells this product: **MausBot Cloud**, Starter $15 / Pro $49 / Max $99 a month
(Starter: 2 shared CPUs, 2 GB, 10→20 GB disk, always on), no AI included, the user signs in with their
own Claude/ChatGPT. Read 2026-10-24 from its `docs/cloud-pro.md` and openmausbot.com/llms.txt. The
provisioning service ("the Admin", `openmaus-cloud`) is a separate private repo; the machine side is
public.

| Their choice | What it means for us |
|---|---|
| **Fly.io, one Fly app per customer** with one always-on machine, a volume at `/data` (`HOME=/data`), TLS at `<app>.fly.dev`, each app in its own private network | Fly Machines deserve a prototype next to InstaBox: mature company, Tokyo/Singapore, a production precedent for exactly this product (Fly's terms still say "internal use": ask anyway) |
| Sleeping plans: the Admin **suspends** the machine (memory kept, first request wakes it, measured 0.72 s) or stops it (~20 s to wake) | Same shape as our sleep/wake; Fly also wakes a machine on any inbound request, so a phone's direct `/channel` connection to `https://<app>.fly.dev` could wake it with no relay change. Fly documents suspend for machines up to 2 GB, likely why Starter is 2 GB; Fly's root disk is wiped on restart, so everything (agent sign-ins, repos) lives on the volume |
| **Sleep handshake**: the Admin reads a signed `power` endpoint (busy codes: turn, routine run, call, maintenance, recent use in the last 10 min, just woke, next run within 5 min; `nextDueAt`) and asks `sleep`; the machine answers 409 while busy. The Admin starts a sleeping machine a minute before `nextDueAt`; resume is noticed as a clock jump | Copy this for host change (3): the host owns the idle decision, the Cloudflare Worker only carries it out. Our channel for it is the relay socket the host already holds |
| One Docker image (`cloud-home`, published to GHCR per commit) with the agent CLIs baked in; the Admin rolls a new image out one machine at a time and reverts on a failed health check | Managed machines should get updates from us in a staged rollout, not each host's self-updater |
| Server on loopback, Caddy the only listener; proxied requests are never the loopback owner; secrets passed over a pipe, never in the environment agents inherit | Matches our finding on InstaBox ports; adopt "a request with `X-Forwarded-For` is never loopback" in the host |
| **Memory admission**: a new agent process waits until memory fits one more (~700 MB each, measured 361–623 MB per OpenCode thread), idle agents stop first, the newest busy one is stopped before the box freezes, and the chat says it was memory, not the provider | Required for us too: a 4 GiB box fits ~4 busy bots. Add to the host before launch |
| Pairing: the Admin signs (HMAC with a per-machine bootstrap secret) a request that opens one single-use pairing window; only the owner's devices may connect | Our equivalent is the Cloudflare Worker-driven claim + `Approval::Auto`; same trust trade-off, stated the same way |
| Health: the Admin polls a signed `health` read every 5 min: fixed codes and counts only (failed turns by cause, routines, engine sign-in state, memory, disk), never content | Worth copying for support |
| One-time **move** of the desktop's bots to the Cloud, local copy frozen ("one home"); optional "Let my bots use this Mac" (folders, apps, home internet for sites that block data centres) | Move fits our one-computer focus (add in Beta); lending the Mac is multi-computer work, later |
| Bundled extras through relays with scoped tokens (cloud desktops, voice, a Claude trial credit) | Not for v1; the pattern works for our voice later |

## Agent sandboxes

Read 2026-11-09 from their source:
- **OpenMausBot**: each engine process in a bubblewrap box (own user/pid/net namespaces, seccomp, the data folder
  replaced by an empty one, egress only through a proxy to public addresses); the image ships no sudo; a broker swaps
  base-URL-capable keys for per-process `omb_t0_` tokens. Headless installs keep API keys in plaintext 0600 files.
- **CopilotKit/OpenBot**: secrets only on the server (AES-GCM, key in the server's environment); the model loop has no
  shell and acts through the server. Where shell and server share a container: separate uids and sudo limited to one
  apt wrapper (a plain `sudo apt-get` was escalated with `-o APT::Update::Pre-Invoke`).
- **bloks**: plaintext 0600 `config.json`, readable by agents (it says so); GitHub tokens through a per-turn proxy
  handle with an allowlist and an audit log.
