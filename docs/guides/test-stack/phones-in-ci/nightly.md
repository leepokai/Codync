---
description: Read when a nightly CI run fails while the same tests pass on dev, or before you add or change a scheduled workflow.
---
# The nightly runs

GitHub starts a schedule only from the default branch, `main`, and runs `main`'s copy of the workflow: the last release's steps, on `dev`'s code once it checks out `dev`. On 2026-12-23 that broke two nightlies while `dev` was fine: Android's emulators never started, because `dev`'s script had come to need a name `main`'s steps don't pass, and Xcode refused to build the Kit, because `main`'s steps don't trust a build plugin `dev` had added.

So each of the phones' nightlies is a small file, the same on both branches, that calls `dev`'s workflow with `ref: dev`:

| Nightly (19:00 UTC) | Calls |
|---|---|
| `android-e2e-nightly.yml` | `android-e2e.yml@dev` |
| `ios-e2e-nightly.yml` | `ios-e2e.yml@dev` |
| `kit-nightly.yml` | `kit.yml@dev` |

They start at the same minute as the desktop's ([why](../macos.md#keeping-the-five-runners-busy)); GitHub really starts a schedule three to five hours late, whatever minute it names, and one named for the same time at most about 20 minutes after another.

It grants every permission the called jobs ask for, or GitHub refuses the run at startup.

**A limit**: the desktop's nightly ([desktop e2e in CI](../desktop-in-ci.md), 19:00 UTC) still runs `main`'s steps on `dev`'s code, so a script or build that needs a changed step on `dev` fails at night until a release brings that step to `main`.

**Unverified** until the first release that has it: `kit-nightly.yml` has never run. It has the shape of `ios-e2e-nightly.yml`. Until that release brings it and `android-e2e-nightly.yml` to `main`, the schedules in `main`'s own `kit.yml` and `android-e2e.yml` still start each night, and fail on `dev`'s code.
