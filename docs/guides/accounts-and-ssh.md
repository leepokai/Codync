---
description: Read before you change sign-in, account switching, pairing links or phone access, or when one of them fails.
---

# Accounts, device approval and SSH

The iOS app uses the official ClerkKit SDK (1.8.2). The desktop app talks to Clerk's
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

A file read error reports `secret_not_kept` with `read_failed`. An absent file is normal.
When restoring a saved account session, the desktop app reports `desktop_auth_issue` with
`restore_rejected` for HTTP 401, 403 or 404, or `restore_inactive` when Clerk returns no active user.
Other failures retry every 30 seconds and report each category once per restore attempt
(`restore_network`, `restore_service` or `restore_other`). Before opening the browser, the installed
Mac app also reports `callback_not_default` if it isn't the default for the account link.
Only the category is sent. None of these reports establishes that the session expired.

Limits: a device key made in a run where it couldn't be kept (no OS encryption, or the key held back) is lost at
the restart, and the cloud keeps that device entry with nobody holding its key; nothing revokes those entries, so a
Linux computer without a secret service adds one each run it signs a cloud request. Linux installs without a secret
service that an older version left signed in lose that session once (the copy in the clear is deleted as
`unreadable`).

## Contents

- [Outside pairing links](#outside-pairing-links)
- [Recovering phone access](#recovering-phone-access)
- [Configuration](#configuration)
- [Flow](#flow)
- [Verification](#verification)
- [iOS account switching](#ios-account-switching)
- [Desktop: computers, approvals and SSH](#desktop-computers-approvals-and-ssh)
- [Verification boundaries](#verification-boundaries)

## Outside pairing links

A `codync://pair` link (`codync-dev://pair` for Codync Dev) opened from outside the app (a page, a message, the
camera app) asks **Pair with {name}?** on iPhone and Android before it pairs (`askToPair`, `answerPairingLink`). The
question shows the link's first three direct hosts, then its relay, and cuts a long name to 40 characters. **Cancel**
sends the computer nothing. One question at a time: a second link opened while it is up is ignored. A code scanned,
pasted or typed in the app pairs without it. The desktop app and the terminal UI open no pairing links.

Limits, Android only:

- The question waits for the account to load. Another link opened in that time (a notification, a bot link) takes its
  place, and the question never shows (`linkJob`).
- **Pair** tapped while another pairing still runs closes the question and pairs nothing (`pair` returns early).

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

Clerk's `oauth_apple` in the system browser. [The Services ID, both environments and what was verified](accounts-and-ssh/sign-in-with-apple.md#desktop-sign-in-with-apple).

### iOS Sign in with Apple

Apple's native sheet, then onboarding, which can be skipped. [The setup in Clerk and Apple, and the pages after it](accounts-and-ssh/sign-in-with-apple.md#ios-sign-in-with-apple).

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

The desktop app attaches this computer's host over loopback and its SSH computers through the system's OpenSSH. [The settings of each, when one counts as offline, and installing the host over SSH](accounts-and-ssh/desktop-and-ssh.md).

## Verification boundaries

Build with normal simulator signing for Clerk Keychain access. Test Google consent, cancellation, restoration, two-account switching, per-account cache isolation and sign-out on real test accounts. Build success cannot verify Clerk Dashboard state.

For SSH, verify first-contact fingerprints and changed-key rejection. With ProxyJump/ProxyCommand, establish trust in a terminal first. The app checks that the local forwarding listener belongs to its SSH process. The desktop app is not a phone-to-SSH gateway.

Use [Cloudflare testing](cloudflare-testing.md) for remote account approval and relay acceptance.
