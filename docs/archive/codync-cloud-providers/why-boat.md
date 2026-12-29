---
description: Read when you ask why Codync Cloud began on Boat, what Boat costs and limits, or what each provider would cost and allow.
---

# Codync Cloud: why Boat first

Part of [Codync Cloud: providers](../codync-cloud-providers.md). Written 2026-10-24, when Codync was to run the machines on its own provider account: since 2026-11-08 each user brings their own, so Codync resells nothing, and a start limit is each user's.

## Contents

- [Boat](#boat)
- [Costs](#costs)
- [Other backends](#other-backends)
- [Risks](#risks)
- [Prerequisites outside the code](#prerequisites-outside-the-code)

## Boat

Why: a stopped Boat sandbox keeps its disk free for 14 days, so a user awake 1.7 h a day costs about
$0.93/month on `small` (2 vCPU, 4 GB, 12 GB disk, $0.018/h; about $2.9 at 5.3 h every day), and TOS-8
lets a product give each of its users a sandbox without asking. Boat's own guide calls
this pattern "stop and resume around usage, $1 to $5 per month for a typical user".

What changes against the [first design](../../plans/codync-cloud/first-design.md):

| Topic | On Boat |
|---|---|
| Image | Boat's stock image (it already has systemd with linger, Node, Claude Code, Codex); each user's sandbox is created `noEnv` (no account secrets inside), without auto-stop or monitoring, with the one-time claim ticket written to `~/.codync/managed.json` by Boat's `files`, and a setup script that runs the public host install and `codync-host install`. A saved template snapshot can replace the setup script later if the ~9 s install matters |
| Sleep | no memory-keeping pause. When the host reports idle over the relay, the Cloudflare Worker calls `stop` (disk snapshot); Boat has no idle timer of its own |
| Wake | the relay DO asks the Cloudflare Worker, which calls `resume`: a reboot in "a few seconds" for any amount of data (lazy hydration), then systemd starts the host, which registers and connects. The 102 s reconnect bug doesn't apply (a reboot, not a pause); boot-to-`relay ready` is the number to measure |
| Start budget | create, fork and resume each count as a start, account-wide: 12/min, 60/h, 200/day on the $20 plan up to 90/600/2,400 on $2,000, raised for committed accounts. Budget = users × wakes per user per day; jitter routine wakes off the top of the hour; on `429`, keep the mailbox and retry |
| Long sleep | Boat's automatic snapshots aren't permanent: a stopped sandbox's newest one expires 14 days after the stop (email on day 11); only saved snapshots never expire. On day 10 of a stop the Cloudflare Worker saves a saved snapshot: plans include 10 per $20 of plan (50 on $100, 250 on $500), then $1.70/month each whatever the size, and a new sandbox starts from one in seconds. R2 is cheaper per GB ($0.015/GB-month, so ~$0.18 for 12 GB, free egress) but needs an export (a resume, a start), an upload and a slower restore: add it only once long-idle users outnumber the included saved snapshots |
| Capacity | `--fail-fast` answers in ~1.5 s when no machine is ready (`503 no_ready_machine`, nothing billed, no start counted): retry, then tell the phone "starting…" |
| Region | EU only (Germany, Finland, France); fine for chat from Asia, slower for live terminals |
| Plan | $20/month (paid back as compute) covers the prototype and the first users; trial: 7 days, card, 25 h total, 2 sandboxes, auto-stop ≤2 h |

## Costs

Boat by the hour: `small` (2 vCPU, 4 GB, 12 GB) $0.018, `default` (4 vCPU, 8 GB, 50 GB) $0.036, `large` (8 vCPU, 16 GB,
125 GB) $0.072.

- **Measured usage** (PostHog, 2026-10-18..24, env main, internal and test computers excluded; hours with an agent
  turn running plus the 10 minutes before sleep, in 10-minute slots, scaled to a month): computers used 5–7 days
  of the week (64): average 149 h, median 73 h, p75 201 h, p90 358 h, max 669 h; used 3–4 days (68): average 43 h;
  used 1–2 days (349): average 9 h. Time the phone is open without a turn isn't counted, so real awake time is
  somewhat higher. Measure again once cloud computers have users.

InstaBox unit prices (2026-10-24): vCPU $0.004/h, memory $0.00225/GiB·h, disk $0.00011/GiB·h,
egress $0.05/GB. Disk counts root + `/data` (16 + 20 GiB) whether running or paused.

| Machine | Always on | Asleep when idle, 4 h active/day | 8 h active/day |
|---|---|---|---|
| 2 vCPU / 4 GiB | $15.3/month | $5.0 | $7.0 |
| 4 vCPU / 8 GiB | $27.7 | $7.0 | $11.2 |

Per machine per month, list prices 2026-10-24 (InstaBox pricing page; fly.io/pricing.md; Cloudflare
Containers pricing), 20 GB disk, "asleep" = awake 4 h a day:

| Machine | Always on | Asleep when idle | Fixed cost |
|---|---|---|---|
| InstaBox 2 vCPU / 4 GiB (US) | $15.3 | $5.0 | Team $500/month (usage included); Pro $20 for ≤5 machines |
| Fly shared-cpu-2x 2 GB, Tokyo | $20.5 | ~$6.4 (suspend) | none |
| Fly shared-cpu-2x 4 GB, Tokyo | $36.2 | ~$9 (stop, cold boot) | none |
| Cloudflare Containers standard-1 (½ vCPU, 4 GiB) | ~$28 + CPU | ~$6 | Cloudflare Workers Paid $5 (already paid) |
| Cloudflare Containers custom 1 vCPU / 3 GiB + R2 backup | ~$20 + CPU | ~$6 (cold wake) | same |

Cloudflare bills memory while running at about $6.6/GiB·month (custom sizes need 3 GiB per vCPU) and starts
every container on a fresh disk: files survive only through R2 backups or beta container snapshots, and
every wake is a cold start (see the [provider survey](survey.md)). Below
~70–100 users InstaBox's $500 floor makes Fly the cheapest; above it InstaBox's unit prices win (US only).
Fly reserved compute is 40% off for always-on machines.

Fly Machines (estimates from Fly's pricing page, to verify): shared-cpu-2x with 2 GB about $13.4/month
always on in Virginia, ×1.31 in Tokyo; volumes $0.15/GB·month; a suspended or stopped machine pays
only storage. MausBot Starter ($15) is this machine always on.

- InstaBox Team plan: $500/month including $500 of usage, 100 machines running at once. Below ~70–100
  sleeping-when-idle users the fixed fee dominates.

## Other backends

Full survey (isolation technology, persistence, run limits, sleep/wake, prices, terms, regions for ~25
services, including Vercel Sandbox, E2B and Cloudflare): [survey](survey.md).

Researched 2026-10-24 from each provider's own docs and terms (not legal advice). Almost every
standard agreement forbids reselling access or running the service "for the benefit of a third party".
That wording targets handing the provider's platform to others; building your own product that your
customers use (they never get a provider account or API) is the normal case, and Fly's own docs
recommend exactly this layout. The gray area is that each customer gets a whole machine, so confirm
with the chosen provider; the table keeps each provider's literal wording.

| Provider | Terms for serving end users | Fit for a managed always-reachable Linux box |
|---|---|---|
| InstaBox | forbidden without permission | full VM, systemd, persistent disk, pause keeps memory, resume ~1 s, Team 100 running |
| Boat (boat.dev) | **allowed, no approval needed** (TOS-8), not as plain compute resale | full Ubuntu VM; disk free for 14 days while stopped; resume reboots in seconds; $0.018/h for 2 vCPU/4 GB; account-wide start limits; EU only |
| Blaxel | **allowed** (§6 End Users) | standby after ~15 s without connections, resume <25 ms, billing API; 7/30-day sandbox expiry on low tiers, no Asia region, memory $0.0414/GB·h |
| Fly.io Sprites / Machines | "solely for internal use… not for the benefit of a third party", yet Fly documents per-user dev environments: ask in writing | Sprites: sleep after ~30 s, wake on URL in 0.1–2 s, idle ≈ storage only, no systemd, no suspend or per-machine usage API. Machines: start/stop/suspend API, Tokyo/Singapore, reserved −40%, root disk wiped on restart (state on a volume) |
| E2B | forbidden unless authorized in writing | paused sandboxes kept forever and free, resume ~1 s, metrics + lifecycle webhooks; 24 h continuous-run cap (Pro $150/month) forces pause/resume cycles |
| exe.dev | resale explicitly forbidden; enterprise only | cheapest always-on ($15/month for 2 vCPU / 4 GB), systemd, Tokyo/Singapore |
| Google Cloud | allowed as your own "Customer Application", bare resale not (§1.1, §3.3) | Taiwan region (asia-east1); e2-medium $28.3/month, ~$12.7 on a 3-year commitment; stopped VMs bill disk/IP only, but stop is a reboot (no memory-keeping pause), so sleep/wake means a cold boot (time unmeasured) |
| AWS EC2 | end users allowed, bare resale not (§6.4) | Taipei region (opt-in); t4g.medium $28.4; stopped bills disk only; new accounts capped at 5 vCPU until raised |
| Azure | explicit managed-service clause | Taiwan North; must deallocate to stop billing; 20 vCPU per region by default |
| DigitalOcean | **resale to end users explicitly allowed** (§4.4), partner program | $24/month, Singapore only, stopped servers still bill, new accounts limited to 3 servers; best OAuth for BYO later |
| Hetzner | end users allowed with full liability | cheapest, but small sizes out of stock, Singapore expensive, stopped servers still bill |
| Daytona, Vercel, Cloudflare, Modal, Runloop, Namespace, Codespaces, Cube, Railway, Render, Scaleway, Linode, Vultr | ruled out: resale/commercial bans, ephemeral disks or session caps |

Two kinds of backend: agent-machine startups (InstaBox, Fly, Blaxel, E2B) pause with memory and wake in
about a second but need written permission or have short track records; big clouds (Google Cloud, AWS,
Azure) allow a managed product under their standard terms and have Taiwan regions, but sleeping means a
full stop and boot. Fallback order if InsForge says no: Fly.io (ask for a written OK), then Google Cloud
asia-east1 (no permission needed; measure cold-boot wake first), then Blaxel.

## Risks

- InstaBox launched 2026-10-14; pricing and free-tier limits changed within its first week; sign-up is
  invite-only. Keep the seam thin and a second provider evaluated.
- ~~One provider account for all users~~: bring your own cloud replaced it; a provider suspending one user's account
  takes only that user's cloud computers down.
- InstaBox is US-only for now: fine for chat from Asia, slower for heavy terminal use. Fly has Tokyo and Singapore.
- Fly resets the root disk on a cold start: anything a user installs outside `/data` disappears; point package managers' user prefixes at the volume and say so.
- Wake latency is the product: measure it end to end before launch.

## Prerequisites outside the code

1. **Provider confirmation.** Confirm in writing that Codync may run one machine per user (Fly:
   matches their per-user blueprint; InstaBox: also ask for Team pricing, a raised concurrency limit and
   a `codync` template like their `orca` and `herdr` ones).
2. **Policies.** Terms of service for Codync Cloud (acceptable use, no mining), privacy policy update,
   data deletion.
3. **Abuse.** Codync answers for every machine on its account: CPU/egress checks per machine from InstaBox metrics, suspend on sustained abuse.
