---
description: Read before you change which host version a cloud computer runs, how an app reports its version to the cloud, or an emergency floor.
---
# Codync Cloud: versions and updates

Part of [Codync Cloud](../codync-cloud.md). The cloud picks a cloud computer's host version, so that it never outruns the user's own apps: the host's automatic updater is off there (`is_managed` in `host/src/update/mod.rs`). Cloud: `cloud/src/app-versions.ts`, `host-releases.ts`. Host: `update_to` in `host/src/remote/managed.rs`. Rules for every computer: [compatibility](../../reference/compatibility.md).

## Contents

- [What the cloud knows](#what-the-cloud-knows)
- [The soft update](#the-soft-update)
- [An app that needs a newer host](#an-app-that-needs-a-newer-host)
- [The owner's update](#the-owners-update)
- [The hard update, for emergencies](#the-hard-update-for-emergencies)

## What the cloud knows

- **Each app's version.** Every request an app makes to the Cloudflare Worker, and the relay connection it opens, carries `Codync-App: <platform>/<version>; minHost=<version>`. The app names its own `minHost`, so the cloud never looks it up. Device requests are signed, so it is kept on that device's row (`devices.app_version`, `min_host`, `app_seen_at`), rewritten at most hourly while unchanged. The terminal UI runs on the host and sends none.
- An app that sends nothing, or something malformed, never holds an update and is never blocked. Neither does a device unseen for 30 days.
- **Each release's `minApp`.** The cron reads the latest `codync-host-compat.json` of the cloud's release channel (GitHub on main, the [dev release channel](../../guides/development/releases.md#dev-release-channel) on dev) and keeps each version it sees in `host_releases`; versions above the latest are dropped. It is a file of its own because older hosts refuse a manifest with unknown fields. A release that is the latest for less than one cron interval is never seen.

New cloud computers install the channel's latest release.

## The soft update

When an idle host asks to sleep, the cloud answers with the newest release that every device of the last 30 days can use: its `minApp` at most the oldest app, its version at least the highest `minHost`. That needn't be the latest: with the host on 2.24, a latest 2.27 that needs app 2.26, releases 2.25 and 2.26 that need 2.21, and an oldest app of 2.22, the host goes to 2.26. The host installs it, restarts, and sleeps after its next idle time, so a wake never lands on a restart.

When the cloud names a release again that this process already asked for, that install failed: the host sends `declineUpdate` with it, sleeps, and tries it again after its next wake (`cloud_sleep_asked`, `outcome: declined`).

There is no staged rollout: every cloud computer takes its target when it next sleeps.

## An app that needs a newer host

When a device connects whose `minHost` is above the computer's version, the cloud tells the host, which reads an order in `/v1/host/state` and installs it at once, also in the middle of a task: bots' sessions resume. A sleeping computer wakes for the connection first. The order names the oldest known release at or above that `minHost` (`urgentUpdate`), so the account's older apps keep working.

The app says the cloud computer is updating meanwhile, and that it didn't update after 10 minutes: [compatibility](../../reference/compatibility.md#what-each-client-does).

## The owner's update

*Update* on the computer's Codync row installs the latest release from any device, as on any computer (`installHostUpdate`, offered through `hello.canUpdate` and `latestVersion`), also past what the oldest app can use. A device below that release's `minApp` then gets *Update this app*.

## The hard update, for emergencies

Cloudflare Worker settings, set by an operator for a security fix or a critical bug:

- `HOST_FLOOR` with `HOST_FLOOR_REASON`. A cloud computer below it gets a forced order: the cron tells awake ones within 15 minutes, a sleeping one reads it when it next connects. It may still register, since its order comes with its state. A self-hosted computer below it is refused at registration (`426 hostUpdateRequired` with the reason), and its host then looks for an update at once (`update_soon`).
- `APP_FLOOR_IOS`, `APP_FLOOR_ANDROID` and `APP_FLOOR_DESKTOP` with `APP_FLOOR_REASON`. An app below its platform's floor gets `426 appUpdateRequired` on every request and shows *Update this app*.

Whoever sets one also tells the affected users by push and email: nothing sends that by itself.

Prefer a fix that keeps compatibility, so that only hosts move. Raise an app floor only when the app itself is affected or the fix can't be compatible.
