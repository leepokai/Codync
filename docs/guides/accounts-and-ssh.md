# Accounts, device approval and SSH

The iOS app uses the official ClerkKit SDK (1.8.1). The desktop app talks to Clerk's
Frontend API directly, the way ClerkKit does on native apps (`apps/desktop/src/main/account.ts`):
a device token kept sealed with Electron `safeStorage`, OAuth in the system browser.
The device token and the cloud device key (`cloud.ts`) are only kept sealed (`sealed-file.ts`, the async
`safeStorage` API): on a computer without OS encryption (no Keychain, DPAPI or Linux secret service) nothing is
written and a copy left in the clear is deleted, so the app signs in again after a restart, reported as
`secret_not_kept` (kind, `no_encryption` or `unreadable`). On Linux, a copy sealed with Chromium's shared `v10`
fallback key (what it uses without a secret service, though Electron reports encryption as available) counts as no
encryption: nothing is written and such a copy is deleted. When the OS holds its key back for one run (a Keychain
prompt denied, a locked keyring), the sealed copy stays for the next run, and a secret that can't be sealed lasts
only that run (`no_encryption`); that case is recognised by Electron's error text ("temporarily unavailable"),
since Electron exposes no flag for it. A worktree sandbox seals with a mock Keychain on macOS; on Linux
(`password-store=basic`, the shared key) it keeps nothing and signs in with its test ticket on every start.

Limits: a device key made in a run where it couldn't be kept (no OS encryption, or the key held back) is lost at
the restart, and the cloud keeps that device entry with nobody holding its key; nothing revokes those entries, so a
Linux computer without a secret service adds one each run it signs a cloud request. Linux installs without a secret
service that an older version left signed in lose that session once (the copy in the clear is deleted as
`unreadable`).

## Recovering phone access

On iOS and Android, an unreachable paired account computer shows **Ask for access**
next to its connection error. A pending request reopens its code. If this phone
already has account approval, **Request new approval** explicitly replaces only
this phone's grants, then starts the normal matching-code approval flow. Opening
the sheet alone does not revoke anything. The computer must be online to answer;
requesting access cannot repair an offline host. Existing pairing data and local
addresses and color/route preferences survive renewal, and a saved pairing never counts as
approval of a new request.

Phone device lists do not offer **Remove** for computers in the signed-in account,
including older identities. Independently paired computers can still be removed
locally, and **Revoke this phone's access** remains available for account grants.
Android keeps the current pairing while another computer is being approved, then
switches its local connection only after approval; both account records remain.
Desktop account management remains the place to remove an account computer.
This is a phone recovery flow: the desktop manages the host/account and the TUI
connects to its local host; neither has this phone access-request screen.

## Configuration

The iOS app uses `apps/ios/App/AccountSession.swift`. Public keys and cloud URLs come from `apps/shared/Config/<env>.plist`, copied into the bundle as `AccountConfig.plist` by `project.yml`; `iOS Dev` (`DevDebug` / `DevRelease`) selects dev and `iOS` (`Debug` / `Release`) selects main. The desktop app reads the same plist through `node apps/desktop/tools/account-config.mjs <env>` (run by `npm run dev` and `npm run dist:*:<env>`), which writes `resources/account-config.json` (`CODYNC_CLERK_PUBLISHABLE_KEY` / `CODYNC_CLOUD_URL` override it). See [environments](environments-and-deployment.md).

Confirm Apple, Google and GitHub sign-in, Native API and the native app registrations in the intended Clerk instance. The desktop app uses `com.pokai.Codync`, iOS uses `com.pokai.Codync.ios`, with their matching `://callback` URLs. Dashboard configuration and actual OAuth consent must be verified independently of the checked-in plist. Do not bundle Clerk secret keys.

### GitHub sign-in

