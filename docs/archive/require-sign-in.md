---
description: Read when you ask why every phone-to-computer link lives in one account, why the QR code stayed, or why a server never signs in.
status: built
updated: 2026-12-28
---
# Require sign-in

**Now:** [connections and accounts](../architecture/connections.md), and [sign-in and pairing](../architecture/connections/sign-in-and-pairing.md) for how the code does it.

## Goal

Every app is signed in, every phone-to-computer link lives in one account, and the QR code stays as the in-person way to pair. So a computer knows whose phone it lets in, and a server joins an account without anyone signing in on it. Reached when a phone of another account is refused and a computer in no account joins on the first scan.

[Optional sign-in](../plans/optional-sign-in.md) has since made signing in optional; where the two differ, that one holds.

## Decided

- 2026-11-02: **People sign in; computers join an account.** iPhone, Android and the desktop app require sign-in; the host, the terminal UI and the CLI never sign in. Why: a host keeps no account credentials, so a compromised server gives up its own bots, never the account. The risks weighed: [phase 1](require-sign-in/phase-1.md#risks). The apps' half was replaced on 2026-11-06 by [optional sign-in](../plans/optional-sign-in.md).
- 2026-11-02: **The QR code stays.** Why: it is the in-person way to pair and the only path where the cloud never sees a key, and in the 60 days before 363 people paired by QR and 234 through the account. Codex does the same: it requires sign-in, and the phone still scans a QR code, with both devices in the same account.
- 2026-11-02: **One account per link**: a phone may use a computer only when both are in the same account. Why: not recorded. Replaced for a computer in no account by [optional sign-in](../plans/optional-sign-in.md).
- 2026-11-02: **Headless computers never sign in.** One in no account joins the account of the first signed-in phone that scans it, after the computer confirms; there is no `codync-host login`. Why: joining on a scan is how such a computer "signs in". Since 2026-11-06 the computer may also let the phone in without joining.
- 2026-11-02: **A managed computer keeps all its own settings**; "managed computers don't manage others" is a guideline, not enforced. Why: a lock can't hold against the CLI, and nothing records "I am managed" ([connections](../architecture/connections.md#not-doing)).
- 2026-11-02: **The desktop app may be signed in to another account than its computer's.** It asks once whether to move the computer; after that one small line in the main window says so. Why: the app runs on a computer with its own host, so the two can differ.
- 2026-11-02: **When a host changes the account it belongs to, every device of the old account is dropped**, those paired by QR included. Explain it in those words: the host changed its account, not the app or the phone. Why: one account per link. Networks are untouched: membership is between hosts, granted by invite, and has its own removal and rules.
- 2026-11-02: **Builds without Clerk** (no publishable key: source builds, third parties) keep the signed-out space, then only for pairings moved over from older versions. Why: they have no sign-in, and pairing needed a cloud that issues device certificates. Since 2.41.0 they pair like any signed-out phone.
- 2026-11-02: **Signing out keeps the phone's key** and only stops its alerts; Start over and Delete account hand the key back. Why: handing it back at every sign-out cost each computer a new scan or a 6-digit check ([accounts on a phone](../architecture/connections.md#accounts-on-a-phone)). This replaced the hand-back built earlier the same day, before any release.
- 2026-11-02: **All three phases ship in one release**, 2.36.0, which raises `minApp`. Why: no release had gone out between them, and apps older than it can't send a certificate.

## Parts

| Part | State | Pull request |
|---|---|---|
| [Phase 1](require-sign-in/phase-1.md): sign-in in every app, signed-out pairings move into the account, sign-out, delete account in the apps, the desktop's notice for another account | built | `99c773c792` (2.35.0 on `dev`), released with #293 |
| [Phase 2](require-sign-in/phases-2-and-3.md#phase-2-same-account-pairing): the phone proves its account, a computer in none joins on the first scan, other accounts are refused, a change of account drops the old one's devices | built | `f2a77e3970`, released with #293 (2.36.0) |
| [Phase 3](require-sign-in/phases-2-and-3.md#phase-3-vps-convenience): one-click host install over SSH, joining the account, hints for headless computers, short pairing codes | built | `20bdcfa204`, released with #293 (2.36.0) |

## Open decisions

None.

## Not doing

Named as "later" and not taken up since; [connections](../architecture/connections.md#not-built) lists them as not built:

- Honoring the 15-minute lease when the relay drops: account devices are refused until the cloud state syncs again.
- Renaming `local`, `owner` and the desktop's "{name} can use".
- Desktop apps as devices (the encrypted channel on the desktop), so one computer can use another's bots. A bot works on another computer through [remote computers](../features/remote-computers.md) instead.
