---
description: Read before you put Codync Cloud on Cloudflare's own containers, or behind a sandbox SDK or a hosted router, to see what each was missing.
---

# Codync Cloud: Cloudflare's own takes and provider SDKs

Part of [Codync Cloud: providers](../codync-cloud-providers.md). Read in October and November 2026; none was used.

## Cloudflare's own open-source takes (read 2026-10-24)

**[cloudflare/computer](https://github.com/cloudflare/computer)** (MIT, ~9.7k stars, "give your agent a
computer"). The files live in a Durable Object: a virtual filesystem in the object's SQLite storage
(`@cloudflare/dofs`, ~10 GB per workspace, the object's storage cap) is the source of truth. A container
is disposable compute: its `computerd` daemon mounts a mirror of that filesystem over FUSE and syncs over a
capnweb WebSocket. Sync is per command: the object pushes before each `exec` and pulls what the command
wrote after it finishes; container-initiated pushes are listed as future work, and the docs call the
durability gaps deferred. The filesystem, the isolate JavaScript backend and git are marked stable; the
container backend, `computerd` and the sync protocol are experimental ("unsuitable for production").
Speed: about 2× slower than ext4 for a full `npm install`, 17–40× slower for 64 MiB reads and copies,
faster than disk on some metadata-heavy work; `node_modules`-style paths can stay local-only.

Fit for Codync: the idea (storage owned by a Durable Object, compute that comes and goes) matches our
relay's per-computer object, but the sync model is built for agents that run commands, not for a host
that runs for months and writes its SQLite database and agent files continuously. Not usable for
Codync Cloud until container-initiated sync is stable; worth watching.

**[cloudflare/moltworker](https://github.com/cloudflare/moltworker)** (runs the OpenClaw gateway, a
resident agent daemon like `codync-host`, in a Cloudflare Sandbox container; last commit 2026-03-29). It
is the closest template for us: a `standard-1` container (½ vCPU, 4 GiB) costs ~$34.50/month always on
(memory ~$26, CPU at ~10% ~$2, disk ~$1.50, Cloudflare Workers Paid $5), or ~$5–6 of compute for 4 h a day.
Persistence is backup/restore to R2: restore at start, a cron syncs the config every 5 minutes, plus a
"Backup now" button; anything newer than the last backup is lost on a restart. It never sleeps by
default "because cold starts take 1–2 minutes". For Codync Cloud on Cloudflare that cold start is the
number to beat: measure our own image before choosing it.

## Provider-neutral SDKs (read 2026-11-08)

Keep one small adapter per provider. ComputeSDK (MIT, 59 providers, neither Boat nor InstaBox) wraps each vendor's
Node SDK (E2B ~2.9 MB, Daytona pulls aws-sdk and OpenTelemetry, Modal uses gRPC), so it would send requests itself
inside the Cloudflare Worker instead of our `providerSend`, and it has no key checks; the same verb also means different things
per provider (its Daytona `pause()` stops). OpenAI Agents SDK sandbox clients, Rivet Sandbox Agent and Vercel eve
abstract a short-lived agent workspace (create, exec, close, SDK-made workspace snapshots), not a machine that stops
with its disk and keeps never-expiring snapshots. Worth borrowing: ComputeSDK's capability fields (whether a pause
keeps memory, a snapshot's scope and whether it expires, the longest run) to describe each provider in
`cloud/machines/src/types.ts`, and its per-provider source as notes on each API's quirks.

Hosted routers ("OpenRouter for sandboxes"), read 2026-11-08: the only hosted one is the ComputeSDK Platform (one org
key, BYOK provider keys kept in its vault or compute resold through its Market, `providerOrder` failover). Its REST API
only creates, gets, execs and destroys (states `creating`, `running`, `destroyed`; no stop with the disk, no snapshot
saving; one command ≤290 s), it routes to neither Boat nor InstaBox, and every Codync user would have to open their
own org and hand it their provider keys. The others are self-hosted (bespokelabs `sandbox-router`, Open Sandbox Router,
E2BGateway) or resell one upstream (SandBase). None fits; recheck when one adds stop/resume, snapshots and per-user
keys.
