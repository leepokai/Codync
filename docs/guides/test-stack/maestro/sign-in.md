---
description: Read when a flow needs a phone signed in or out, a cleared app or unfinished setup.
---
# Sign-in and first run in flows

A flow past the welcome screen (`agent-logos.yaml`) needs the phone signed in with `npm run phone-account` and keeps the app's state. `welcome.yaml` (`smoke`) clears it. That signs the Android app out, but the iPhone's sign-in stays in the simulator's Keychain (iOS keeps an app's Keychain across the reinstall a clear is), so `tools/maestro-run.mjs` empties the simulator's Keychain (`xcrun simctl keychain <device> reset`) before the flows that clear the app; a bare `maestro test` of them on a signed-in simulator needs that first.

`sign-in-cancel.yaml` (`sign-in`) clears it the same way and needs the phone online, since it opens Google's page and leaves it. `signed-out-pairing.yaml` needs a sandbox in no account and the phone signed out, and asks the host for a fresh pairing link itself (`signed-out-pairing.js`, `HOST_PORT` and `HOST_TOKEN`) right before typing it, so every try has a fresh one (a link's code lasts ten minutes).

Run a flow past the welcome screen in a Maestro run of its own, after the sign-in. Signed in isn't past first-run setup: `agent-logos.yaml` skips the choice page when it's there.

The `computer-choice` flows need setup unfinished (fresh app data) and each finishes or changes it, so each gets its own run with its own start: `computer-choice` and `computer-choice-skip` with a computer in the account (`npm run dev -- --cloud`, or the sandbox's own local cloud on a branch that changes `cloud/`), `computer-choice-empty` without one.
