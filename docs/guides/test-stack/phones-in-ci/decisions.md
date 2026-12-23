---
description: Read to know why Android runs on every pull request and the iPhone only on releases and at night.
---
# Decisions about the phones' runs

- **2026-12-11: the full Maestro suite runs at night, in CI** (replaces 2026-11-03's "no full suite for now"). It costs no one's machine there, and a phone regression outside a change's tags shows up within a day. `after-code-change` still runs only `smoke` and the changed areas locally.
- **2026-12-11: minimal e2e follows the computer's OS; the iPhone's macOS CI runs on release pull requests only** (replaces walking both phones locally on every change, and the iPhone Kit tests on every PR that touched `apps/ios`). A Mac walks the iPhone and the macOS app, Linux and Windows the Android emulator and their own app ([minimal e2e](../e2e-checks.md#minimal-e2e-by-the-computers-os)); Android runs whole in CI on every PR, and the iPhone's suite, reconnect and Kit tests on the release PR into `main`, which `pr-gate.py` holds until they pass. It freed the one shared Android emulator on the Mac, which every worktree queued for (since 2026-12-12 each worktree has its own, [worktree sandboxes](../../dev-app.md#worktree-sandboxes)), and the account's five macOS runners; the cost is that an iPhone regression from a change developed off a Mac shows only on the release PR.
- **2026-12-11: every Android e2e test runs on each pull request, in CI** (extends the entry above): the whole Maestro suite and the instrumented suite on every PR and push to `dev` that touches the phones, their flows or the host, so a phone regression holds its own PR instead of showing the next night. Linux runners cost nothing on a public repository, and with the app and host built once a run takes about 45 minutes from push to green (first green run, 2026-12-11: build 4 min, host 3, instrumented suite 14, Maestro shards 13 to 24).

The iPhone's unit tests: [accepted](../macos.md#accepted-the-iphones-unit-tests-dont-hold-a-pull-request-into-dev).
