---
description: Read when you need what InstaBox's or E2B's live API really did when it was added to Codync Cloud (calls, answers, times, limits).
---

# Codync Cloud: what InstaBox and E2B took

Part of [Codync Cloud: providers](../codync-cloud-providers.md). Written as each was built; what stands today is on [providers](../../features/codync-cloud/providers.md).

## InstaBox as the second BYOC provider (built 2026-11-08)

Built on `feat/cloud-boat` ([plan](../../plans/codync-cloud.md)), checked against the live API with the
owner's free personal workspace: REST with `X-API-Key: ibk_…` or `Authorization: Bearer ibk_…`, create/get/suspend/
start/stop/delete, named snapshots (never needed: a stopped or paused machine keeps its disks until deleted), exec,
and a per-machine cost endpoint (`GET /v1/machines/{id}/usage`). What it took:

- **Keys reach the whole workspace.** Scopes are per action (`machines:read/write/delete`, `images:*`,
  `workspace:admin`), never per group of machines, and `machines:write` includes exec. The owner accepted it; the
  setup lines say so. A workspace admin's key is refused: `GET /v1/orgs/{id}/invites` answers 200 to it and `403
  missing_scope` to any other (checked: a personal workspace's key gets `missing_scope`, "a personal org's API key
  cannot carry workspace:admin").
- **No files or setup script at create.** Once the machine runs and is ready (`runtime.ready`), one
  `POST /v1/machines/{id}/exec` (`bash -s` on stdin, as the guest user `user`, home `/data/home` on the kept disk,
  linger already on, passwordless sudo) writes the claim ticket and starts the setup with `setsid nohup`, which
  outlives the exec (checked). Machines were ready about 3 s after the create.
- **Every change answers 202 with an operation** and needs an `Idempotency-Key`, stop and delete too; delete also takes
  `X-Confirm-Delete: <id>`. A pause took about 6 s, a start from a pause about 4 s with the processes kept (checked).
  A paused machine refuses a stop (`409 operation_conflict`).
- Create passes `vault: false, secrets: []` (a machine with org secrets gets an HTTPS-intercepting proxy) and the
  `agent-browser` template: a free workspace creates only from `agent-browser`, `android` or `ci` (`403
  template_not_allowed` for `universal`). Snapshot names are unique (`409` for a second one).
- Free plan: never billed, 4 vCPU/8 GiB only, pauses after 30 idle minutes (another `autoSuspendAfterSeconds` is
  refused) and after 2 running hours (extended by activity up to 8 h), then a cooldown. The owner's workspace showed
  "1 / 5" machines.

## E2B as the third BYOC provider (built 2026-12-07)

`cloud/machines/src/e2b.ts`, fetch only, checked against the live API with the owner's Pro account (2026-12-07):

- **API**: `https://api.e2b.app`, key in `X-API-Key: e2b_…` (40 hex digits), one key per project, reaching every
  sandbox in it. Create `POST /v2/sandboxes {templateID: "base", timeout, autoPause: true, metadata}` (E2B names no
  sandbox: Codync's name goes in `metadata.name`, `codync: "cloud"` beside it); get `GET /sandboxes/{id}`; sleep
  `POST /sandboxes/{id}/pause` (204; memory and processes kept, resumes in about a second); wake
  `POST /v2/sandboxes/{id}/connect` (resumes a paused one, answers a running one); delete `DELETE /sandboxes/{id}`;
  list `GET /v2/sandboxes?state=running,paused`.
- **No files at create.** The setup runs through the sandbox's own envd (`https://49983-{id}.e2b.app`,
  `process.Process/Start`, a Connect server stream: one enveloped JSON request, `application/connect+json`), with the
  sandbox's `envdAccessToken` (from create, get and connect) in `X-Access-Token` and `user` as the Basic user; the key
  never goes there. `HttpRequest` gained `url` (a whole URL, sent without the key) and `raw` (bytes) for it, and
  `sendWith` reads a Connect stream as its list of messages; the command counts only when the stream ends without an
  error and the process exits 0.
- **The sandbox**: Debian with systemd as PID 1, `user` with passwordless sudo, 2 vCPU and about 473 MiB of memory in the
  `base` template. CPU and memory belong to a template, which only a template build changes, so Codync uses `base` and
  the setup adds 2 GiB of swap on machines under 2 GiB (the 4 GiB the plan wanted would take building a template in
  the user's account: not done).
- **Runs end**: a sandbox stops at its `timeout`, which `autoPause` turns into a pause. Codync creates and wakes it with
  an hour (every plan allows that) and the cron renews it while it runs (`keepAwake`, `POST /sandboxes/{id}/timeout`);
  one run lasts at most 1 h on Hobby and 24 h on Pro, after which a renewal is refused and E2B pauses it, and the next
  message wakes it through the relay. The plan line says so.
- **Terms**: E2B's terms ask for written permission to resell the service or run it for third parties. Codync Cloud is
  BYOC: the user signs up with E2B, holds the key and pays E2B; Codync only drives the user's own account for them, as
  with InstaBox, so the user is E2B's customer and the one it serves. Codync never makes E2B sandboxes on its own
  account for users.

## Verified on a real InstaBox machine (2026-10-24, host 2.24.0)

| Check | Result |
|---|---|
| Machine | Debian 13, Firecracker kernel 6.18, x86_64, 4 vCPU / 8 GiB (free tier), systemd 257, user `user` with passwordless sudo, lingering already on, home on the persistent `/data` disk |
| Install | `install.sh --host-only` + `codync-host install`: service running on the first try, no changes needed |
| Relay | registered with `api.codync.dev` and `relay ready` 4 s after start; no inbound port |
| Network | outbound IPv4 + IPv6 direct, no proxy; DNS 1.1.1.1 |
| Preinstalled | Node 22, Claude Code, Codex, Docker, git, gh |
| Remote screen | `codync-screen` can't start (`libgstapp-1.0.so.0` missing on the desktop template) and the host restarted it every 30 s (87 times in 45 min): [follow-up 1](../../plans/codync-cloud.md#follow-ups-found-while-testing). The desktop-less `basic` template avoids it |
| Public ports | requests reach the VM from `127.0.0.1` with `X-Forwarded-For` set: publishing 19222 would defeat the host's loopback-only check. The managed design needs no public port |
| Idle pause | **never happened**: with the host running, the free machine stayed up 40 min after the last SSH, port visit and dashboard terminal (limit: 30 idle min). InstaBox's idle heuristic can't be the sleep switch: Codync must pause machines itself |
| Pause / resume | pause took ~5 s; resume to `running` 8.3 s from the dashboard click. Processes survived. The guest's monotonic clock and uptime don't count the pause (192 s paused, uptime +10 s); wall clock is corrected |
| Reconnect after resume | **102 s** from `running` to `relay ready`: the host only noticed the dead socket after 90 s of silence on its monotonic clock (`SILENT` in `host/src/remote/relay.rs`), which skipped the pause; pings on the dead socket raised no error. Since then the host notices the jump of the wall clock and replaces a dead connection within about 20 s of waking ([heartbeat](../../reference/remote-relay.md#76-心跳重連限流)); not measured again on InstaBox, and the ~2 s target isn't met |
