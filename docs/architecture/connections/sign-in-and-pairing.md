---
description: Read before you change the welcome screen, signing out, how a phone proves its account, short pairing codes, or what a computer in no account does.
---
# Sign-in and pairing, how they are built

What the code does behind the [rules of who may reach a computer](../connections.md#rules). The bytes on the wire are in [remote relay §4.1](../../reference/remote-relay.md#41-qr-配對同一個帳號2360-起); setting up Clerk, and what a user meets, is in [accounts and SSH](../../guides/accounts-and-ssh.md).

- [The welcome screen](#the-welcome-screen)
- [Without an account](#without-an-account)
- [Signing out, starting over, deleting the account](#signing-out-starting-over-deleting-the-account)
- [The proof of a phone's account](#the-proof-of-a-phones-account)
- [What the computer does with a phone](#what-the-computer-does-with-a-phone)
- [Short pairing codes](#short-pairing-codes)
- [A computer in no account](#a-computer-in-no-account)

## The welcome screen

An app with Clerk configured shows it whenever nobody is signed in and the user hasn't chosen **Continue without an account** (iPhone `RootView`, Android `CodyncApp`, desktop `showsWelcome`). Signing in ends that choice, and so does **Start over** on the phones. A build without Clerk has no sign-in and stays in the signed-out space.

Fresh sign-in waits for Clerk to restore the saved session, so an update never looks like a signed-out install. When the restore fails (offline, a Clerk outage):

| App | What happens |
| --- | --- |
| iPhone | Clerk not loaded 10 seconds after launch: the welcome offers to try again (`AccountSession.retryRestore`). By itself Clerk tries again only when the app comes back to the foreground |
| Android | The welcome says so and offers to try again at once (`Clerk.reinitialize`, `NativeAccounts.retry`) |
| Desktop | A saved session counts until Clerk turns it down (401, 403 or 404). Until then the app asks again every 30 seconds and doesn't show the welcome (`AccountService.restore`) |

## Without an account

The phone uses the `local` context, a space with its own key, computers and drafts. Pairing there sends no certificate and leaves the relay out of the link (`Pairing.withoutRelay`), so only a computer in no account takes it, over a direct route. A short code needs an account.

**Signing in moves that space into the account** (`adopt`: iOS `SharedStore.Context`, Android `LocalStore`), before the account's stores and keys load:

| The account on this phone | What moves |
| --- | --- |
| New: no key and no computers | Everything, the device and push keys too, so computers see the same device and nothing is paired again |
| Has its own key or computers | The computer list merges (the account's entry wins), with the chats and unsent messages of the computers it gains. Those have to be scanned again, and the app says so |

A move of the keys that fails is treated as the second case. The signed-out space is erased afterwards; a chat cache the iPhone couldn't rename stays on disk, though nothing loads it again. Analytics: `signed_out_pairings_moved`.

## Signing out, starting over, deleting the account

What each keeps is in [accounts on a phone](../connections.md#accounts-on-a-phone). The order matters:

1. **Clerk goes first.** When it fails, nothing else has changed.
2. The cloud call that follows uses a session token taken before (`pinningToken`), which outlives the session.
3. **Signing out**: the phone stops registering for push, then the computers it is connected to drop its push tickets (`unregisterDevice`) and the account marks it signed out (`POST /v1/devices/sign-out`). In the other order a late ticket would count as one sent on signing back in.
4. **Start over** and **Delete account**: `forgetDevice` removes the caller's own device row on each connected computer. For Start over the cloud also revokes the device; for Delete account Clerk's `user.deleted` webhook does that. Then the data goes.

Each call has a few seconds, and leaving never waits on a computer or a cloud that can't be reached. On the desktop, signing out revokes the app's own cloud device and deletes its key: the cloud refuses a revoked key, so the next sign-in makes a new one.

## The proof of a phone's account

- The cloud signs a **device certificate** (`POST /v1/devices/certificate`, `cloud/src/certificate.ts`, secret `DEVICE_CERT_KEY`): this device key belongs to this account, for 7 days.
- The host checks it with a public key compiled in per environment (`host/src/remote/certificate.rs`; `CODYNC_DEVICE_CERT_KEY` for a self-hosted cloud). That is a signature check and needs no network, so it works with the cloud off, on a private relay and offline.
- A certificate that is missing is a signed-out phone. One that doesn't check out is refused, never taken for a missing one.
- The phone keeps its certificate in memory and gets a new one when less than a day is left. Offline, one that is still valid will do.

## What the computer does with a phone

`host/src/remote/channel/pairing.rs`, in this order:

1. **A live code**, checked but not spent. Before it, nothing about the computer's account reaches the phone.
2. **The phone's account.** Over the Codync relay a phone without one is refused.
3. **The computer's account**, kept on the computer (`owner.rs`, kv `account_owner`) and so known offline. With the Codync cloud off or a private relay the computer is in no account. Another account than the phone's: refused, with the address masked.
4. **The question**, only in no account (`pairing_requests.rs`): the desktop app, the terminal UI, `codync-host pair` or `codync-host access approve <code>` answers within 90 seconds, inside the 2 minutes the relay keeps a pairing socket; the phone waits 150. Both sides show the same 6 digits. A phone that leaves takes the question off the screens, and no answer is a no.

   | Answer | What follows |
   | --- | --- |
   | `Join` | The computer signs the claim the phone brought, and the phone completes it, so the host holds no session |
   | `PhoneOnly` | The phone comes in, the computer stays out of an account. Not offered over the relay, which the phone couldn't use afterwards |
   | `Decline` | The phone is refused |

5. **The code is spent and the phone saved** in one step in which the account can't change (`owner::while_unchanged`), so a change of account never misses a phone saved for the old one. A phone turned away leaves the code to the right one.

**Joining later**: a signed-in phone that is paired with a computer in no account shows **Add to account** (`hello.canJoinAccount`), and the computer asks again (`owner::join_from_phone`). The desktop app asks once for each computer (`JoinAccountPrompt`), an SSH computer it just installed included.

**A change of account** (`owner::remember`) drops every device of another account, and in an account every phone without one. The question and the desktop's dialog name them first (`removed_by_joining`). Joining a first account keeps the phones paired before 2.36.0, whose account was never recorded.

## Short pairing codes

`codync-host pair` and the terminal UI ask for a code beside the QR code (`pairing {shortCode: true}`). The host registers its pairing link with the cloud (`remote/short_code.rs`, `cloud/src/routes/pairing-codes.ts`), which answers with something like `QRTX-4821`: one use, 10 minutes, at most 5 alive per computer. With the cloud off, on a private relay or when the cloud doesn't answer in 5 seconds there is only the QR code.

A signed-in phone trades the code for the link. Tries are limited per account and per IP (`PAIRING_CODE_LIMITER`), and a miss counts twice. A cloud that handed out another computer's link would show in the 6 digits, which then differ.

## A computer in no account

- **It holds no socket on the Codync relay**, except while a pairing code is alive and for 5 minutes after it signed a claim (`owner::wants_relay`). Without one it asks the cloud for its state every 5 minutes.
- **Phones find a changed address on the local network** (`remote/discovery.rs`, `_codync._tcp` over mDNS; `LocalDiscovery` on the phones). It advertises only addresses of that network, no Tailscale ones, and nothing at all once the computer is in an account: the relay carries the address then, and multicast needs a permission on some systems. A phone trusts nothing it finds: the handshake checks the pinned key.
- **A message that can't leave** waits on the phone and goes when the computer is back, also when that has joined an account since.
- **Public webhooks need an account**: without one a routine has only its local address (`routine_webhook`, `needsAccount`).
- **The screen goes direct.** TURN is asked for only where the computer is in an account, in the order of the Connection choice (`ScreenRoute`).
- **Push works**, since the push Worker knows no accounts.

**The cloud's side**: `mayUseRelay` (`cloud/src/routes/relay.ts`) lets a device onto a computer's relay only when both are in one account and the device isn't signed out or revoked, and a pairing socket only for a registered device. It and the check on webhooks are behind `RELAY_NEEDS_ACCOUNT`, which is set [per environment](../../guides/environments-and-deployment.md#releasing-cloud-changes).
