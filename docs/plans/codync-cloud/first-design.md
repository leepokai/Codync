---
description: Read when you ask how Codync Cloud was first designed, on Fly Machines or InstaBox under an account of Codync's own, and what was carried over.
---

# Codync Cloud: the first design

Part of [Codync Cloud](../codync-cloud.md). Written 2026-10-24, before Boat and before users brought their own provider account. Nothing here is current: [how it works now](../../features/codync-cloud.md). Where it names Fly, `HOME=/data`, Cloudflare Workflows, `cloud/src/fly.ts`, `cloud/src/instabox.ts` or `wake.ts`, the code has a synchronous create (`cloud/src/routes/cloud-computers.ts`), one `Driver` a provider (`cloud/machines/src/`) and `cloud/src/relay-wake.ts`.

## Architecture

```
            ┌──────────── Codync Cloudflare Worker (cloud/) ───────────────────┐
            │ accounts (Clerk) · cloud_machines (D1) · provisioning workflow   │
            │ provider token (secret) · rollout · backups · health             │
            └───────┬──────────────────────────────┬───────────────────────────┘
       creates/updates/deletes             claim ticket at first boot
                    ▼                              ▼
  ┌── one per user: Fly app (own private network) or InstaBox machine ──┐
  │  machine: codync-cloud image, `codync-host serve`, HOME=/data        │
  │  volume /data: ~/.codync, repos, agent sign-ins                      │──outbound WSS──▶ relay DO ◀── phone / desktop
  │  (Fly only) https://<app>.fly.dev → /health, /channel                │◀──wake: GET /health (Fly) or Cloudflare Worker resume (InstaBox)
  └──────────────────────────────────────────────────────────────────────┘
```

| Piece | Fly Machines | InstaBox |
|---|---|---|
| Isolation | one Fly app per user, created with its own private network | one machine per user |
| Machine | Firecracker; root disk reset on every cold start; no systemd: the image's entrypoint is `codync-host serve` (under `tini`), `HOME=/data` on a volume | Firecracker; full Debian VM with systemd and a persistent root disk; `codync-host install` as today |
| Image | `codync-cloud` Dockerfile in this repo: static host, Node 22, Claude Code, Codex, git, gh; published per release; the Cloudflare Worker rolls it out machine by machine and reverts on a failed health check | snapshot built from the same script; hosts self-update or the Cloudflare Worker re-images |
| Size / region | shared-cpu-2x 2 GB (suspend works up to 2 GB; bigger machines stop instead), region nearest the user (Tokyo/Singapore for Taiwan) | 2 vCPU / 4 GiB, US only |
| Sleep | the host decides it is idle, tells the relay when to wake it, then suspends itself through the machine's local `/.fly/api` socket (no token); stop above 2 GB. Fly's own auto-stop stays off: it counts only proxy traffic, and the host's relay socket is outbound | the host tells the relay; the relay asks the Cloudflare Worker, which calls InstaBox suspend |
| Wake | the relay DO sends `GET https://<app>.fly.dev/health`; Fly's proxy resumes the machine (hundreds of ms per Fly) or boots it | the relay asks the Cloudflare Worker, which calls InstaBox resume (8.3 s measured from the dashboard) |
| Backups | daily volume snapshots (Fly) | InstaBox snapshots |
| Terms | standard "internal use, no sublicensing" wording; Fly's own blueprint recommends one app per user for user environments, and MausBot sells this on Fly: low risk, a confirmation email is cheap | no reselling access; its terms also cover the end users of services you run (§4c): same reading, confirm with InsForge |

Both keep the data path unchanged (host ↔ relay Durable Object ↔ devices, end-to-end encrypted) and keep
every provider call inside one file of the Cloudflare Worker (`cloud/src/fly.ts` or `cloud/src/instabox.ts`), with
`provider` stored in `cloud_machines`. No interface until a second provider ships.

