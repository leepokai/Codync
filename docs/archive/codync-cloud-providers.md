---
description: Read when you ask why Codync Cloud runs on Boat, InstaBox, E2B and boxd, why each is driven as it is, or whether another provider was looked at.
status: built
updated: 2026-12-28
---

# Codync Cloud: providers

**Now:** [Codync Cloud: providers](../features/codync-cloud/providers.md) and [boxd](../features/codync-cloud/boxd.md) say how each works today and how to add another.

## Goal

A cloud computer runs on a provider that suits a machine one person keeps for months: a disk that survives, no cap on how long it runs, cheap sleep, a wake within seconds, and terms that allow it. The user picks among several, and another can be added with no app release. Reached when the four below each create, sleep, wake and delete a computer from every app.

## Decided

- 2026-10-24: Boat first. Why: a stopped sandbox keeps its disk free for 14 days, so a typical user costs one to five dollars a month, and its terms allow a sandbox for each of a product's users without asking ([why Boat first](codync-cloud-providers/why-boat.md)).
- 2026-10-24: Services with session caps, expiring disks or a ban on serving others (Vercel, Daytona, Modal, Runloop, Namespace and more) are ruled out. Why: this computer lives for months ([survey](codync-cloud-providers/survey.md)).
- 2026-10-24: Cloudflare Containers stay on hold. Why: every wake is a cold start without memory, and a host restart loses the work since the last backup ([what was read](codync-cloud-providers/cloudflare-and-sdks.md)).
- 2026-11-08: InstaBox is the second. Why: not recorded. It had been on hold since 2026-10-24.
- 2026-11-08: One small adapter for each provider, none of the provider-neutral SDKs. Why: ComputeSDK wraps each vendor's Node SDK, sends the requests itself, has no key checks and drives neither Boat nor InstaBox; the others abstract a short-lived workspace, not a machine that stops with its disk.
- 2026-11-08: No hosted sandbox router. Why: the only one can't stop a machine with its disk, and every user would have to open an account there and hand over their provider keys. Look again when one adds stop and resume, snapshots and keys per user.
- 2026-11-08: What differs in kind is a member a driver has or hasn't, and nothing is decided from a provider's name. Why: another provider is then one driver and one entry.
- 2026-12-07: E2B is the third, though its terms ask for written permission to run the service for others. Why: the user signs up with E2B, holds the key and pays, so the user is its customer. Codync never makes E2B sandboxes on an account of its own for users.
- 2026-12-07: E2B's `base` template with 2 GiB of swap, not the 4 GiB of memory first wanted. Why: memory belongs to a template, and changing it means building one in the user's account.
- 2026-12-07: Machines already in the user's account can be added, and deleting one from Codync leaves it there. Why: not recorded.
- 2026-12-07: A Codync host found on an added machine is taken over: its bots move and its data folder stays. Why: until the bots have moved, any failed step can put it back as it was.
- 2026-12-09: After a move that brought only some bots, the old host stays stopped and the export is kept. Why: no bot may run on both.
- 2026-12-20: A provider that asks to be added is asked for a test key. Why: not recorded.
- 2026-12-25: boxd is the fourth, in a version of our own. Why: the idea came from the provider (#1019), and outside code is read, never merged.
- 2026-12-25: The driver reads and writes boxd's gRPC-Web itself instead of using its SDK. Why: drivers send nothing and have no dependencies, and eight calls need a few numbers and strings.
- 2026-12-25: The public address of a boxd machine Codync makes asks for a boxd sign-in; a machine the user adds keeps its own setting. Why: every machine there is open to anyone otherwise, and wakes for them.

## Parts

| Part | State | Pull request |
|---|---|---|
| Boat | built | `54eb079be1` (released by #389) |
| InstaBox, and more than one provider | built | `5b076b1cb9`, `64a09e0dfe` (released by #389) |
| E2B, and adding machines already in the account | built | `1898034add` (reached `main` in #828) |
| boxd | built | #1649 |

## Open decisions

None.

## Not doing

- **A fifth provider for now**: only once a concrete need asks for one, such as a region or a faster wake ([cloud agent infra](../plans/cloud-agent-infra.md)). Fly Machines, with regions in Tokyo and Singapore, was the next in line in October.
- **An always-on VPS as a provider**: sleeping there is a full stop and boot. A user can run Codync on one themselves ([Linux servers](../guides/linux-servers.md)).

## Detail pages

- [Why Boat first](codync-cloud-providers/why-boat.md): Boat's limits, what each provider costs, their terms, the risks.
- [The survey](codync-cloud-providers/survey.md), 2026-10-24: some 25 services compared.
- [Cloudflare's own takes and provider SDKs](codync-cloud-providers/cloudflare-and-sdks.md): read, not used.
- [Boat trial log](codync-cloud-providers/boat-trial.md), 2026-10-24 to 2026-11-02: steps and times on real sandboxes.
- [What InstaBox and E2B took](codync-cloud-providers/instabox-and-e2b.md): what their live APIs did.
