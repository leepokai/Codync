---
description: Read before you change a cloud provider's driver (Boat, InstaBox, E2B), add a provider to Codync Cloud, or change how a machine the user already has is added.
---
# Codync Cloud: providers

Part of [Codync Cloud](../codync-cloud.md). Each provider is a `Driver` in `cloud/machines/src/`, a package that builds requests and reads answers but sends nothing and holds no key. boxd has a [page of its own](boxd.md). Why these four, and the ones looked at: the [providers plan](../../archive/codync-cloud-providers.md).

## Contents

- [The driver](#the-driver)
- [What differs](#what-differs)
- [Boat](#boat)
- [InstaBox](#instabox)
- [E2B](#e2b)
- [Machines already in the account](#machines-already-in-the-account)
- [The host that ran there before](#the-host-that-ran-there-before)
- [Adding a provider](#adding-a-provider)

## The driver

The Cloudflare Worker speaks to a provider only through its `Driver` (`types.ts`): the same verbs for each (`create`, `get`, `sleep`, `wake`, `destroy`, `checkKey`, `checkAdmin`) and readers that turn answers into a `Machine` or an `Outcome` with a `Failure` in Codync's words. What differs in kind is a member present or not, which the Cloudflare Worker decides from, never from a provider's name:

| Member | Means |
|---|---|
| `setsUpAtCreate` | the create call takes the claim ticket and the setup script (Boat) |
| `setup` | a command can be run on a running machine, which writes the ticket and starts the setup detached (output in `~/.codync-setup.log`). Boat's serves only added machines |
| `list` | the account's machines can be listed: with `setup`, the apps offer to add them |
| `protect` | a new machine starts with something open to anyone, which is closed before the setup is sent (boxd) |
| `backup` | a stopped machine's own disk expires, so a backup is saved `beforeDays` into its sleep and it can come back from that (Boat) |
| `deleteHistory` | the provider keeps automatic snapshots of earlier states (Boat) |
| `keepAwake` | a running machine stops itself after a while unless told again (E2B) |

A computer's `snapshots`, whether *Delete snapshots* has anything to erase, is true with `deleteHistory` or `backup`.

## What differs

| | Boat | InstaBox | E2B | boxd |
|---|---|---|---|---|
| Runs in | EU | US | US | EU |
| Sleep | stop: the disk is kept, memory isn't after a while | pause: memory and processes kept | pause: memory and processes kept | hibernate: memory and processes kept |
| Stopped disk | expires after 14 days, so a backup on day 10 | kept until deleted | kept until deleted | kept until deleted |
| Stops on its own | no | after 30 idle minutes | at the end of its run | after hours without traffic |
| The key reaches | the `codync` environment | its workspace | its project | its organization |
| Runs commands | only with `exec`, which Codync's key lacks | yes | yes | yes |

## Boat

`boat.ts`, `https://boat.dev/api/v1`. Ubuntu VMs, `small` = 2 vCPU and 4 GB.

- A sandbox is made in environment `codync` with `noEnv` (none of the account's secrets inside), no monitoring (Boat otherwise keeps command and process output) and no auto-stop, except on a test cloud (`CLOUD_AUTO_STOP_SECONDS`; Boat's trial refuses sandboxes without one).
- A stop snapshots the disk. A resume within minutes finds the same warm machine with its processes, a later one boots a fresh machine from the snapshot, with the OS and preinstalled tools of Boat's current image.
- Files go in the create call, never on a command line, which Boat keeps a history of.
- Deleting a sandbox or its snapshots needs its id again in a header.

## InstaBox

`instabox.ts`, `https://api.instabox.sh`. Firecracker machines: Debian, systemd, a user with passwordless sudo, its home on the kept `/data` disk.

- Every change answers 202 with an operation and needs an `Idempotency-Key`; a delete also `X-Confirm-Delete: <id>`. A machine that is `running` but not `runtime.ready` is still starting: `exec` doesn't work yet.
- It is made from the `agent-browser` template, one of the few a free workspace may use, with `vault: false, secrets: []`: a machine with the account's secrets sends its HTTPS through InstaBox's proxy.
- The setup is one `exec` (`bash -s` on its input), which returns at once while the setup goes on.
- A machine idle for 30 minutes is paused by InstaBox, which a free machine can't turn off. The next wake starts it, as after Codync's own sleep.
- `concurrency_limit` and `quota_exceeded` are busy or the plan's limit, as each answer's `retryable` says.

## E2B

`e2b.ts`, `https://api.e2b.app`, the key in `X-API-Key`. Firecracker sandboxes from the `base` template: Debian with systemd, 2 vCPU and about half a GiB of memory, which only a template build in the user's account could change. The setup adds 2 GiB of swap.

- E2B names no sandbox, so Codync's name goes in `metadata.name`, with `codync: "cloud"` beside it.
- **Runs end.** A sandbox stops at its `timeout`, which `autoPause` turns into a pause. Codync creates and wakes it with an hour, which every plan allows, and the cron renews it while it runs. One run lasts at most 1 h on Hobby and 24 h on Pro; after that the renewal is refused, E2B pauses it and the next message wakes it.
- **The setup runs through the sandbox's own envd** (`https://49983-{id}.e2b.app`, `process.Process/Start`): a Connect stream with the sandbox's own token, never the key. `HttpRequest.url` and `raw` exist for it, and `sendWith` reads the stream as its list of messages. It counts only when the stream ends without an error and the process exits 0.
- E2B takes only `[a-z0-9-]` in an idempotency key.

## Machines already in the account

Every provider whose driver has `list` and `setup` offers the machines the user already has, today all four. `GET /v1/cloud-computers/importable?provider=` lists those Codync doesn't run, and `POST /v1/cloud-computers {provider, providerId, name}` adds one instead of making one.

| Provider | List | Run the setup | The key |
|---|---|---|---|
| Boat | `GET /sandboxes` | `POST /sandboxes/{id}/commands` | needs the `exec` action and the sandbox's environment. The key Codync's steps make has neither, so its list shows only Codync's environment, and adding one fails with what the key lacks |
| InstaBox | `GET /v1/machines` | `POST /v1/machines/{id}/exec` | the usual one |
| E2B | `GET /v2/sandboxes?state=running,paused` | envd | the usual one |
| boxd | `ListVms` | `Exec` | the usual one |

- It counts toward the account's three and gets the same setup; a sleeping one is woken first, so a plan's limit says why before the computer is added.
- One whose provider refuses the setup for a reason the owner must fix is taken out again, with that reason.
- It is marked `imported`: deleting it only takes it out of Codync.

## The host that ran there before

An added machine may already run a Codync host as the provider's user, installed by a sandbox service or by the user. The setup takes it over (`takeOverLines`, `movedLines` in `cloud-setup.ts`):

1. Its bots are exported with its own binary, its service is turned off and its unit file set aside, since `install.sh` would restart it and it would take the claim ticket. Its data folder stays.
2. Codync's host is installed on the first free port from 19222 (never the old host's, so that can come back) and imports the bots (`codync-host import --moved`, which reports `cloud_bots_moved`).
3. When no bot came over, the old unit is put back and started, with its data as it was. When only some did, what moved stays on Codync's host, the old one stays stopped so that no bot runs on both, and the export is kept (`partial`).

If the old host was in the user's account, its computer stays there, offline, for the user to remove.

## Adding a provider

1. A driver beside the others, registered in `drivers` (`index.ts`), with its request and answer tests in `cloud/machines/test/`.
2. An entry in `PROVIDERS` (`cloud/src/cloud-credentials.ts`): name, region, `plan` (what it costs), key prompt, how to make the key (`setup.page`, `setup.steps`, the last one "Copy the key and paste it below.", and `setup.commands`) and its free plan (`offer`), if any. Every `plan`, step, `label` and `detail` sentence goes into every language catalog.
3. Its base URL override for tests in `sendWith`.

No migration: no `CHECK` names providers. A provider that asks to be added is asked whether it can give a test key ([cloud computer providers](../../guides/issue-pr-review/comments-to-authors.md#cloud-computer-providers)).