**Continue with GitHub** sits under Google on every sign-in surface (welcome, the phones' account sheet, custom icon dialog; desktop Settings → General → Account). It is Clerk's built-in GitHub connection, run like Google: `oauth_github` through the system browser on the desktop, `clerk.auth.signInWithOAuth(provider: .github)` on iOS, `OAuthProvider.GITHUB` on Android. GitHub gives Clerk the account's verified email, so nothing in `cloud/` changes. The development instance can use Clerk's shared credentials; production needs a GitHub OAuth App (GitHub → Settings → Developer settings → OAuth Apps) whose callback URL is the one Clerk shows under SSO connections → GitHub → Use custom credentials, with its Client ID and secret pasted there. Enable it in production before a release with the button ships.

### Desktop Sign in with Apple

The welcome screen (`apps/desktop/src/renderer/views/AccountWelcomeView.tsx`) offers
**Continue with Apple**, **Continue with Google** and **Continue with GitHub**; **Settings → General → Account**
has Sign out.

On the desktop, `AccountService.signIn('apple')` starts Clerk's `oauth_apple` sign-in
and opens its redirect in the system browser, which returns to
`com.pokai.Codync://callback` (`apps/desktop/src/main/auth.ts`). This uses Clerk's
Apple Services ID and needs no native Sign in with Apple entitlement. iOS continues
using Clerk's native Apple authorization.

The production Services ID `com.pokai.Codync.signin` is associated with primary
App ID `com.pokai.Codync.ios` in Apple Developer. Keep that association: Apple's
web and native authorization must represent the same identity rather than being
joined by email. The desktop app's `com.pokai.Codync://callback` must also remain allowed
in Clerk. See [Apple's web configuration guide](https://developer.apple.com/help/account/capabilities/configure-sign-in-with-apple-for-the-web/)
and [Clerk's Apple OAuth guide](https://clerk.com/docs/guides/configure/auth-strategies/social-connections/apple).

The development instance uses the same custom credentials (Services ID, team
`7FUM8A8H72`, key `8S76D7ADWU`) since 2026-10-03, with
`sunny-mollusk-8651.clerk.accounts.dev` and its `/v1/oauth_callback` added to the
Services ID. Clerk's shared Apple credentials belong to Clerk's team, so with them
the computer's web sign-in and the iPhone's native sign-in got different Apple user IDs
and became two Clerk users; don't switch development back to shared credentials.

To check cross-device discovery, sign in with the same Apple Account on both
devices of one environment (Dev ↔ Dev, production ↔ production) and verify that
Clerk has one user ID. Then verify that the computer joins the account and the phone
requests access with the existing approval flow. Hide My Email does not change the
device approval requirement.

The desktop app's Apple sign-in and production cross-device identity matching
still need to be checked on a release build.

### iOS Sign in with Apple

The welcome, pairing and account screens offer **Continue with Apple** alongside
Google and GitHub, with matching headline typography and button sizing. Apple's native
authorization is presented by Clerk. Adding another account lets the user choose
any provider. `AccountSession.signIn(provider: .apple)` calls
`clerk.auth.signInWithApple()`; Clerk owns Apple's credential exchange, new-user
transfer, session activation and persistence. Cancellation is silent and
incomplete sign-in/sign-up results remain explicit errors.

Enable Apple for sign-up and sign-in in both Clerk environments, and register
`7FUM8A8H72.com.pokai.Codync.ios` under Native applications. Enable the App ID's
`APPLE_ID_AUTH` capability as a primary App ID and retain
`com.apple.developer.applesignin: [Default]` in `iOS.entitlements`. Regenerate
provisioning profiles after adding this entitlement. Native setup is described
in [Clerk's Apple sign-in guide](https://clerk.com/docs/ios/guides/configure/auth-strategies/sign-in-with-apple).

On 2026-09-30, Apple sign-up/sign-in was enabled in Codync's development and
production Clerk instances. Production's connection required custom credentials:
Services ID `com.pokai.Codync.signin`, primary App ID `com.pokai.Codync.ios`,
domain `clerk.codync.dev` and return URL
`https://clerk.codync.dev/v1/oauth_callback`. The Sign in with Apple key is stored
privately outside the repository and supplied only to Clerk. Never add its P8
contents to app resources, logs or documentation.

Apple Private Email Relay also has the production Clerk sender domain
`clkmail.codync.dev` and sender
`bounces+115655512@clkmail.codync.dev` registered as email sources. Registration
does not replace an actual delivery test to an Apple relay address.

Account storage and computer approval still use the Clerk user ID, regardless of
login provider. Apple **Hide My Email** can create a different Clerk user from an
existing Google account; do not merge users by unverified email or assume both
providers reach the same computers. Test new-user registration with Hide My Email,
returning-user login, cancellation, restoration, account switching and sign-out
on a real device before release. Build success and enabled dashboard settings do
not prove that an Apple authorization completed successfully.

Signing in is optional on the phone and the desktop app ([optional sign-in](../plans/optional-sign-in.md)).
A signed-in phone proves its account with a device certificate from the cloud (or a self-hosted cloud, with
`CODYNC_DEVICE_CERT_KEY` on the host). A signed-out phone, and any phone in a build without Clerk, pairs without one,
only with a computer in no account and only directly. A computer in an account lets in phones of that account only
(phase 2, below). First-run setup on the phones waits for the account's answer, then starts
from it. With computers in the account, the first page lists them (**Ask for access**: nothing
is requested until the tap, since the user may be here to set up another computer) next to
**Pair a new computer**, which leads to the install page. With none, or only older copies, setup
goes straight to the install page. That page has a button that copies the website's link,
to open on the computer. Signed in, while Codync Cloud is open to the account, both pages also offer
**Start a cloud computer** (first run only, not the pairing sheet from Computers): once one is created, a wait page
(`CloudStartView`) replaces the setup pages, preparing → connecting → the tabs once it's reached; it fails → its
message. While connecting, the page asks the account again every 5 s (`reachCloudComputer`), so a lookup or an access
request the network lost doesn't leave it waiting: a cloud computer the account lists as asked while the phone holds no
request for it is asked again, and such a request fails without a dialog. **Back** in any stage returns to the pages
and stops waiting for that one, **Skip** finishes setup. A cloud
computer of the account still preparing, made on another device too, also leads there
([Codync Cloud](../plans/codync-cloud.md)). A computer that joins the account meanwhile brings up the first page the next
time the app is opened, unless the user already chose to pair or moved on to scanning. Only
reaching a computer or **Skip** finishes setup. The first page and the scan step always offer
**Skip**. Skipping finishes onboarding and opens the main
tabs; this choice survives relaunches and account changes. The empty Bots screen
offers **Computers** to pair later. Skipping while adding a computer from settings
only closes that pairing sheet. It does not grant access to a computer or change
the account approval flow. **Start over** resets the onboarding choice.

The desktop app's menu bar **Settings → Reset all data…**, or **Reset everything** under Reset on the Computers page (both asked twice in the window), is
the computer's start over: it removes this computer from the account, revokes every
paired device, signs out, uninstalls the host, removes the Codync Screen helper (macOS), deletes its data folder and the app's
settings, and relaunches into the welcome screen. The host comes back with a new
identity, so phones see the old computer as **No access** (if they were connected),
and phones and the desktop app see it as an older copy once the new one is reachable
(offline, named like a computer they use or see online, and last seen before that one
joined the account) and offer to remove it; pair again or ask for access to reach the new one.

On the computer, open Codync in the menu bar and choose **Pair phone…**, then scan the
code on the phone (or paste its `codync://pair` link, or type the short code
`codync-host pair` prints). The phone sends a device certificate from the cloud with
`pair`, and the host checks it offline: a computer in an account lets in phones of that
Clerk user only and turns others away with the owner's masked email (*k•••@gmail.com*);
a computer in no account asks first (desktop dialog, terminal UI, `codync-host pair`,
or `codync-host access approve <code>`), both showing the same 6-digit code, then joins
the phone's account. Apple Hide My Email and Google are different Clerk users, so a phone
on Hide My Email doesn't pair with a computer whose desktop app uses Google: that
refusal is correct, not a regression. Account discovery likewise requires the same
Clerk user ID on both devices.

On 2026-09-30, the production dashboard confirmed a successful Apple registration
with a private relay address. The subsequent native `/v1/devices` and
`/v1/computers` requests failed with 401 because the Cloudflare Worker's `CLERK_SECRET_KEY`
contained the dashboard's abbreviated value. The complete key was verified
against production JWKS and stored in the Cloudflare Worker. Relaunching the Release build
on the physical iPhone restored the Apple session, and both endpoints returned
200 without warnings. The cloud API regression tests
cover native device registration and computer listing with both an absent email
claim and an Apple relay address.

## Flow

On iPhone, `apps/ios/App/AccountSession.swift` configures Clerk once. Continue with Google calls `clerk.auth.signInWithOAuth(provider: .google)`
directly, without the Clerk Account Portal intermediary. Google authorization
uses the SDK's system browser authentication session. Clerk handles new-user
transfer, callback validation, session restoration and Keychain storage.
Incomplete sign-in/sign-up results are reported explicitly; additional MFA or
required profile fields need a separate continuation UI if enabled later. Browser cancellation is silent;
network failures leave the user where they signed in with a retryable
error. Log out calls Clerk's sign-out API. The desktop app follows the same
flow over the Frontend API (`apps/desktop/src/main/account.ts`).

The account's avatar (the phones' account button, the bottom of the desktop's rail) and its email (the account sheet, the desktop's Settings › General) show when
available. `AccountSession.sessionToken()` (desktop: `AccountService.sessionToken()`, used by `cloud.ts`)
hands the session JWT to the Codync cloud client. A Clerk session never authorizes a computer by itself: each
computer approves each device after comparing a 6-digit code
([remote relay protocol](../reference/remote-relay.md) §4.2). Conversations are not uploaded.

## Verification

- Build the iOS scheme after `xcodegen generate --spec apps/project.yml`, and run the
  desktop app with `npm run dev` in `apps/desktop/`.
- Open Settings from the avatar at the bottom of the desktop's rail, and the account sheet on the phones.
- Sign in with Apple, Google and GitHub test users, verify the avatar/email, restart the app and
  verify session restoration, then log out and verify the anonymous state.
- Cancel the browser flow and verify no error; retry with networking unavailable
  and verify that the application stays usable.

Dashboard creation and the end-to-end Apple/Google/GitHub flows require the user's browser
consent; compilation alone does not verify those steps.

References:
- https://clerk.com/docs/ios/getting-started/quickstart
- https://github.com/clerk/clerk-ios

## iOS account switching

The iOS app now uses the same ClerkKit dependency and shared AccountSession.
Its top-left button opens Accounts. Settings, the tab to the right of Workflows,
holds the phone's own settings, including Show status. Manage computers opens Computer management,
which holds each computer's settings. The iOS native application must be registered in the same Clerk
instance with bundle ID `com.pokai.Codync.ios` and its own callback
`com.pokai.Codync.ios://callback`. The iOS public configuration is in
`apps/shared/Config/<env>.plist`. The repository configuration does not prove
that the corresponding Clerk Dashboard registration has been completed.

Both Clerk instances stay single-session: why, and what has to change before
multi-session is turned on, is in
[accounts on a phone](../architecture/connections.md#accounts-on-a-phone).
The UI reads `authConfig.singleSessionMode`: with multi-session enabled,
it lists active SDK sessions and switches with `auth.setActive(sessionId:)`; with
single-session enabled, it asks the user to sign out before using another account.
Signing out passes the current session ID, rather than signing out all accounts.

Computers, device keys and caches are partitioned by the Clerk user ID on this
iPhone (`SharedStore.Context`). Computers paired with a code while signed out
(before sign-in was required) move into the first account used on the phone:
with the device and push keys when that account's context is new on the phone,
otherwise as computers to pair again. Each account context gets its own
`AccountStore`, retired when changing accounts; once Clerk has signed out,
signing out keeps the account's device key, computers and caches and only stops
its alerts (`unregisterDevice` on reachable computers, `POST /v1/devices/sign-out`
on a token taken before). **Start over** and **Delete account** (which deletes the
Clerk user first) hand the key back (`forgetDevice`, the cloud revokes the device)
and erase the data.
Signed in, the Computers screen also lists the account's computers from the cloud;
asking one for access shows the 6-digit code to compare on the computer.

Verify with two real Google accounts: add both, switch, cancel OAuth, restart,
check each account's pairings, sign out just one, and verify the other remains.
A simulator build verifies compilation, not the Dashboard settings or OAuth flow.

## Desktop: computers, approvals and SSH

The desktop app attaches this computer's host and its SSH computers over loopback; they
follow into whichever account is active. The account's Codync Cloud computer is attached over the relay's
encrypted channel, while the window is in use ([desktop app](../architecture/desktop-app.md)). The account's other
computers are not reached directly, so their "Ask for access" rows show status only. An older copy of a computer the app uses shows
*Older copy · last seen …*. Every offline row has *Remove from account* (`DELETE /v1/computers/{id}`,
confirmed first), except the Codync Cloud computer, which is deleted in its own section (the cloud refuses to take
it out of the account), so a computer that was reset or given away can be cleaned up even when its
name changed. Offline may only mean asleep, so the dialog says what removal does: account-approved
devices lose access, and the computer's own app doesn't add it back by itself. The phones have no
such action: removing a computer from the account takes the desktop app (or `codync-host cloud --leave`
on that computer), and phones manage only their own access (pair or forget, revoke, ask). See [desktop app](../architecture/desktop-app.md).

**Computers & devices** (Settings) shows, for this computer and each SSH computer:
*Reach from anywhere* (`setCloud`, on/off; the host's build decides which cloud; when the host's
`cloudStatus` says `joinsAccountOnEnable`, read from what it saved since the status names no owner or
relay with the cloud off, turning it on first asks: *Add to account* turns it on too, *Use your own
relay* turns it on and keeps this identity from being asked about (`keptOutOfAccount`) until the address is saved; older hosts just turn on),
*Relay address* and, for a private relay, a write-only *Relay token* (`setCloudUrl`; the
host's `cloudStatus` says `relay: "private"` and `tokenSet`, and there the account rows are hidden
and nothing asks about an account), *Add to account* (claim: `POST /v1/claims` → loopback `claimSign` → complete) and
*Remove from account* (`unclaim`), a pairing QR, and, for this computer only, the computers it can use (its SSH computers, each with its own settings) and the devices that can use it, with revoke.
Signed in, the app asks once per host identity whether to add this computer to the account
(`JoinAccountPrompt`, `lib/join-offer.ts`); an identity that was already in the account and was
removed (here or from a phone) isn't asked about again, only added through *Add to account*. Signed in with a different account than the one this
computer is in, the app asks once to move it (`mayOfferMove`): *Move here* leaves the old account
(`unclaim`, which revokes that account's grants) and claims it for this one; *Keep it there* is
remembered for this account (`keptOutOfAccount`). Out of an account, by any path, the host turns
cloud assistants off and the 6-digit check back on (`cloud::pull`). Signing out never removes
the computer from its account. The section below, *Other computers in your account*,
lists only the account's other computers. A device asking for access raises the menu bar dot
and opens the approval sheet with the 6-digit code; Approve stays disabled until the device
revealed its code.

SSH computers use the system OpenSSH (`apps/desktop/src/main/ssh.ts`): `ssh -G` to
resolve the target, `ssh-keygen -F` against `~/.ssh/known_hosts` and
`~/.codync/ssh_known_hosts`, a fingerprint confirmation on first contact (no proxy; the key comes
from `ssh-keyscan`, on Windows from `ssh` itself, since its `ssh-keyscan` can't negotiate with current servers),
`codync-host info --json` for the identity and loopback token, then
`ssh -N -L 127.0.0.1:<free port>:127.0.0.1:<remote port>` with keepalive and backoff.
A changed host key or a different computer ID blocks the connection. Sign-in is key or
ssh-agent only (`BatchMode`: nothing prompts for a password or passphrase); a refused key
stops with a message instead of retrying. The remote command searches Homebrew,
`~/.local/bin` and the Mac app bundle for `codync-host` too, since `sh -l` doesn't read
`~/.zprofile`.

A computer that doesn't answer is offline, never "not installed". ssh's `ConnectTimeout` covers only the TCP
connect, so a computer that sleeps or drops off the network mid sign-in hangs ssh until `run` kills it (30 s, status
-1): that, ssh's own 255 and an empty host-key scan retry with backoff (1 s doubling to 30 s, jittered; the user's
*Connect*, or *Reconnect* on the computer's heading, starts over at once). Only a session that ran and found no host (exit 127, or 0 with no identity) means
*not installed* (`readInfo` in `main/ssh-parse.ts`), and only for a computer that never connected: one whose
`computerId` is remembered keeps retrying (`hostMissing`: "codync-host on {name} isn't answering", which names
`codync-host install` for a host that was really removed), since a host mid-update or a computer still waking looks
the same. While its tunnel reconnects (connecting or retrying), a remembered computer stays in the window's list with
its bots, as **Offline** (`sshComputers` in `shared/ssh-startup.ts`; its store reads an `AwayTransport` and restarts
its stream when the tunnel is back); Disconnect, Remove or a stop that needs the user (failed, confirm host key) takes
it out, back to a pending row with its reason (`sshPending`). A second profile of the same computer never replaces
the one whose tunnel is up. `ssh_connect_problem`
(`unreachable`, `host_missing`, `not_installed`) is sent once per change of reason.

At launch the app removes tunnels a crashed or force-quit copy left behind.
Unix uses `pkill` with this app's exact data directory and `ssh_known_hosts` path,
so development sandboxes stay separate. Windows inspects native OpenSSH
processes and terminates only tunnels whose executable and quoted known-hosts
path match this app. It uses Windows' OpenSSH Client feature and the device's
existing SSH config and agent.

Every connection that signs in (the probe, the identity command, the install steps and the tunnel) puts the
post-quantum key exchanges the local ssh has ahead of the host's `ssh -G`-resolved `KexAlgorithms` (`^` and only
those when nothing was resolved): `mlkem768x25519-sha256` (OpenSSH 9.9+), then `sntrup761x25519-sha512@openssh.com`
(8.5+). `ssh -Q kex` says which it has, asked once per run of the app and again when it didn't answer (`signInKex` in
`ssh-process.ts`); a name it doesn't list is left out, since ssh refuses to start with one it doesn't know. The client's
order decides the key exchange, and not every ssh puts these first by itself: macOS' `/etc/ssh/crypto.conf` starts with
classical `ecdh-sha2-nistp256`, and OpenSSH 8.9 (Ubuntu 22.04) with classical `curve25519-sha256`. Carrying the
host's resolved list behind them keeps any legacy algorithm the user's `~/.ssh/config` enabled for an older server, and
a server without either gets the next exchange both sides have. An ssh with neither, as Windows' built-in one, keeps
its own order. `ssh_kex_gap` reports a sign-in that named none.

The remote shell decides the command lines. Before asking for the identity, the app sends one probe,
`echo %OS% $env:OS`, that `cmd.exe`, PowerShell and a POSIX shell all accept and answer differently
(`remoteShell` in `main/ssh-command.ts`), and keeps the answer per profile (`main/ssh-shells.ts`) until the
profile is edited or the identity command fails, so a changed default shell is probed again.
A Mac or Linux computer gets `sh -lc 'codync-host info …'`. A Windows computer (OpenSSH Server: `cmd.exe`
by default, PowerShell when the admin changed it) gets the same `codync-host info --json --port N` with
`%LOCALAPPDATA%\Programs\codync-desktop\resources` appended to its PATH, because the desktop app's
installer puts `codync-host.exe` there but not on PATH; a missing host exits 127 there too. The tunnel runs no
remote command, so it is the same `-L` forward everywhere. Codync has no installer to run over SSH on
Windows (the host ships inside the desktop app), so its card says to install the Codync app there and open
it once, instead of *Install*.

A computer without the host shows *Install* on its card (production app only; there is no
released development host): two SSH commands from `main/ssh-command.ts`, the released
host into `~/.local/bin` (`packaging/install.sh --host-only`), then `codync-host install`
on the profile's port. On Linux that step also turns on linger without sudo when it can;
when it can't, the card shows the one `sudo loginctl enable-linger "$USER"` command. Once
the installed computer connects, the app asks whether to add it to the account when it is signed in
and the computer is in no account and not on a private relay (`CloudModel.joinAfterInstall`).

*Over SSH* also offers the `Host` entries of `~/.ssh/config` and the files it `Include`s
(`main/ssh-config.ts`, parser in `shared/ssh-config.ts`): named hosts only, not patterns, `Match`
blocks or git hosting aliases (user `git`), minus the ones already added. The app reads the file
only after the user chose *Allow* in that section; the answer (`sshConfigAccess` in the main
process prefs) is asked once, and after *Not now* a header button turns it on. Add opens the
editor with the alias as Host, so ssh still resolves user, port and keys from the config.

## Verification boundaries

Build with normal simulator signing for Clerk Keychain access. Test Google consent, cancellation, restoration, two-account switching, per-account cache isolation and sign-out on real test accounts. Build success cannot verify Clerk Dashboard state.

For SSH, verify first-contact fingerprints and changed-key rejection. With ProxyJump/ProxyCommand, establish trust in a terminal first. The app checks that the local forwarding listener belongs to its SSH process. The desktop app is not a phone-to-SSH gateway.

Use [Cloudflare testing](cloudflare-testing.md) for remote account approval and relay acceptance.
