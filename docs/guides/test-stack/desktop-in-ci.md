---
description: Read when Desktop e2e fails on a pull request, or to know when it runs and on which OS.
---
# Desktop e2e in CI

`.github/workflows/desktop-e2e.yml` runs the whole suite (`npm run e2e`) on macOS runners (the System Events specs included, never skipped there), or on Linux under Xvfb for a pull request into `dev` ([macOS only on release pull requests](macos.md)); a Linux run has no System Events, so those specs skip there. Beside it, Windows runs the suite too ([Windows in CI](desktop-in-ci/windows.md)). Each OS is one call of `desktop-e2e-platform.yml`, so its checks are named after the calling job (`desktop / Desktop Linux · 1 of 2`, `windows / Desktop Windows · 1 of 3`).

It runs:

- on pull requests that change `apps/desktop/`, `host/` or the workflow: [after-code-change](../after-code-change.md) runs only a change's own specs locally, so a UI or host change that breaks another one shows on its own PR. Into `dev` it runs on the pull request's [final run](../pr-loops.md#the-outer-loop-final-gate), once its reviews are settled, not on each push of its review rounds. A pull request into `dev` runs it on an `ubuntu-24.04` runner under Xvfb, and a release pull request into `main` on macOS (the macOS minutes are free on this public repository; the price there is about 20 minutes of wall time and three macOS runners: the host build, then the two shards).
- nightly on `dev` (19:00 UTC) and by hand (`gh workflow run desktop-e2e.yml`), on macOS and Windows: it catches what pull requests that skip it (the phones, Cloudflare Workers) or two merges together broke. GitHub runs schedules and manual runs from the default branch, so both start once the workflow has reached `main`; the scheduled run checks out `dev`, with `main`'s steps ([a limit](phones-in-ci/nightly.md)).

It works the way a worktree does: a `host` job builds the host the commit has once (`tools/ci-desktop-host.sh`, which runs `tools/native-host.mjs dev` on macOS and Windows and `cargo build` on Linux, on the dependency cache `rust-cache.yml` saves on `dev`) and hands it to two `e2e` shards (`--shard=1/2`, `2/2`: the spec files split between them), which run on the OS the host job ran on and are named after it (`Desktop Linux · 1 of 2`, `Desktop macOS · 2 of 2` on the checks page), and each shard starts its own headless `npm run dev -- --sandbox --cdp` on that host (`CODYNC_HOST_BIN`; the checkout is a main checkout, so `--sandbox`; the specs that need a real agent skip themselves, and so do `cloud-key.spec.ts` and `cloud-import.spec.ts`, which would send test keys to the real cloud providers).

| When you | Read |
|---|---|
| Read a shard's summary or artifacts, or its sign-in fails | [A shard](desktop-in-ci/shards.md) |
| See a spec fail on Windows, or ask why Windows ran | [Windows](desktop-in-ci/windows.md) |
| See the `own-host` job fail | [The app's own host](desktop-in-ci/own-host.md) |
| Want to rerun a red job | [Reruns](reruns.md) |
