---
description: Read when you ask why an app or a computer may stay signed out, or before you turn on or remove the relay's account check (RELAY_NEEDS_ACCOUNT).
status: building
updated: 2026-12-28
---
# Optional sign-in

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [How it's built](#how-its-built)
- [Compatibility and rollout](#compatibility-and-rollout)

## Goal

Someone can use Codync without an account: the apps may stay signed out and a computer may stay out of any account, connected over Wi-Fi, Tailscale or another direct route. The Codync relay serves only a computer and a phone of the same account. This reverses part of [require sign-in](../archive/require-sign-in.md). Reached when the relay check is on for every cloud and its switch is gone.

| Phone | Computer in no account | In the phone's account | In another account |
| --- | --- | --- | --- |
| Signed out | Direct only | Refused | Refused |
| Signed in | Direct only, until the computer joins | Direct and relay | Refused |

## Decided

- 2026-11-06: **The Codync relay needs an account on both ends**: the computer in an account and the phone signed in to that same account. A computer in no account is direct only, whoever the phone is. Why: not recorded.
- 2026-11-06: **A signed-out phone may pair only with a computer in no account.** Why: if a computer in an account took it, leaving out the certificate would get around the same-account check.
- 2026-11-06: **A signed-in phone scanning a computer in no account is asked once**: "Add this computer to your account? Without it, this phone can connect only over Wi-Fi or Tailscale." Why: being in no account is a choice, not a problem.
- 2026-11-06: **A computer in no account may have phones of different accounts**, and confirms each one. Why: not recorded.
- 2026-11-06: **TURN stays relay only.** Why: `hostScreenIce` already requires an account, and a direct session contacts no STUN or TURN provider ([remote screen](../features/remote-screen.md)).
- 2026-11-06: **Public webhooks need a computer in an account.** Why: they come through the relay.
- 2026-11-06: **A computer that joins an account removes its signed-out phones and other accounts' phones.** A dialog warns first and names them; Add to account waits for the names, and a computer that can't say gets a general warning. They pair again, signed in to that account. Why: a computer in an account takes phones of that account only.
- 2026-11-06: **The screen follows the Connection choice**: Auto goes direct, then TURN; Cloudflare first the other way round; Wi-Fi or Tailscale only never asks. A computer in no account shows no choice. Why: not recorded.

Taken as defaults on 2026-11-07, from recommendations already given:

- 2026-11-07: Desktop sign-in and SSH install ask the same question instead of joining on their own. Why: not recorded.
- 2026-11-07: Push stays open to signed-out phones. Why: `relay/` has no account concept; the phone opens to the unreachable state when it can't connect.
- 2026-11-07: Direct means anything off Codync's infrastructure: LAN, Tailscale, `CODYNC_EXTERNAL_URL`, the user's own tunnel, a private relay. Why: not recorded.
- 2026-11-07: Signing out returns to the welcome screen. The account's computers and chats stay locked, and the signed-out space is separate and starts empty. Why: not recorded.
- 2026-11-07: LAN discovery ships in the first version, and advertises only while the computer is in no account. Why: a phone of such a computer has no other way to find a changed address, and a computer in an account never needs a multicast permission.
- 2026-11-07: A message that can't leave a phone with no relay waits there and goes when the computer is back, with the same nonce, also if the computer has joined an account since. Why: not recorded.
- 2026-11-07: The change is additive and `minApp` stays. Why: `hello.joinAccount` stays, always `false`, so older apps never call `joinAccount`, which takes a certificate now ([compatibility](#compatibility-and-rollout)).

## Parts

| Part | State | Pull request |
|---|---|---|
| Signed-out apps, computers in no account, the questions, LAN discovery, in the host and every client | built | `6e53b0e69e`, released with #362 (2.41.0) |
| The relay and public webhooks check the account (`RELAY_NEEDS_ACCOUNT`), on for dev | built | `6e53b0e69e` |
| Count the computers without an owner that still use the relay on the main cloud, and tell those users how to join | open | |
| The check on for the main cloud | open | |
| The switch removed, the check always on | open | |

## Open decisions

None.

## Not doing

- An account for push, or for anything that stays off Codync's relay: neither needs one.
- A choice to stay out of an account while pairing over the relay: the phone would have no route afterwards.

## How it's built

On its own page: [sign-in and pairing](../architecture/connections/sign-in-and-pairing.md). The rules behind it: [connections and accounts](../architecture/connections.md).

## Compatibility and rollout

Older apps on a computer in no account lose the relay and have no **Add to account** row ([compatibility](../reference/compatibility.md)). A signed-out phone against an older host gets `UnsupportedVersion` and shows "update the computer". Older signed-in apps always send a claim; on `PhoneOnly` the host ignores it, and those apps already handle pairing without one.

Left to do, in order:

1. Count the computers with no owner that still use the relay (D1 and the Durable Objects), and tell those users how to join; `phone_connected.route` counts how many people depend on the relay. Hosts before 2.41.0 still hold a socket with no owner. The message also names public webhooks: a host from 2.41.0 in no account holds no socket, so until step 2 the cloud accepts a delivery to an old public URL with `202` and nothing picks it up; it expires after 72 hours.
2. Set `RELAY_NEEDS_ACCOUNT = "1"` in main's `[vars]` (`cloud/wrangler.toml`). It waits for both stores to have the apps from 2.41.0; the merge into `main` deploys it ([releasing cloud changes](../guides/environments-and-deployment.md#releasing-cloud-changes)).
3. Later, remove the switch.
