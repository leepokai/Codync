---
description: Read before you decide something about Codync Cloud, or when you ask why cloud computers work as they do and what is still missing.
status: building
updated: 2026-12-29
---

# Codync Cloud

How it works today is on [Codync Cloud](../features/codync-cloud.md) and its detail pages. This page keeps what was decided and what is left. Which provider and why is a plan of its own: [providers](../archive/codync-cloud-providers.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Agents and the host's secrets](#agents-and-the-hosts-secrets)
- [Encryption at rest](#encryption-at-rest)
- [Staged rollout](#staged-rollout)
- [Follow-ups found while testing](#follow-ups-found-while-testing)
- [Detail pages](#detail-pages)

## Goal

A Codync computer in the cloud that is there when the phone asks for it: bots keep working with the laptop closed, routines fire on time, and the iPhone, Android and desktop apps reach it exactly like a computer at home. The user signs in to their own agents on it with their own subscriptions.

Done when this works end to end: start a cloud computer on a real iPhone, its bots are there within 2 minutes, sign in to Claude Code from the phone, a bot turn, a push notification. Let it sleep, message it, and measure the time to the first reply. A routine fires while it sleeps. The same computer reaches Android and the desktop.

## Decided

**Who and what**

- 2026-10-24: Codync Cloud is for people signed in to a Codync account, and the computer is claimed to that account. Why: it keeps every machine tied to a person.
- 2026-10-24: Boat is the first provider, with Fly Machines and Asian VPSs next and InstaBox and Cloudflare on hold. Why: it has the cheapest sleeping machine with the clearest terms ([why Boat first](../archive/codync-cloud-providers/why-boat.md)). InstaBox came second all the same on 2026-11-08.
- 2026-10-24: A cloud computer approves its account's own devices by itself, with no QR code or six digits. Why: its owner's devices are signed in to the same account. The price is that whoever controls the account can add a device, which is why MFA is among the open parts.
- 2026-10-24: No part of a cloud computer needs a public port. Why: a published port reaches the host from `127.0.0.1`, which would defeat its loopback check.
- 2026-11-06: Codync Cloud is free, and users bring their own account with a provider. It replaces a machine for each user on Codync's own provider account. Why: not recorded.
- 2026-11-09: Every signed-in account has it, with no allowlist; a cloud that can't seal keys offers it to nobody. Why: not recorded.
- 2026-11-09: An account has up to three, on any providers and with names of their own. It replaces one per account. Why: one on Boat and one on InstaBox at once has to be possible; for the number three it is not recorded.

**The provider's key**

- 2026-11-08: The user pastes one API key once, and the Cloudflare Worker keeps it sealed. Why: wakes for routines, webhooks and messages happen with every device closed and the machine stopped. Rejected: the phone, which couldn't wake it while closed; the machine, which is off exactly when it must be woken and where agents could read it; and minting keys from an admin key of Boat's, which Boat says never to give a third party.
- 2026-11-08: On Boat the key is limited to an environment `codync` and the actions Codync uses. Why: it reaches no other sandbox of the user's and can't run commands on a running one.
- 2026-11-08: The key never expires, though Boat recommends that keys do. Why: an expiring one would leave the computer unable to wake a year later with no warning, and revoking it at the provider works at once.
- 2026-11-08: An InstaBox key that reaches the user's whole workspace is accepted, and the setup lines say so. Why: InstaBox can't limit a key to some machines, and a user can make one in a workspace of its own.
- 2026-11-08: A key that can run the whole account is refused. Why: it can do more than Codync needs.
- 2026-11-08: Deleting the Codync account stops the machines and forgets the keys, but leaves the machines. Why: they are in the user's own provider account, to keep or delete.

**Sleep, wake and backups**

- 2026-10-24: The host decides when it is idle, and the cloud only carries it out. Why: InstaBox's own idle check never paused a machine with a host on it, and MausBot's handshake works the same way ([prior art](codync-cloud/prior-art.md)).
- 2026-10-24: A backup is a Boat saved snapshot on day 10 of a sleep, not a copy in R2. Why: R2 is cheaper per GB but needs an export, an upload and a slower restore. Add it only once long-idle users outnumber the saved snapshots a plan includes.
- 2026-10-24: Users can delete the snapshots and keep the computer, only while it is awake. Why: asleep, its snapshot is all it has.
- 2026-10-31: No budget for Boat's start limits beyond trying again. Why: to be decided once real use shows the need.
- 2026-11-02: The desktop app reaches it over the relay like the phones, connected only while its window is in use. Why: the computer has to be able to sleep.
- 2026-12-20: A computer whose update didn't install declines it and sleeps. Why: before 2.65.0 one asked every 10 minutes for 17 days and never slept.

**Versions**

- 2026-10-24: The cloud owns the host's version instead of the host's own updater, and picks the newest release every device of the last 30 days can use. Why: a cloud host that updates itself must never outrun the apps on its owner's phone. [Always following the latest](../archive/codync-cloud-updates.md) was not adopted.
- 2026-10-24: An app that needs a newer host updates the cloud computer first, at once and to the oldest release that satisfies it. Why: the account's older apps keep working.
- 2026-10-24: Emergencies have floors that an operator sets, for hosts and for apps. An app floor is raised only when the app itself is affected or the fix can't be compatible. Why: a fix that keeps compatibility moves only hosts.
- 2026-10-31: The owner can also update it to the latest release from any device. Why: it is a computer of theirs like any other.

**On the machine**

- 2026-10-24: A Boat sandbox is made without the account's secrets and with monitoring off, and secrets go in files. Why: Boat otherwise keeps command output for 90 days, and always keeps command history.
- 2026-11-09: Agents have no sudo, and secrets move to a process they can't read. Why: they ran as the host's own user with passwordless sudo, and a computer's secrets are to be used by agents, not read ([below](#agents-and-the-hosts-secrets)).
- 2026-11-09: No outside service keeps the vault keys; the Cloudflare Worker does. Why: not recorded. Cloudflare AI Gateway is the candidate if spend limits or one-tap revocation are wanted.
- 2026-11-09: Agents install into their home only, no system packages for now. Why: they have no sudo. Later a narrow Debian-only installer, or a root command the owner approves, if users need them.
- 2026-11-12: The computer's screen is a desktop of its own, never the provider's. Why: the provider's runs as a user with sudo, so handing it to agents would hand them root.

**In the apps**

- 2026-11-02: It shows as *Codync Cloud* with a cloud icon until it is named. Why: the machine's own hostname changes on every wake.
- 2026-11-08: The cloud lists the providers with their prices and steps, and no app names one. Why: a new provider reaches every app with no release.
- 2026-11-09: A provider's key opens only where the provider is picked, or from a computer's menu, with no *Cloud providers* row of its own. Why: not recorded.
- 2026-11-19: *New cloud computer* is three steps in one sheet. Why: it replaces a name field over a provider list with a key sheet stacked on top.
- 2026-11-20: A phone's first setup can start one. Why: it serves a person with no computer to install Codync on.

## Parts

| Part | State | Pull request |
|---|---|---|
| Create, first boot, claim, automatic access; sleep and wake; backups and restore; updates and floors; the three apps; the desktop as a client | built | `54eb079be1`, `015ae8088d` (released by #389) |
| Users' own provider keys, sealed | built | `f757595744` (released by #389) |
| Up to three computers an account; agents without sudo, and the keeper | built | `afd6cc9f16` (released by #389) |
| Launch on `main`, 2.43.1, 2026-11-09 | built | #389 |
| A desktop of its own | built | `2d51be37a5` |
| *New cloud computer* in one sheet, and from a phone's first setup | built | `2d07d9860e` (#527), `c24a836b0b` (#528) |
| A waking computer shown as waking | built | `aaddd84493` (#513) |
| A dead relay connection noticed within seconds after a pause | built | #1183 |
| A failed update no longer keeps it awake | built | #1374 |
| MFA or a passkey on accounts that have a cloud computer | open | |
| Memory admission: a new agent process waits until memory fits one more | open | |
| [Encryption at rest](#encryption-at-rest) where the provider has none | open | |
| [Staged rollout](#staged-rollout) of host updates | open | |
| A push to the owner when a refused key keeps an idle computer running and billing | open | |
| The follow-ups of [testing](#follow-ups-found-while-testing) | open | |

The first three open parts were planned before the launch. All of them but memory admission and the push are also in the scope of [cloud agent infra](cloud-agent-infra.md), which is proposed.

## Open decisions

None recorded here. Whether and in what order the open parts are built is asked in [cloud agent infra](cloud-agent-infra.md#open-decisions).

## Not doing

- 2026-12-29: Keep the current [keeper, vault and first-connection design](#agents-and-the-hosts-secrets).

- **Charging for it, or running machines on Codync's own account**: users bring their own.
- **Moving bots to the cloud in one tap, with the local copy frozen**, and **lending the user's own computer to the cloud's bots**: ideas from MausBot noted for later, which nobody took up.
- **A notice on the devices that hold an update back** ("Update Codync to get your cloud computer's newest version"): designed with the soft update, and not in any app. Why it was left out is not recorded.
- **The same version rule for the user's own computers**, where an update would wait until every device can use it: noted for later on 2026-10-24, and nobody took it up.
- **Sealing old rows again in the cron after a key rotation**: it comes with the first real rotation. Until then an old key stays while a row names it.
- **A ready-made template of the machine**: a saved snapshot for each release could replace the setup script, if its few seconds ever matter.
- **More sizes**: later.
- **Creating one from the terminal UI**: it always runs on a host.
- **A server the user runs themselves**: that works already, without any of this ([Linux servers](../guides/linux-servers.md)).

## Agents and the host's secrets

Decided 2026-11-09 after comparing [prior art](codync-cloud/prior-art.md#agent-sandboxes), and built the same day. How it works is on [agents and secrets](../features/codync-cloud/agents-and-secrets.md). The design stays in place.

- **The provider's own user is left alone**: the provider's machine agent runs as it and needs its sudo. On Boat that agent uses it for its snapshots (taking it away made `SNAPSHOT-INC` fail), keeps its credentials in a file that user can read, and may read any file: anything running as that user could drive it. So the host and its agents got a user of their own.
- The provider keeps full control of the machine: that is its side of the line, as before.

**Decided against on 2026-12-29**

- A separate OS user for the host or having apps seal new secrets directly to the keeper. The host continues to pass new secrets to the keeper.
- A provider-supplied secret on every boot for vault key requests. The existing vault key flow stays in place.
- An extra confirmation or notification when a new device on the account first connects to a cloud computer. The computer continues to approve its account's devices automatically.

## Encryption at rest

In transit everything is end to end encrypted already. At rest, to add: keep `~/.codync` (transcripts, identity key) and the agent sign-in folders in an encrypted folder (fscrypt or gocryptfs) whose key is never on the disk. The Cloudflare Worker keeps one key per machine, sealed, and writes it to `/tmp` through Boat's files API on every start (`/tmp` isn't in snapshots); the host unlocks the folder before it starts. A snapshot copy, wherever Boat stores it, is then ciphertext. Cost: one extra API call per wake.

MausBot's homes get this from Fly volumes, on by default. Boat documents no disk encryption, and snapshot copies may be stored outside the EU. **Honest limit**: while the machine runs, its operator can in principle read its memory and open files; no software encryption prevents that without confidential VMs, which Boat doesn't offer. The privacy page says so.

## Staged rollout

Internal accounts first, then batches; a host that isn't `relay ready` within a few minutes of updating stops the rollout. Today every cloud computer takes its target when it next sleeps.

## Follow-ups found while testing

1. ~~Host restarts `codync-screen` every 30 s forever on a machine with an X display but no GStreamer libraries~~: done 2026-11-12, `supervise_linux_helper` backs off to two minutes and says why once per failing streak.
2. ~~Remote screen can't work on InstaBox's Xvnc desktop~~: done 2026-11-12, every cloud computer gets a [desktop of its own](../features/remote-screen.md#cloud-computers).
3. Check each agent's sign-in on a headless machine (Codex: device-code login).
4. ~~Keep the provider's desktop for its own user~~: done 2026-12-29 for InstaBox's and boxd's (#1771), by the
   first-boot setup ([how](../features/remote-screen/cloud-computers.md#the-providers-own-desktop)). Left: a run on a real
   InstaBox and boxd machine, and a check of Boat's Xorg `:0`.

## Detail pages

- [The first design](codync-cloud/first-design.md), on Fly Machines or InstaBox: read it when you ask where the architecture came from.
- [Prior art](codync-cloud/prior-art.md): MausBot Cloud, and how other sandboxes keep secrets from agents.