On Fly the machine is also reachable at `https://<app>.fly.dev`. Requests arrive from Fly's proxy, not
loopback, so the host's local API stays closed; only `/health` and the end-to-end encrypted `/channel`
answer, which also gives phones a direct path (advertised with `CODYNC_EXTERNAL_URL`) whose first
request wakes a sleeping machine by itself.

## Flows

1. **Provision** (Cloudflare Worker, Cloudflare Workflows, ~1 min): create the app/machine and volume in the
   user's region → start it with `CODYNC_MANAGED=1`, `CODYNC_APPROVAL=auto` and a one-time claim
   ticket (claim ID + nonce for this user, as a provider secret) → on first boot the host makes its
   identity, signs the claim itself and completes it with a new host-signed call → D1 `cloud_machines`
   row. No remote command execution needed, so this works the same on any provider.
2. **Access.** The owner's devices are signed in to the same account: the computer shows up in
   Computers, the app asks for access automatically for a Codync Cloud computer, the host approves on its
   own (`Approval::Auto`, already built). No QR, no 6-digit code.
3. **Agent sign-in.** From any device, in the agent's setup terminal (already built, runs on the host):
   Claude Code prints a URL and takes the code back. Agents that only sign in with a browser on the same
   computer need their device-code/terminal method: follow-up 3.
4. **Sleep and wake.** The host owns the idle decision (no turn or routine running, no device use for
   10 minutes, awake at least 2 minutes, next routine at least 5 minutes away, as MausBot does), sends
   the relay its `wakeAt`, and goes to sleep (table above). The relay DO wakes it when a device connects,
   a mailbox item or routine webhook arrives, or `wakeAt` comes; the host reconnects (host fix 1) and the
   mailbox drains.
5. **Delete.** "Delete my cloud computer" in Settings deletes the machine and its volume at once.

## Changes

| Part | Change |
|---|---|
| `cloud/` | `routes/cloud-computers.ts` (create, status, delete), one provider file (~150 lines), a provisioning workflow, `wake.ts` (`relay.ts` is past 500 lines), a host-signed claim-completion route, D1 migration (`cloud_machines`), crons for rollout, backups and abuse checks |
| Relay DO | accept `wakeAt` from the host; wake a sleeping Codync Cloud computer when a device opens, a mailbox item or hook arrives, an access request comes in, or `wakeAt` passes (rate limited) |
| Host | (1) **Built** (`host/src/remote/relay/pulse.rs`): when the wall clock shows a sleep (resumed VM or a computer waking), ping the relay at once and reconnect if it doesn't answer within 10 s, instead of after 90 s of silence; (2) managed mode from the environment: claim ticket on first boot, auto approval, self-update off; (3) idle decision + `wakeAt` + self-sleep (Fly socket); (4) memory admission for agent processes; (5) a request carrying `X-Forwarded-For` is never loopback; (6) follow-up 1 |
| Image | `codync-cloud` Dockerfile + release workflow (Fly), or the snapshot script (InstaBox) |
| iOS, Android, desktop | provisioning progress, Cloud badge and sleeping state on the computer row ("Sleeping, wakes when you message"), Computers → Codync Cloud (status, delete) on all three. Each app is a full client of it (chats, bots and their settings): the desktop app reaches it over the relay's encrypted channel like the phones (2026-11-02), connected only while its window is in use so the computer can still sleep. |
| Terminal UI | none: it always runs on a host, it doesn't create computers |

## Phases

0. **Now, in parallel:** ask InsForge for written terms, Team pricing and a `codync` template, and
   Fly.io for a written OK; run the same pause/resume/reconnect test on a Fly Machine (one app per user,
   as MausBot does) and pick the backend on the numbers; ship the two host fixes, they help self-hosted
   users too.
1. **Prototype** (no store, internal accounts): Cloudflare Worker provisioning + claim + auto-approve, one test
   machine per developer, agent sign-in from the phone, Codync-driven sleep/wake with measured latency.
2. **Beta**: abuse checks; InsForge terms signed.
3. **Launch**: release with the client UI on every platform, App Review.
4. **Later**: more sizes.
