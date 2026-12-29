---
description: Read when you ask how same-account pairing, one-click SSH install and short pairing codes were planned and built, or which release steps they took.
---
# Require sign-in, phases 2 and 3

Part of [require sign-in](../require-sign-in.md), as it was built in 2.36.0. What holds now is on [sign-in and pairing](../../architecture/connections/sign-in-and-pairing.md): [optional sign-in](../../plans/optional-sign-in.md) changed parts of it.

## Contents

- [Phase 2: same-account pairing](#phase-2-same-account-pairing)
- [Phase 3: VPS convenience](#phase-3-vps-convenience)
- [Release steps](#release-steps)

## Phase 2: same-account pairing

**Account proof**
- The cloud signs a device certificate with its own Ed25519 key, the `DEVICE_CERT_KEY` secret (a JWK): `POST /v1/devices/certificate` (Clerk session plus `Codync-Sig` from a registered, unrevoked device key) returns `{certificate: {payload, sig}}`. The payload is `{v: 1, deviceKey, userId, email, exp}`, valid 7 days; `sig` signs `"codync/device-cert/v1\n" + payload` (`cloud/src/certificate.ts`).
- Hosts compile in the public half for their environment (`host/src/environment.rs` `device_cert_key`; `CODYNC_DEVICE_CERT_KEY` overrides it for a self-hosted cloud). Checking a certificate is a signature check with no network, so it works from the first run, with the cloud off or on a private relay. There is no `/v1/keys` route.
- The private keys live in the git-ignored `.env.development` / `.env.production` (`CODYNC_DEVICE_CERT_KEY`).

**`pair` takes the certificate** (`host/src/remote/channel/pairing.rs`). The code is checked first without spending it, so nothing about the computer's account reaches a phone without a live code; then the certificate and the account. The code is spent only once the phone may come in (after the computer's answer), so a phone that can't come in doesn't use it up, and the relay keeps the offer, and the phone's socket, while the computer asks. The account the computer belongs to is kept on the computer (`remote/owner.rs`, kv `account_owner`) and compared offline; with the cloud off or a private relay the computer is in no account, as its status says. The phone's account is checked against it, the code spent and the phone saved while the account can't change (`owner::while_unchanged`, which `owner::remember` waits for), so a change of account never misses a phone saved for the old one.

| The computer | Result |
| --- | --- |
| No certificate (an app older than 2.36.0) | `reject` `unsupportedVersion`: "Update Codync to connect to this computer." |
| Certificate not valid for this device key | 403 "Couldn't confirm your Codync account. Sign in again, then scan a new code." |
| In the phone's account | The phone is let in at once |
| In another account | 403 "This computer is in k•••@example.com's account. Move it to your account in Codync on that computer, or sign in with that account." |
| In no account | The computer asks for up to 90 seconds, inside the relay's 2-minute pairing socket (`remote/pairing_requests.rs`: the loopback-only `pairingRequests` event and method, `decidePairing`): the desktop app and the terminal UI show a dialog, `codync-host pair` asks `y/N` in a terminal, and `codync-host access approve <code>` answers anywhere. A phone that leaves takes the question off the screens. Both screens show the same 6-digit code, `sha256("codync/pair-check/v1" ‖ deviceKey ‖ hostSignKey)` (`crypto::pair_check_code`, vector `pairCheck`). Declined or unanswered: 403 "The computer didn't let this phone in." Let in, the account is checked again: a computer that joined another account while it asked gives the "In another account" 403 and leaves the code unspent. Otherwise the computer signs the claim the phone made (`POST /v1/claims`) and the phone completes it (`POST /v1/claims/{id}/complete`), so joining needs no new cloud route. With the cloud off or a private relay there is no claim; the phone is let in and the computer stays out of any account. A later connection on the Codync cloud finishes a join that didn't happen here ([connections](../../architecture/connections.md#pairing-a-phone)) |

**Each device records its account** (`devices.account`, schema 7). When the host changes the account it belongs to (joining one, moving, or leaving with **Remove from account**), devices of any other account are dropped. Joining a first account keeps the phones paired before devices recorded their account, so updating doesn't cost anyone a phone. The desktop's move and remove dialogs say: "Every device of {email}'s account loses access." Networks stay as they are: a computer handed to someone else is taken out of a network by the network's creator or an admin, like its SSH key is taken off the manager.

**Phones** fetch a certificate before pairing (kept in memory per account; a new one when less than a day is left; registering the device again on 403; an unexpired one is used offline), make a claim, send both, wait up to 150 seconds, and show "If the computer asks, check it shows 123 456." while they wait. Without a certificate: "Connect to the internet to pair, so Codync can confirm your account."

**Compatibility:** apps older than this release can't send a certificate, so `minApp` is 2.36.0 and [the release gate](../../reference/compatibility.md) holds the release until both stores have the apps.

## Phase 3: VPS convenience

- **One-click install over SSH** (`apps/desktop/src/main/ssh*.ts`): on `notInstalled` the card shows **Install**, which runs `install.sh --host-only` into `~/.local/bin` and `codync-host install` over the existing SSH connection (SSH state `installing`). Linger is checked and enabled without sudo where the system allows it (Ubuntu 24.04 does); otherwise the card shows `sudo loginctl enable-linger "$USER"` to copy. Codync Dev keeps showing the command, since there is no released dev host to install.
- **Joining the account after install:** once the installed computer connects, the app's **Add to account** runs on its own, when the app is signed in and the computer is in no account and not on a private relay.
- **Headless hints:** `codync-host cloud` says how a computer out of an account joins one; the terminal UI's and the desktop app's pair screens say a signed-in phone that scans asks to bring the computer into its account (there is no account screen in the terminal UI). All read the host's `cloudStatus.canJoinAccount` (in no account, the Codync cloud on). `codync-host pair --json`, or without a terminal, says how to answer the computer's question.
- **Short pairing codes:** `codync-host pair` and the terminal UI's pair sheet ask the host for a code (`pairing {shortCode: true}`); the host registers its link with the cloud (`POST /v1/host/pairing-codes`, migration `0005`), and shows a code like `QRTX-4821`, valid 10 minutes, single use. The phones' paste field takes it and trades it for the link (`GET /v1/pairing-codes/{code}`, signed-in, limited to 10 tries a minute per account and per IP by `PAIRING_CODE_LIMITER`, a miss counting twice). The computer's own check code catches a cloud that hands out another link. `codync-host pair` waits until its code is spent (`pairingCodeOpen`, loopback only).

## Release steps

Phase 2 and 3 need these once per cloud, before the hosts that ask for them ship (the cloud is deployed by hand):

1. `DEVICE_CERT_KEY`: `grep '^CODYNC_DEVICE_CERT_KEY=' .env.development | cut -d= -f2- | npx wrangler secret put DEVICE_CERT_KEY --env dev` from `cloud/` (and the same from `.env.production` without `--env` for main).
2. The pairing codes table and the signed-out mark (migrations `0005`, `0006`): `npx wrangler d1 migrations apply codync-dev --env dev --remote` (main: `codync`).
3. `npm run deploy:dev`, then `npm run deploy:main` from the release PR's gated head right before the merge into `main` (`release-pr` does it: [releasing cloud changes](../../guides/environments-and-deployment.md#releasing-cloud-changes)).
