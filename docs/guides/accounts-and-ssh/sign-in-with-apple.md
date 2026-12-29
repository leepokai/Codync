---
description: Read before you change Apple sign-in, onboarding or skipping it on the phone, or when Apple sign-in fails in one environment.
---

# Sign in with Apple

## Contents

- [Desktop Sign in with Apple](#desktop-sign-in-with-apple)
- [iOS Sign in with Apple](#ios-sign-in-with-apple)

## Desktop Sign in with Apple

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

## iOS Sign in with Apple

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

Signing in is optional on the phone and the desktop app ([without an account](../../architecture/connections/sign-in-and-pairing.md#without-an-account)).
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
([Codync Cloud](../../features/codync-cloud.md)). A computer that joins the account meanwhile brings up the first page the next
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
