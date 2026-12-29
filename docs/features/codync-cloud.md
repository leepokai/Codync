---
description: Read before you change cloud computers (Codync Cloud), or to find what one is, who can have one, how it is made and where its code is.
---
# Codync Cloud

A cloud computer is a Linux machine on **the user's own account with a cloud provider** (Boat, InstaBox, E2B or boxd) that Codync runs for them: it creates it, claims it to the user's Codync account, puts it to sleep and wakes it. The provider bills the user; Codync charges nothing and has no provider account for users. It is a beta feature. To every app it is a computer like any other, reached over the relay's end-to-end encrypted channel, so bots work and routines fire with no computer of the user's switched on.

Why it is built this way and what is still open: the [plan](../plans/codync-cloud.md). What a user reads: `web/content/docs/codync-cloud.mdx`. Testing one: [cloud computer testing](../guides/cloud-computer-testing.md).

## Contents

- [Detail pages](#detail-pages)
- [Who can have one](#who-can-have-one)
- [From create to claimed](#from-create-to-claimed)
- [In the apps](#in-the-apps)
- [Deleting](#deleting)
- [What the cloud does on its own](#what-the-cloud-does-on-its-own)
- [Trust](#trust)
- [Where the code is](#where-the-code-is)

## Detail pages

| Page | Read it for |
|---|---|
| [Provider keys](codync-cloud/provider-keys.md) | the API key a user gives Codync: how it is made, checked, sealed, used and refused, and what Codync can do with it |
| [Providers](codync-cloud/providers.md) | the `Driver` each provider is, what differs between Boat, InstaBox and E2B, adding a provider, adding a machine the user already has |
| [boxd](codync-cloud/boxd.md) | the same for boxd, whose API and public address need more care |
| [Sleep and wake](codync-cloud/sleep-and-wake.md) | when a computer sleeps, what wakes it, a stop or a wake that fails, backups and snapshots |
| [Versions and updates](codync-cloud/updates.md) | which host a cloud computer runs, and the emergency floors |
| [Agents and secrets](codync-cloud/agents-and-secrets.md) | the users on the machine, and the keeper that holds its secrets |

Its screen is on [remote screen](remote-screen.md#cloud-computers), its bots' access to the user's other computers on [remote computers](remote-computers/cloud-computers.md), its way into a network on [codync-network](codync-network.md). The wire is in [remote relay](../reference/remote-relay.md).

## Who can have one

- Every account signed in to Codync, on a cloud whose Cloudflare Worker can seal keys (`CLOUD_SECRET_KEYS` is set). Without it `GET /v1/cloud-computers` answers `available: false`, creating is refused (`403`) and the apps show no Codync Cloud section.
- Up to three per account (`CLOUD_COMPUTER_LIMIT`), each on a provider the user gave a key. Added machines count too.
- One size, `small` (`SIZE`), which each driver turns into what its provider has.

## From create to claimed

1. **Create.** `POST /v1/cloud-computers {provider?, name?}` checks the limit and the key, makes a one-time claim ticket for this user (30 minutes, `CLOUD_CLAIM_TTL_MS`) and asks the provider for a machine. `provider` may be left out while the user gave only one key. The row in `cloud_machines` also holds the sealed key to the machine's [vault](codync-cloud/agents-and-secrets.md#the-vault-key).
2. **Setup.** Boat takes the ticket and the setup script in the create call. The others take nothing then, so `setUp` sends both as one command once the machine runs, with a new ticket, so the host has its whole 30 minutes: on the apps' reads while it prepares, or the cron's. One read takes it at a time (`setup_at`). A machine its provider paused before it got them is started again.
3. **First boot.** The script (`cloud/src/cloud-setup.ts`) installs the host from the cloud's release channel, the keeper and the agents' user, then the desktop. Machines under 2 GB of memory get 2 GiB of swap, ones without D-Bus and logind get those first, and Boat's agents that install themselves on first use are installed.
4. **Claim.** The host finds `~/.codync/managed.json`, marks itself a cloud computer (`cloud_managed`), registers, and signs `POST /v1/host/claim`, which names the keeper's key. A claim that is done or finally refused deletes the ticket; other errors are tried again (`host/src/remote/claim.rs`).
5. **Access.** The ticket sets `Approval::Auto`: the computer approves the account's own devices by itself, with no QR code and no six digits, and the apps ask by themselves.

The computer carries the name the user gave the machine: in the account, in its `hello`, and after a rename (`PATCH`) as a `name` event. Every app draws it with a cloud. Until it has a name it is *Codync Cloud*, never its hostname, which changes with each wake.

An agent signs in from any device in its setup terminal, which runs on the computer over the encrypted channel, so its tokens never pass through Codync's servers.

## In the apps

- **Computers → Codync Cloud** (iOS `CloudComputerSection`, Android `CloudSettings.kt`, desktop `CodyncCloudSection`) lists them with the provider's logo, the name, and provider · region · state, or in red what to fix while the provider turns the key down. The `⋯` has *Rename…*, *{provider} API key*, *Delete snapshots* (where there are any) and *Delete cloud computer*.
- **+** opens *New cloud computer*, three steps in one sheet: the provider with where it runs and what it costs, *Connect {provider}* when it has no working key, then the name and *Create*, with the machines already in that account below it. At the limit **+** still opens, with *Create* off and why, so every provider's key stays in reach.
- **First run on a phone**, signed in: *Start a cloud computer* opens the same sheet, then `CloudStartView` waits until the computer is reached. *Skip* and *Back* stop waiting, and the computer turns up when it is ready.
- The desktop app reaches a cloud computer only while its window is in use, so the computer can still sleep (`apps/desktop/src/main/channel/`).
- The terminal UI has none of this: it runs on a host.
- Providers, their prices and the steps to make a key come from the cloud (`PROVIDERS`), so a new one shows in every app with no release; only the translations of its sentences need one.

## Deleting

- *Delete cloud computer* deletes the backup, then the machine with its snapshots, takes the computer out of the account and erases its vault key. The backup goes first: one that can't be deleted yet keeps the computer listed, so the delete can be tried again.
- One added from the provider account (`imported`) only leaves Codync; the machine stays.
- Deleting the Codync account stops every machine, then forgets them and the keys: the machines stay in the user's provider accounts. While a provider is busy the webhook fails, so Clerk sends it again and the key is still there (`forgetCloud`).

## What the cloud does on its own

Every 15 minutes (`cloudUpkeep` in `cloud/src/api.ts`), each part by itself, so that one failing doesn't stop the rest: read the release channel's latest version, set up machines still waiting for it, save due backups, renew E2B's runs, and tell awake computers below `HOST_FLOOR` to read their update order.

## Trust

Self-hosted Codync keeps the cloud unable to grant access to a computer. A cloud computer can't: Codync's Cloudflare Worker provisions the machine with the user's key, the machine approves the account's devices by itself, and the provider runs the hardware. The user's code, agent sign-ins and transcripts live in their own account with that provider. The channel stays end-to-end encrypted, so the relay sees ciphertext only. While a machine runs, its provider can in principle read its memory and files. What the key lets Codync do is in [provider keys](codync-cloud/provider-keys.md#what-codync-can-do-with-it).

## Where the code is

| Part | Where |
|---|---|
| Routes for the apps | `cloud/src/routes/cloud-computers.ts`, `cloud-credentials.ts` |
| Routes for the host and its keeper | `cloud/src/routes/cloud-host.ts`, `cloud-keeper.ts`, `hostClaim` in `host.ts` |
| Machines, wakes, backups | `cloud/src/cloud-machines.ts`, `relay-wake.ts`, `relay.ts` |
| Providers | `cloud/machines/` (requests and answers only; it sends nothing), `cloud/src/cloud-credentials.ts` (sends them) |
| First boot | `cloud/src/cloud-setup.ts` |
| Host | `host/src/remote/managed.rs`, `claim.rs`, `host/src/keeper/` |
| Tests | `cloud/test/cloud-*.test.ts`, `cloud/machines/test/`, `cloud/test/e2e/`, `apps/desktop/e2e/cloud-*.spec.ts`, `apps/maestro/cloud-*.yaml` |

Its PostHog events are the `cloud_*` rows of [analytics events](../reference/analytics-events.md). The cloud itself reports a computer's wakes only while that computer's own host last said its owner shares analytics.
