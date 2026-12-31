---
description: Read when you ask how the first phase of required sign-in was planned and built, the sign-in gate, signing out, moving pairings, deleting an account.
---
# Require sign-in, phase 1

Part of [require sign-in](../require-sign-in.md), as it was built in 2.35.0. What holds now is on [sign-in and pairing](../../architecture/connections/sign-in-and-pairing.md): [optional sign-in](../../plans/optional-sign-in.md) changed parts of it.

## Contents

- [1. Delete the account in the apps](#1-delete-the-account-in-the-apps)
- [2. Sign-out stops the alerts and keeps the key (iPhone, Android)](#2-sign-out-stops-the-alerts-and-keeps-the-key-iphone-android)
- [3. Sign-in gate](#3-sign-in-gate)
- [4. Move signed-out pairings into the account](#4-move-signed-out-pairings-into-the-account)
- [5. Desktop: computer in another account](#5-desktop-computer-in-another-account)
- [6. Docs and release](#6-docs-and-release)
- [Tests and end-to-end](#tests-and-end-to-end)
- [Risks](#risks)

## 1. Delete the account in the apps

App Store 5.1.1(v) and Google Play require in-app deletion for any app that creates accounts. No client has it today.

- **Where:** the account sheet on iPhone (`AccountSwitcherView.swift`) and Android (`AccountSwitcherView.kt`), under **Sign out**; the desktop's Settings › General, beside **Sign out** (`SettingsView.tsx`).
- **Confirmation dialog**, title "Delete your Codync account?", message: "Your account, its list of computers and every device's access through it are deleted. Your computers keep their bots and chats. This can't be undone." Actions: **Delete account** (destructive), **Cancel**.
- **Steps:**
  1. Delete the user in Clerk first. When that fails ("Couldn't delete your account. Check your connection and try again."), nothing else changes:
     - iOS: `clerk.user.delete()` (ClerkKit `User.delete()`).
     - Android: `User.delete()` from `com.clerk.api.user`.
     - Desktop: FAPI `DELETE /v1/me`, through `apps/desktop/src/main/account.ts`.
  2. Hand the key back to the computers this phone reaches, as Start over does (section 2). The account's stores stay open until then, even though Clerk has already ended the session (`AppStore.leaving` on iOS). The cloud side needs no call: the webhook revokes every device.
  3. Erase this account's local data.
- **Cloud: no change.** Clerk's `user.deleted` webhook already revokes every grant, cancels pending requests, removes the account's computers from it and deletes their icons (`cloud/src/routes/webhooks.ts`).
- **Clerk setting:** "users can delete themselves" (`user_settings.actions.delete_self`) is on in the development instance. Check it is on in production before the release.
- **Google Play** also wants a web address for deletion requests: add `codync.dev/delete-account`, listing the in-app steps and a contact address.

## 2. Sign-out stops the alerts and keeps the key (iPhone, Android)

Built in 2.35.0 as handing the key back; changed before release (2026-11-02) to keep it, so signing back in needs no scan or check ([accounts on a phone](../../architecture/connections.md#accounts-on-a-phone)). In `AppStore.signOut()` (iOS) and `AccountStore.signOut()` (Android):

1. **Clerk:** sign out first. When that fails nothing below runs. The cloud call below needs a session token, so one is taken before (`CloudClient.pinningToken()`); it stays valid until it expires. The account's stores stay open until the steps below finish (`AppStore.leaving` on iOS, `transitions` on Android).
2. **Computers this phone can reach:** `unregisterDevice` drops its push tickets (Android: closing each computer's store does it, `AppStore.retire`). The device stays.
3. **Cloud:** `POST /v1/devices/sign-out` (Clerk + `Codync-Sig`) marks the device signed out and tells the account's computers to pull their state, whose `signedOutDevices` lists it with how long ago it signed out (relative, so the computer's clock needn't match the cloud's): each drops the push tickets registered up to then (a ticket sent after signing back in can arrive before `POST /v1/devices` clears the mark). The phone stops registering push before this call (iOS `PushRegistrar.deactivate()`, Android `PushDelivery.retire`), so no ticket from the phone that is signing out comes later. `POST /v1/devices`, which the phone sends with every refresh of the account's computers (opening the account, coming back to the foreground), clears the mark, so a failed one is retried. `CloudClient.signOutThisDevice()` and its Android twin.
4. Switch context. The account's key, computers and drafts stay on the phone.

The two calls are best effort, with a short timeout each. Signing out never fails because a computer or the cloud is unreachable.

**Start over** and **Delete account** still hand the key back: `forgetDevice` on the computers the phone reaches (it removes the caller's device row and push tickets; hosts older than it answer "unknown method", then `unregisterDevice`), the cloud revokes the device (`DELETE /v1/devices/{id}`, `CloudClient.revokeThisDevice()`; for Delete account, Clerk's webhook), and the data goes. Start over erases every account on the phone, those signed out here included (iOS `SharedStore.eraseAll()`, Android `LocalStore.eraseAll`).

**Host (`host/src/api/remote.rs`):** `forgetDevice` is for a device caller only. It removes `caller.device_key()` from devices and push tickets. It sends no event: a desktop showing the device list sees the change the next time the list loads. It is additive, so `minApp` doesn't change.

## 3. Sign-in gate

| Clerk | State | Shown |
| --- | --- | --- |
| Configured | Restoring (`isReady == false`) | The launch splash. The last active context stays loaded, as `AppStore.init` already does, so an offline launch keeps working |
| Configured | Ready, signed out | The sign-in screen |
| Configured | Restore failed (offline launch, Clerk outage) | With no last account context: the sign-in screen with its buttons disabled, "Couldn't restore sign-in" and a Try again button (Android: `AccountStore.retryAccounts` → `Clerk.reinitialize`, sooner than Clerk's own retry, which backs off to a minute; iPhone, where Clerk retries only on returning to the foreground: `AccountSession.retryRestore`, shown once Clerk isn't loaded 10 seconds after launch). The desktop instead stays "restoring" and retries every 30 seconds |
| Configured | Signed in | Today's flow: pairing when there's no computer, else the tabs |
| Not configured | — | Today's flow, signed-out context |

**iPhone (`RootView.swift`, `WelcomeView.swift`)**
- `WelcomeView` keeps the crew, the chat glimpse and **Watch the demo**.
- With Clerk configured, **Get started** is replaced by `SignInButtons` (Apple, Google, GitHub) as the primary actions.
- The pairing screen's **Skip** stays: a signed-in user may look around before pairing.
- When the signed-out context has computers, one more line appears: "Sign in to keep using your {n} computers. They move into your account; you won't need to scan again."
- `RootView`'s condition becomes "configured and ready and signed out" instead of `!onboardingCompleted && !welcomed`. Signing out of the last account lands back on this screen.
- `AccountSession.signIn` without Clerk is unreachable once the buttons are hidden. Its message "You can continue using local pairing" goes.

**Android (`WelcomeView.kt`, the root in `CodyncApp.kt`)**
- The same screen and the same rules.
- `NativeAccounts.configured` stands in for `isConfigured`.

**Desktop (`ChatWindow.tsx`, `AccountWelcomeView.tsx`)**
- With Clerk configured, **Continue on this Mac** (the button and the skip link) goes, and the welcome shows only **Continue with Apple** / **Continue with Google** / **Continue with GitHub**.
- `onboarded` alone no longer opens the chat window. The welcome shows whenever the app is configured, ready and signed out, so signing out returns to it.
- The host keeps running while signed out, and so do the tray and menu bar.
- Signing out also revokes the desktop app's own cloud device (`DELETE /v1/devices/{id}`, best effort, on a token taken before Clerk signs out) once Clerk has signed out, then its key file goes: the cloud refuses a revoked key, so the next sign-in makes a new one.
- A saved session stays "restoring" (retried every 30 seconds) until Clerk turns it down (401, 403 or 404) or answers, so a launch offline, behind a captive portal or during a Clerk outage isn't stopped at the welcome.
- Builds without Clerk keep **Continue on this Mac**.

## 4. Move signed-out pairings into the account

Runs on iPhone and Android when an account becomes active and the signed-out context holds computers or a device key. It runs before that account's stores and identity load: `AppStore.switchAccount` and `AppStore.init` on iOS, `loadContext` on Android.

| This phone's account context | What happens |
| --- | --- |
| **New** (no device key, no computers) | Everything moves: the device and push keys, the computers, order, drafts, shortcut lead, widget snapshot. Hosts see the same key, so nothing is paired again and push keeps working |
| **Already used** (has its own key) | The computer lists merge (the account's entry wins for the same id). Computers paired only with the signed-out key are refused by their hosts; they show the existing "pair again" state (`isStale`) |

After either case the signed-out context is erased (on iOS except a mirror cache that couldn't be renamed, below), and when computers moved an analytics event `signed_out_pairings_moved {computers, keys: moved|rescan}` is sent (in [analytics events](../../reference/analytics-events.md) and both apps).

**iOS**
- `SharedStore.Context.adopt(from:)` in the Kit:
  - Moves the Keychain items `com.pokai.Codync.device-key` / `push-key` from account `local` to the context id.
  - Moves the `UserDefaults` names in `Context.names` to their `account.<id>.` keys.
  - Drops `ActivityIconCache`, which rebuilds. When the keys move, the signed-out mirror caches are renamed into the account's, since they hold the messages not yet sent; otherwise they go. A cache whose rename fails stays on disk under the signed-out name rather than be deleted, though nothing loads it again (Start over removes it).
  - The Kit's test bundle has no Keychain entitlement, so its tests keep keys in memory (`Keychain.memory`, debug builds only).
- Unit tests in `CodyncKitTests` cover both cases.

**Android**
- `LocalStore.adopt(from)`:
  - The identity is sealed with a per-scope Keystore alias and AAD, so the seeds are decrypted with the old key and sealed again under the new scope.
  - Every other file in the folder is copied. Drafts and queued messages name their attachments by full path, so after the copy they're pointed at the new folder's `outgoing/` (`AttachmentFiles.moved`, `DraftBook.relocate`, `MirrorDatabase.relocate`).
  - In the merge case only `computers.json` merges. A key or file that fails to copy makes it the merge case.
- Unit tests cover both cases.

## 5. Desktop: computer in another account

- **Logic:** a pure function next to `mayOfferMove` in `lib/join-offer.ts`, `accountMismatch(host, userId, keptOut, seen)`. It returns one of three values:
  - `other {email}`;
  - `none {reason: cloudOff | privateRelay | keptOut}`;
  - `null` when the accounts match.
  Tested in `join-offer.test.ts`.
- **A notice** on the window's rail above the account avatar (`NavRail.tsx`): an amber icon with the text as its tooltip, which takes no space when there's no mismatch.
  - `other`: "This computer is in {email}'s account", with the full address as Settings and the move dialog show it. Clicking it reopens the move choice (`MoveComputerPrompt`), even after *Keep it there*.
  - `none`: "This computer isn't in an account: its cloud is off" / "…: it uses a private relay", or "This computer isn't in your account" (taken out). Clicking it opens the Computers page.
- **The move dialog** stays as it is in this phase. Its "QR-paired devices keep access" text changes in phase 2.

## 6. Docs and release

- **User manual**
  - `getting-started.mdx:73` and `remote-access.mdx:31`: drop "No account is needed".
  - `linux-servers.mdx`, "Pair your phone": the phone must be signed in.
  - Add account deletion to the account page.
- **Privacy policy** (`web/app/privacy/page.tsx:40`): "Codync works without an account" no longer holds. The maintainer reviews the new wording.
- **Repo docs**
  - `connections.md`: the work table.
  - `remote-relay.md` §3: the phone's contexts.
  - `analytics.md`: the new event.
- **WhatsNew** (iOS and Android, zh-Hant and en-US): sign-in is now required; your computers come with you; deleting your account.
- **App Review notes**: reviewers sign in with Sign in with Apple. The account features are remote access requests, computers across phones, cloud assistants and screen relay (answers 5.1.1(v): why sign-in is needed). The existing pairing demo video stays.
- **Version:** minor bump (2.35.0 from 2.34.2) in every place [versioning](../../../AGENTS.md) lists. The host changes too, because of `forgetDevice`.

## Tests and end-to-end

**Unit tests:** the Kit (`adopt`, both cases), Android (`LocalStore.adopt`), desktop (gate and `accountMismatch`), host (`forgetDevice` removes only the caller).

**End-to-end** on the iOS Simulator, the Android emulator and the desktop `npm run dev` sandbox, with the dev Clerk test accounts (`npm run phone-account`):

| Check | Expected |
| --- | --- |
| Fresh install | The welcome shows only sign-in. Signing in leads to pairing, and a QR pair works |
| Upgrade | With the previous build signed out, pair by QR. Install this build: the gate counts the computer. Sign in: the computer is there and connects without scanning, and push still arrives |
| Merge case | Unit tests only: with sign-in required, a phone can't pair signed out any more, so this only happens to someone who was signed in on an older build and had also paired signed out (the older builds can't take the test sign-in ticket) |
| Sign out | The computer keeps the phone but has no push ticket for it; the cloud's host state lists it in `signedOutDevices`. Sign back in: it connects without a scan and registers push again |
| Delete account | The test user is gone in Clerk, and the computers leave the account (`--prune` cleans up) |
| Desktop | Signed out shows the welcome with no skip. Sign out returns to it. Signed in to a second test account, the footer notice shows and reopens the move choice |

## Risks

- **Signed-out regulars may leave.** That is 84 iOS and 9 Android users active on 3 or more days in 30 days. Watch the gate's sign-in rate (`sign_in_started` → `signed_in` from the gate screen) for two weeks after the release.
- **A Clerk outage** stops new installs at the gate. Existing sessions load from the Keychain and keep working.
- **App Review** may question requiring sign-in when QR alone works. The review note above answers it.
