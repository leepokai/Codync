---
description: Read before you run Codync Dev beside the production app, or when the two share or miss an account, a port or a notification.
---

# Codync Dev and production side by side

Codync Dev uses the same source as Codync, with a separate installed identity and local state. Production identifiers and storage locations remain unchanged. Do not copy production credentials, host identity keys, databases or paired devices into Dev; sign in and pair test devices independently.

Both variants use the original Codync icon. The installed name **Codync Dev** distinguishes the development app.

Desktop development and builds on macOS generate SF Symbols automatically, including the Apple sign-in logo. Packaging rejects a macOS build without the Apple logo assets; a fresh worktree does not need a separate `npm run icons` step.

## Contents

- [Choose a build](#choose-a-build)
- [Worktree sandboxes](#worktree-sandboxes)
- [Cleaning up leftovers](#cleaning-up-leftovers)
- [Idle dev accounts](#idle-dev-accounts)
- [Local secrets](#local-secrets)
- [Resource ownership](#resource-ownership)
- [Accounts, callbacks and notifications](#accounts-callbacks-and-notifications)
- [Troubleshooting a running host shown as Offline](#troubleshooting-a-running-host-shown-as-offline)
- [Local verification (2026-10-09)](#local-verification-2026-10-09)

## Choose a build

| Client | Production | Development |
| --- | --- | --- |
| Xcode iPhone scheme | `iOS` | `iOS Dev` |
| Xcode Screen helper scheme | `Screen` | `Screen Dev` |
| Desktop packaging | `npm run dist:<platform>:main` | `npm run dist:<platform>:dev` |
| Foreground host | `CODYNC_ENV=main cargo run -- serve` | `cargo run -- serve` |

`<platform>` is `mac`, `linux`, or `win`. Desktop `npm run dev` uses the development identity; in a linked worktree it runs a [sandbox](dev-app/worktree-sandboxes.md). In the main checkout, an unpackaged run needs a matching development host binary; it takes the first that exists of `CODYNC_HOST_BIN`, `apps/desktop/build/native/codync-host` (left by `dist:mac:dev`, or rebuilt alone with `node tools/native-host.mjs dev`) and `host/target/debug/codync-host`, so after a `dist:mac:dev` a plain `cargo build` isn't picked up. On Linux, install a development host as `~/.local/bin/codync-dev-host`; the production binary remains `codync-host`.

Xcode configurations separate environment from optimization: `Debug` and `Release` use production; `DevDebug` and `DevRelease` use development. The `iOS` archive remains `Release`, preserving Xcode Cloud's existing production scheme. Configure schemes through `apps/project.yml`, then regenerate with `xcodegen generate --spec apps/project.yml`.

## Worktree sandboxes

`npm run dev` in `apps/desktop` gives a worktree its own app, host, data folder and ports, so it never touches an installed Codync. [How to start, reach and stop one, phones included](dev-app/worktree-sandboxes.md). Only so many iPhone simulators are open at once: one nobody uses is shut down, and the next test opens it again, or waits for a place: [idle simulators](dev-app/idle-simulators.md).

## Cleaning up leftovers

`python3 -I tools/cleanup-dev-leftovers.py --after-merge <worktree>` is an agent's last command once its pull request is merged; without arguments the script only lists what `--apply` would remove. [What it takes and what it keeps](dev-app/cleaning-up.md).

## Idle dev accounts

The Clerk development instance holds 100 users, shared by everyone who signs in to Codync Dev, the sandboxes and CI; when it is full, CI can't make its test accounts. So an account nobody used for 30 days is deleted ([what its owner is told](../../CONTRIBUTING.md#codync-dev-accounts)). `cloud/src/idle-accounts.ts` decides and deletes, in the dev Cloudflare Worker's daily cron (03:40 UTC, `[env.dev]` only).

- **Use** is the latest of Clerk's times (created, signed in, active, the last given one more day because Clerk updates it late) and the dev cloud's own: a computer, device, cloud assistant, cloud computer or account action in D1. Clerk alone isn't enough: a host or phone goes on using the cloud with its own key for weeks without Clerk seeing it. A computer connected now counts however old its last time is.
- **Never deleted**: every `+clerk_test@example.com` account (`cloud-e2e`, sandboxes and CI runs, which [their own tools](dev-app/worktree-sandboxes.md) delete, so a running CI job is not affected), and a user whose *private metadata* in Clerk's dashboard has `{"keep": true}`. No email goes in the repository for this.
- **When in doubt, nothing**: a key that isn't `sk_test_`, an instance Clerk doesn't call `development` or that isn't the dev cloud's own (`CLERK_ISSUER`), or a Clerk page or D1 read that fails ends the run before any deletion. Each account is read again right before its deletion, one failure doesn't stop the others, and a run deletes 20 at most.
- **What goes with it**: Clerk's `user.deleted` webhook revokes the account's devices and grants, takes its computers out of it, and deletes its assistants, icons and Codync Cloud keys (`cloud/src/routes/webhooks.ts`). The account's row stays in D1 marked `deleted`, without its email (`FORGET_DELETED_EMAIL`, set in `[env.dev]` only), and so do its revoked devices.

**Two settings** in `cloud/wrangler.toml`'s `[env.dev]` hold deletion. `IDLE_ACCOUNTS`: with `delete` (its value since 2026-12-19) the daily run deletes, with anything else it only lists. `IDLE_ACCOUNTS_DELETE_FROM`: the earliest time anything is deleted, by the daily run or by `npm run idle-accounts -- --delete`, however long an account has been idle; empty or not a real time, nothing ever is. It is 30 full days after the owners of the accounts that existed on 2026-12-19 were emailed; people who sign up later have [CONTRIBUTING](../../CONTRIBUTING.md#codync-dev-accounts). They hold back only this code: a user deleted in Clerk's dashboard or with the key by any other script is gone at once. A change takes effect when it is merged into `dev`. Each daily run that finishes leaves its report (counts and user ids; `"mode": "report"` until that earliest time, whatever `IDLE_ACCOUNTS` says) in D1 for 30 days; one that stopped at a failed check, and a run by hand, leave none:

```sh
cd cloud
npx wrangler d1 execute codync-dev --env dev --remote --command "SELECT datetime(created_at/1000,'unixepoch') AS at, result FROM audit_events WHERE action='accounts.idle' ORDER BY id DESC LIMIT 3"
npm run idle-accounts               # the same list now (your wrangler login and .env.development)
npm run idle-accounts -- --delete   # deletes up to 20 now; only lists before IDLE_ACCOUNTS_DELETE_FROM
```

A local Worker can't show who is idle. `[env.local]` has its own `CLERK_ISSUER`, so with the real dev key the run is refused; with the issuer set to the dev instance's it still refuses an empty D1, and with a few local accounts in it, it judges everyone else by Clerk's times alone, so people who only use the dev cloud look idle. Use such a run only to check the cron itself, never with `IDLE_ACCOUNTS=delete`; `npm run idle-accounts` gives the real list.

It is a Worker cron and not a GitHub workflow because the dev database is already bound to that Worker: a workflow would need a Cloudflare token, which can't be limited to one database, in a public repository's CI.

## Local secrets

Secrets for running the project locally live in git-ignored env files at the main checkout's root, one per environment: `.env.development` for the Clerk and Cloudflare **development** instances, `.env.production` for production. `.gitignore` covers `.env` and `.env.*` but not `.env.*.example`, so each file has a committed template (`.env.development.example`, `.env.production.example`) listing its variables with placeholders; copy it and fill it in. Linked worktrees read the main checkout's file (through `git rev-parse --git-common-dir`), so a new worktree needs no setup. Real values never go in a template, a commit or a log.

- Dev tooling reads `.env.development` only and never loads `.env.production`; a variable already in the environment wins over the file.
- A development key is checked before use (`CODYNC_CLERK_SECRET_KEY` must be `sk_test_...`), so a production key put there by mistake is refused.
- Deployed secrets are set with `wrangler secret put` / `gh secret set`; the Cloudflare deploy tokens live only in the GitHub environments `dev` and `main` ([secrets](../reference/secrets.md#github-environments-dev-and-main)), never in these files; only keys that can't be reissued keep a copy in these files. Every variable and every other key the project uses: [secrets](../reference/secrets.md).

## Resource ownership

| Resource | Production | Development |
| --- | --- | --- |
| Cloud | `https://api.codync.dev` | `https://dev-api.codync.dev` |
| iOS bundle | `com.pokai.Codync.ios` | `com.pokai.Codync.ios.dev` |
| iOS App Group | `group.com.pokai.Codync` | `group.com.pokai.Codync.dev` |
| iOS Keychain group (team prefix omitted) | `com.pokai.Codync` | `com.pokai.Codync.dev` |
| Desktop bundle | `com.pokai.Codync` | `com.pokai.Codync.dev` |
| Android application ID | `com.pokai.Codync.android` | `com.pokai.Codync.android.dev` |
| Linux package / Windows package cache | `codync-desktop` | `codync-desktop-dev` |
| Desktop account callback | `com.pokai.Codync://callback` | `com.pokai.Codync.dev://callback` |
| Pairing and widget links | `codync://` | `codync-dev://` |
| Host default port | `19222` | `19223` |
| Host data | `~/.codync` | `~/.codync-dev` |
| macOS host launch agent | `com.pokai.codync.host` | `com.pokai.codync.dev.host` |
| Linux user service | `codync-host.service` | `codync-dev-host.service` |
| Windows Run key value | `CodyncHost` | `CodyncDevHost` |
| Windows supervisor | `codync-hostw.exe` | `codync-dev-hostw.exe` |
| macOS Screen helper identifier | `com.pokai.Codync.screen` | `com.pokai.Codync.dev.screen` |
| Host credential key (Keychain / Secret Service service) | `dev.codync.credentials` | `dev.codync.development.credentials` |

For a [distributed Mac build](development/releases.md#dev-mac-distribution), CI signs the universal Dev host and app with Developer ID. Local and distributed Dev share their Dev identity and data, so choose one per Mac. Both can run beside production.

On macOS, `native-host.mjs dev` signs the host with the Apple Development certificate when this Mac has it, so Keychain keeps trusting Codync Dev's host across rebuilds. After the first signed build it asks one last time for an existing key: choose **Always Allow**. Without the certificate the host stays ad hoc signed, and Keychain asks again after each rebuild.

The iPhone extensions inherit the parent environment. Electron Dev stores its browser session, account credentials and SSH profiles under its own `Codync Dev` user-data directory. SSH host-key storage and orphan-tunnel cleanup are also separate. Dev never installs production updates and does not rewrite the shared Claude Code status line.

Remote SSH lookup in Dev accepts the host bundled in `/Applications/Codync Dev.app` or `~/.local/bin/codync-dev-host`; it does not fall back to Homebrew's production host. The desktop's missing-host instructions therefore ask for a Dev build. iOS has no SSH installer or local host to manage. The terminal pairing screen names Codync Dev when it emits a Dev pairing link.

Stop only the variant being replaced. Avoid `pkill codync-host`, generic bundle lookups, or commands that stop both variants. macOS Dev's host can be stopped with `launchctl bootout gui/$(id -u)/com.pokai.codync.dev.host`; stop its installed desktop app with `tools/stop-desktop.sh "/Applications/Codync Dev.app"`. Never stop by name because the simulator uses the same name. Keep each worktree's Apple build products under its own `build/dd`.

## Accounts, callbacks and notifications

Register the development app identifiers, App Group and Sign in with Apple capability with the signing team. Configure the Clerk development instance to accept the new iOS identifier and desktop callback. These settings are external to the repository; a successful simulator build does not prove signing or sign-in works on a device.

Since 2026-10-10 the Clerk development instance lists `7FUM8A8H72.com.pokai.Codync.ios.dev` and `7FUM8A8H72.com.pokai.Codync.dev` under Native applications, with their `://callback` redirects. Without the iOS entry, Clerk rejects the Dev app's native Apple token: the log shows `sign_up.failed` with "You are not authorized to perform this request", and the app shows only "Couldn't sign in". Check the instance's Logs page first when sign-in fails.

The cloud adds `/v1/oauth/callback/dev` for connector sign-in, returning `codync-dev://oauth`. The existing callback keeps returning `codync://oauth`. Deploy the added route to the development Cloudflare Worker before testing connector sign-in from a Dev client.

The push relay seals the app bundle identifier into new tickets and selects that APNs topic. Existing tickets and registrations without a bundle identifier retain the production topic. Only the production and Dev iOS identifiers are accepted; alert and Live Activity destinations stay separate. Deploy this additive relay change before testing Dev notifications. APNs sandbox/production is a signing/distribution choice, independent of which Codync cloud is used.

## Troubleshooting a running host shown as Offline

Observed on 2026-10-09: a MacBook development host was online in development D1, while a Mac mini production app showed the same computer identity's old production record as Offline. Both hosts reported healthy relay connections. Their cloud environments differed.

Before resetting keys or pairing again:

1. Run the relevant bundled `codync-host cloud` on each computer. Compare `url`, `registered`, `connected` and `last error`.
2. Read `/health` on that host's port for `environment`, `computerId`, binary path and version.
3. Confirm the desktop app, its host and the iPhone app participating in the test use the same environment. An identical version number or Apple login does not establish this.
4. Refresh the account list. Working SSH or local access does not prove the clouds match.

An environment change is not a migration of the production account or host. The fresh Dev instance starts without production bots or permissions.

A local build from before the Dev split (2.11.x and earlier) uses the development cloud even when it is named **Codync**. Its `~/.codync` identity stays claimed in the development account, so Codync Dev phones list it and request access to it. Replace such a build with a release build, then unclaim that identity from the development account. Observed on 2026-10-10: a 2.11.2 local build ran as this Mac's production host.

## Local verification (2026-10-09)

- iOS Dev built, signed and launched on a physical iPhone. The app and both extensions use the Dev App Group; the signed app uses the separate Dev Keychain group and development APNs entitlement.
- The production iOS Release simulator build succeeded with its existing bundle identifiers, App Group and URL scheme. The Swift package's 55 tests passed.
- A signed macOS Dev app launched into an independent empty workspace. The existing host on 19222 and Dev host on 19223 ran together with different computer identities. Starting and stopping Dev left the original launch agent, token and Claude Code settings unchanged.
- Desktop type checking and regression tests passed; Rust tests and Clippy passed. Windows and Linux identities and package configuration were checked in tests, but their installed apps have not been exercised on those operating systems.
- Live Apple account sign-in, connector callbacks and APNs delivery require the external setup and deployments above. Local build success does not verify those flows.
