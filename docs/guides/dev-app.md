# Codync Dev and production side by side

Codync Dev uses the same source as Codync, with a separate installed identity and local state. Production identifiers and storage locations remain unchanged. Do not copy production credentials, host identity keys, databases or paired devices into Dev; sign in and pair test devices independently.

Both variants use the original Codync icon. The installed name **Codync Dev** distinguishes the development app.

Desktop development and builds on macOS generate SF Symbols automatically, including the Apple sign-in logo. Packaging rejects a macOS build without the Apple logo assets; a fresh worktree does not need a separate `npm run icons` step.

## Choose a build

| Client | Production | Development |
| --- | --- | --- |
| Xcode iPhone scheme | `iOS` | `iOS Dev` |
| Xcode Screen helper scheme | `Screen` | `Screen Dev` |
| Desktop packaging | `npm run dist:<platform>:main` | `npm run dist:<platform>:dev` |
| Foreground host | `CODYNC_ENV=main cargo run -- serve` | `cargo run -- serve` |

`<platform>` is `mac`, `linux`, or `win`. Desktop `npm run dev` uses the development identity; in a linked worktree it runs a [sandbox](#worktree-sandboxes). In the main checkout, an unpackaged run needs a matching development host binary; it takes the first that exists of `CODYNC_HOST_BIN`, `apps/desktop/build/native/codync-host` (left by `dist:mac:dev`, or rebuilt alone with `node tools/native-host.mjs dev`) and `host/target/debug/codync-host`, so after a `dist:mac:dev` a plain `cargo build` isn't picked up. On Linux, install a development host as `~/.local/bin/codync-dev-host`; the production binary remains `codync-host`.

Xcode configurations separate environment from optimization: `Debug` and `Release` use production; `DevDebug` and `DevRelease` use development. The `iOS` archive remains `Release`, preserving Xcode Cloud's existing production scheme. Configure schemes through `apps/project.yml`, then regenerate with `xcodegen generate --spec apps/project.yml`.

## Worktree sandboxes

`npm run dev` decides by checkout. The main checkout (its `.git` is a folder) runs the default Codync Dev: the launchd/systemd host on 19223 and `~/.codync-dev`, the one a physical iPhone pairs with. A linked worktree (its `.git` is a file) runs a sandbox beside it, so any number of worktrees and agents test at once:

- Host data in `~/.codync-dev-<worktree folder>`, which also holds the app's session, account and single-instance lock (`desktop/`). The window and menu bar read `Codync Dev (<name>)`.
- A port from 19300–19399, picked free on the first run and kept in that folder's `sandbox.json`, so a paired simulator stays paired.
- A host built from the worktree's own code (`node tools/native-host.mjs dev`; on Linux `cargo build`, honoring `CARGO_TARGET_DIR`; or `CODYNC_HOST_BIN`), started and stopped with the app, logging to `host.log`. No launchd/systemd service, and the dev cloud is off. In a new worktree on macOS, its `host/target` builds start cloned from the warmest checkout by the `post-checkout` hook ([build cache](build-cache.md)), so this first build takes seconds.
- Nothing in the system's credential store, so a sandbox never prompts and leaves nothing behind when its folder goes. The host runs with `CODYNC_VAULT=folder` (its key is `vault.key` beside the data; production builds ignore the switch, and end-to-end test hosts use it too) and the app with Chromium's `use-mock-keychain` (macOS) and `password-store=basic` (Linux; Windows keeps its key in the sandbox). Only file permissions protect these, so keep real tokens out of a sandbox and test them on the default Codync Dev. A sandbox made before this switch, or given a copy of a host's database, keeps using that Keychain key while it exists, so a copied database's secrets stay readable; deleting it or `--prune` leaves any item of its own in Keychain, and nothing cleans it up. On its first start after the switch, its app signs in again (on its own with a test account) and gets a new device key.
- The run prints the commands that pair a phone or simulator (`codync-host pair`), create the sandbox's iPhone simulator, boot its Android emulator and open the terminal UI against the sandbox.

Flags go after `npm run dev --`: `--shared` takes the default Codync Dev from a worktree (quit the main checkout's first); `--sandbox` runs a sandbox from the main checkout, for a second session on `dev`; `--name <name>` runs the sandbox of that name, for another copy of the same checkout; `--cloud` lets the sandbox use the dev cloud (each sandbox then shows as another computer); `--local-cloud` gives it its own local cloud on the sandbox port + 20000 (the host and app point at it, its data kept in the sandbox folder's `cloud/`, its log in `cloud/local-cloud.log`; a relay address saved in Settings doesn't apply there, since the host's `CODYNC_CLOUD_URL` comes first), which is also the default when the branch changes `cloud/` against `origin/dev` ([which cloud](cloudflare-testing.md#which-cloud-a-change-is-tested-on)); not on Windows yet, where `--local-cloud` is refused and such a branch runs with the cloud off; `--cdp` is the e2e sandbox: it opens the DevTools protocol on the sandbox port + 10000, gives the host the [stand-in agent CLIs](test-stack.md#stand-in-agents), reads no plan of this computer's own agent logins ([the machine's own accounts](test-stack.md#flaky-specs)) and keeps the app's windows off the screen ([headless by default](test-stack.md#headless-by-default)); `--headed` with it shows them; `--list` shows every sandbox, and the Clerk test accounts no sandbox on this computer owns; `--prune` first cleans up what removed worktrees left (merged worktrees, removals cut short, what still runs out of them) and stops the test devices no session holds ([cleaning up leftovers](#cleaning-up-leftovers)), then deletes the sandboxes whose worktree is gone (or no checkout any more: its `.git` went) with their Clerk test accounts, iPhone simulators and Android emulators, then those ownerless `sandbox-*+clerk_test` accounts (no other user is ever touched; a CI run's `sandbox-ci-*` only once it is two hours old), so run it after removing worktrees. A sandbox is cleaned up only once its Clerk test account is deleted: without the Clerk key, or when Clerk can't be reached, `--prune` keeps the sandbox folder (how a later run finds the account again) and exits 1. A sandbox that only ever ran without the key has no test account, so without the key clean up by hand instead: delete `~/.codync-dev-<name>`, the `Codync <name>` simulator and the `codync-<name>` emulator (`node tools/android-emulator.mjs delete <name>`). A sandbox on another computer using the same Clerk key loses its account to this sweep; its next `npm run dev` makes a new one.

A sandbox starts past onboarding (welcome and computer-access setup, only where the window hasn't chosen yet) with What's new seen on its version (to see the window, set the pref `whatsNewSeen` to an older version and reload); `--onboarding` clears those settings once per start, so the flow comes back (a signed-in sandbox passes the welcome screen by itself and lands on computer-access setup). With `CODYNC_CLERK_SECRET_KEY` (the Clerk **development** instance's `sk_test_...` key) in the git-ignored `.env.development` at the main checkout's root (copy `.env.development.example`) (every worktree reads that one file) or the environment, it also signs in its own Clerk test account `sandbox-<name>+clerk_test@example.com`: `tools/dev-account.mjs` finds or creates that user through the Backend API and mints a one-time sign-in token, which `account.ts` trades for a session (`ticket` strategy, unpackaged Dev runs only). The token is minted at every start and used only while the sandbox has no active session; the app also requires a `pk_test_` publishable key, and the key never reaches the host or the agents. Keys that aren't `sk_test_` are refused. Without a key a sandbox starts signed out; it never borrows Codync Dev's login.

Phones follow the same rule. In the main checkout, a simulator's or emulator's Codync Dev keeps your own account. From a worktree, on the worktree's test device (below), `npm run phone-account -- --ios <simulator udid>` or `-- --android <adb serial>` (in `apps/desktop`, beside `npm run dev`) signs it into the sandbox's test account, so the phone sees the sandbox computer in its account (run the sandbox with `--cloud`, or on a branch that changes `cloud/` on its own local cloud, with the phone pointed at it as `npm run dev` prints: `SIMCTL_CHILD_CODYNC_CLOUD_URL=<url>` in front of `npm run phone-account -- --ios`, an Android build with its overrides; and answer **Add to account** when its window asks: a computer joins an account only when told to). It mints a one-time token with the same `tools/dev-account.mjs`. On iOS the token goes in through the `CODYNC_DEV_SIGN_IN_TICKET` launch variable (`AccountSession.swift`). On Android it goes into a file that only adb's `run-as` can write (`NativeAccounts.signInForDevelopment`, debug builds only). Both apps trade it only against Clerk's development instance, and only while signed out. In the main checkout the tool needs an explicit `--name`. It only signs into a sandbox that has run once, so `--prune` can delete its account; `npm run dev` prints the exact command.

Test devices for a worktree:

- **iPhone: a new simulator per worktree.** `npm run dev` prints `Codync <name>`'s udid once it exists, and before that the command that creates it (`xcrun simctl create "Codync <name>" "iPhone 17"`): run it once, since simctl allows two simulators of one name. Install the worktree's iOS Dev build on it and test only there. The simulator holds Codync Dev's Keychain (device keys, Clerk session), pairings and notification permission, so a fresh one starts clean, carries nothing into another worktree's test, never touches a simulator signed into your account, and lets agents test at once. Allow notifications again on it when a test needs them. `--prune` deletes it with the sandbox, so it goes when the worktree does.
- **Android: a new emulator per worktree, like the iPhone's.** `npm run dev` prints `codync-<name>`'s adb serial once it runs, and before that the command that boots it, `node tools/android-emulator.mjs start <name>` (`<name>` is the sandbox's, by default this worktree's folder). It makes the AVD on the first start (Pixel 7, API 36 Google APIs of the host's CPU, 4 cores, 3 GB, `hw.keyboard=yes` for the instrumented suite; no disk is copied: a small `config.ini`, and the emulator builds the data partition from the system image) and boots it without a window unless the maintainer asked to watch it (`--window`; [headless by default](test-stack.md#headless-by-default)), printing the serial once Android has booted (about 1.5 minutes cold). `serial`, `stop` and `delete` do what they say. Install the worktree's debug build on it (`adb -s <serial> install -r -d …`) and test only there: every `adb` call names `-s <serial>`, since several emulators can run, and Maestro and `phone-account --android <serial>` take it the same way. A fresh AVD starts clean, so a test carries nothing into another worktree's, and no session waits for another's emulator: no lock. Each running emulator takes about 2.5 to 3.5 GB of memory and 1 to 2 GB of disk after its first boot (measured on 2026-12-12: 3.7 GB and 2.4 GB resident for two running, 1.7 GB and 1 GB on disk), so `npm run dev -- --prune` and the daily cleanup stop it once its sandbox isn't running and delete it with the sandbox ([cleaning up leftovers](#cleaning-up-leftovers)); stop one yourself when a test is done (`node tools/android-emulator.mjs stop <name>`). Your own Codync Dev stays on `codync_api36`, which only you start, and no tool here touches it; only a `codync-<name>` AVD is ever stopped or deleted. Only Maestro is still one at a time per Mac, across emulators too ([test stack](test-stack.md#phones-maestro)). On Linux and Windows, where the emulator is the computer's phone, the same tool and names apply (the SDK at `~/Android/Sdk` or `ANDROID_HOME`).
- **Linux: the Lima VM `codync-linux`, shared the same way.** An e2e or full-tier run that uses it takes the lock folder `/private/tmp/claude-$(id -u)/lima-codync-linux.lock` first, with the same rules as the emulator's (`mkdir`, your worktree's path in `owner`, `rm -r` to give it back; stale once its owner worktree is gone, or after an hour while nothing runs there), then `limactl start codync-linux` if it isn't running. Once no session holds the lock, `npm run dev -- --prune` and the daily cleanup `limactl stop` it, taking the lock while they do. Its CPU and memory stay as they were set: stopping it never changes them.

Still shared: macOS sees every unpackaged run as the same Electron app, so permissions and notifications are shared and a `codync-dev://` sign-in callback may reach another copy (test sign-in on the default Codync Dev); Codync Screen and computer use need the packaged `Codync Dev.app`; a global shortcut (the approval island's) goes to whichever app registered it first.

## Cleaning up leftovers

What runs and tests leave on the computer cleans itself up at the source: a task worktree that goes takes everything running in it along, the dev servers the host runs and what its thread left running through its shell (its sandbox's `npm run dev`, host and app; [dev servers](../features/dev-servers.md)), and so does a task's end for what its thread left running ([worktrees](../features/work.md#worktrees)); and an e2e run keeps Playwright's trace recordings in a temporary folder of its own that its teardown deletes (`apps/desktop/e2e/run-tmp.ts`; each DevTools connection's `playwright-artifacts-*` folder grew to about 10 GB and stayed when a run ended its workers). What a run interrupted, a failed task or a worktree removed by hand still leaves, `tools/cleanup-dev-leftovers.py` clears; run it daily (a Codync routine) from any checkout of the repository:

```sh
python3 tools/cleanup-dev-leftovers.py           # dry run: lists what it would do
python3 tools/cleanup-dev-leftovers.py --apply   # does it
```

It removes the worktrees (Codync's task worktrees, `.claude/worktrees`) whose commits are all in `origin/dev`, merged or rebased, with nothing uncommitted or untracked, untouched by git for 6 hours (`--idle-hours`), no agent working in them and no Codync task still running there, with their branch, after stopping what runs in them; finishes a removal that was cut short (only tracked files deleted and not staged: after the same idle hours; a folder whose `.git` went, or points to a record of this repository's that is gone, or what a Codync host left in its `worktrees-trash`: deleted; one whose record is another repository's stays, for `git worktree repair`); stops the processes whose program is in a worktree that is gone or that work there (a sandbox's `npm run dev`, host and Electron app, its esbuild; one that works in another worktree still there, such as a sandbox run from the gone one's build through `CODYNC_HOST_BIN`, stays, here and when a worktree is removed); runs `npm run dev -- --prune` (which needs the Clerk key: without it, it reports the sandboxes it kept and exits 1); deletes the `Codync <task id>` simulators and `codync-<task id>` emulators that have no sandbox folder left (one that has is `--prune`'s); stops the test devices no session holds (the Lima VMs `codync-linux` and `codync-untrusted`, the one outside pull requests run in ([running outside code](security-check.md#running-outside-code)), once their lock is free or stale, `codync-untrusted` first deleting the pull request copies unused for a week under that lock, `untrusted-vm.py prune`; a booted `Codync <name>` simulator or running `codync-<name>` emulator whose sandbox's host isn't running) and lists Gradle and Kotlin daemons, which end by themselves when idle (`./gradlew --stop` in `apps/android` ends them now); and deletes Playwright's and the e2e runs' temporary folders and Maestro's test output (`~/.maestro/tests`) untouched for a day (`--stale-hours`). It never stops an agent, what an agent runs itself, a shell, adb or the main checkout's Codync Dev, and never touches the main checkout, `/Applications`, any other simulator or AVD, your own `codync_api36` emulator or another Lima VM. `--only <step>,…` runs some steps, `--worktree <path>` limits the worktree step to one. `npm run dev -- --prune` (or `--list`, as a dry run) runs its worktree, process, simulator and device steps first, so it can run from any checkout, a worktree's included. Its decisions are tested by `tools/cleanup-dev-leftovers-test.py` (CI runs it on macOS for a PR that changes the script or its test; on another system it runs only the decision checks, since its process listing and scratch repository are macOS only).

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

On macOS, `native-host.mjs dev` signs the host with the Apple Development certificate when this Mac has it, so Keychain keeps trusting Codync Dev's host across rebuilds. After the first signed build it asks one last time for an existing key: choose **Always Allow**. Without the certificate the host stays ad hoc signed, and Keychain asks again after each rebuild.

The iPhone extensions inherit the parent environment. Electron Dev stores its browser session, account credentials and SSH profiles under its own `Codync Dev` user-data directory. SSH host-key storage and orphan-tunnel cleanup are also separate. Dev never installs production updates and does not rewrite the shared Claude Code status line.

Remote SSH lookup in Dev accepts the host bundled in `/Applications/Codync Dev.app` or `~/.local/bin/codync-dev-host`; it does not fall back to Homebrew's production host. The desktop's missing-host instructions therefore ask for a Dev build. iOS has no SSH installer or local host to manage. The terminal pairing screen names Codync Dev when it emits a Dev pairing link.

Stop only the variant being replaced. Avoid `pkill codync-host`, generic bundle lookups, or commands that stop both variants. macOS Dev's host can be stopped with `launchctl bootout gui/$(id -u)/com.pokai.codync.dev.host`; its app is **Codync Dev**. Keep each worktree's Apple build products under its own `build/dd`.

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
