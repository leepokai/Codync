---
description: Read before you change when a cloud computer sleeps or what wakes it, or when one doesn't sleep, doesn't wake, loses its backup or shows the wrong state.
---
# Codync Cloud: sleep and wake

Part of [Codync Cloud](../codync-cloud.md). A sleeping machine costs its owner little or nothing, so the host asks to sleep as soon as nobody needs it, and the relay wakes it when somebody does. Host: `host/src/remote/managed.rs`. Cloud: `cloud/src/routes/cloud-host.ts`, `cloud-machines.ts`, `relay.ts`, `relay-wake.ts`.

## Contents

- [When it sleeps](#when-it-sleeps)
- [Asking to sleep](#asking-to-sleep)
- [A stop that fails](#a-stop-that-fails)
- [What wakes it](#what-wakes-it)
- [Back on the relay](#back-on-the-relay)
- [Backups](#backups)
- [Delete snapshots](#delete-snapshots)

## When it sleeps

The host decides. It asks after 10 minutes (`IDLE`) in which all of this held:

- no turn runs, no thread's task waits between turns, no agent setup terminal is open, no routine runs;
- no device or local app is connected.

It also has to be awake for at least 2 minutes, registered and connected to the relay, with no routine due within 5 minutes. A thread waiting for the owner's approval counts as at work and keeps the computer awake.

`CODYNC_SLEEP_IDLE_SECS` shortens the 10 minutes in tests.

## Asking to sleep

`POST /v1/host/sleep {wakeAt, analytics}`: `wakeAt` is a minute before the next routine. The cloud, in this order:

1. offers an [update](updates.md#the-soft-update) instead (`{update}`), when a newer release suits the account's devices;
2. records the machine `stopping`;
3. asks the computer's relay, which refuses while a device is connected (`409 conflict`), else counts the host as offline from now on, since a stopped machine's socket may never close, and keeps `wakeAt`;
4. has the provider stop the machine, with the owner's key.

`cloud_sleep_asked` says what came of it.

## A stop that fails

- The relay keeps the host, or can't be reached: the machine is put back as it was recorded.
- The provider turns the stop down (the key, busy, any refusal): it is `running` again, so the first wake takes the host back. A refused key leaves no wake able to read the machine, so that host is put back online at once (`/internal/awake`).
- The provider fails (5xx): it may have stopped all the same, so it stays `stopping`.
- For two minutes (`STOP_SETTLE_MS`) after the request, a machine the provider still reports running stays `stopping`: the stop hasn't taken effect yet, so its host keeps waiting and a wake keeps trying. After that, running means the stop failed, and the host is taken back online.
- The machine may freeze before the cloud's answer arrives. Unless the cloud refused, the host then asks whether it was woken, as below (`may_have_slept`, outcome `unanswered`).

## What wakes it

The computer's relay calls `wake` when a device connects, a mailbox message or a routine's webhook arrives, an access request comes in, or `wakeAt` passes. It asks at most once a minute (`WAKE_DEBOUNCE_MS`); a wake asked for sooner is tried once the minute is up, since the computer may have gone back to sleep. One the provider can't do yet is tried again every 20 seconds (`WAKE_RETRY_MS`). One only the owner can fix isn't retried.

While it wakes, devices get `presence.waking` and show "Waking the computer…" instead of offline. After 5 minutes (`WAKING_SHOWN_MS`) it shows offline. Only the relay says a computer is waking: the account list's `starting` stays when a host never comes back.

`cloud_computer_woken` reports each start asked of a provider with its cause, `cloud_computer_awake` how long it took until the host was back.

## Back on the relay

- After a wake with a fresh boot, systemd starts the host, which registers and connects.
- After one that kept memory, the same process goes on with its old socket. A host that asked to sleep polls `GET /v1/host/sleep` every 3 seconds and reconnects once the machine has left `stopping` and `stopped` (`wait_for_wake`).
- After a pause Codync didn't ask for, the host sees the wall clock jump and replaces a dead connection within about 20 seconds ([heartbeat](../../reference/remote-relay.md#76-心跳重連限流)).

## Backups

Only where a stopped machine's own disk expires, which is Boat: after 14 days. Once it has slept for 10 days, counted from its sleep request however late the stop is seen, the cron saves a backup that never expires (a Boat saved snapshot, `saveBackups`), and again under the same name if the computer woke since. When a wake is answered that the snapshot expired, a new sandbox starts from the backup and takes the machine's place: the same disk, another provider id (`fromBackup`).

## Delete snapshots

*Delete snapshots* erases the saved history, Boat's earlier snapshots and the backup, and keeps the computer. Only while it is awake: asleep, its snapshot is all it has. A provider that keeps neither has nothing to erase, so the apps don't offer it. *Delete cloud computer* erases everything: [deleting](../codync-cloud.md#deleting).
