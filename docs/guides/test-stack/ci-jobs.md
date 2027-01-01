---
description: Read when *Prove*, *burn-in* or a nightly run fails, a red check looks like a download's fault or `dev`'s own, you ask why a macOS job didn't run, or before you change a schedule.
---

# CI jobs: on a pull request, and at night

## Contents

- [The Prove check](#the-prove-check)
- [Burn-in](#burn-in)
- [Burn-in: limits, result and cost](#burn-in-limits-result-and-cost)
- [Downloads and reruns](#downloads-and-reruns)
- [macOS only on release pull requests](#macos-only-on-release-pull-requests)
- [Keeping the five macOS runners busy](#keeping-the-five-macos-runners-busy)
- [Phone shards that end together](#phone-shards-that-end-together)
- [The nightly runs](#the-nightly-runs)

## The Prove check

A test written after its fix can pass without it and prove nothing, ours and our agents' too. A pull request into
`dev` whose title is `fix:` (or `fix(scope):`, `fix!:`) therefore runs `.github/workflows/prove.yml` →
`tools/pr-prove.mjs` on GitHub's runners (`pull_request`, read-only token, no secrets, so forks too):

1. the changed tests run on the merge commit and must pass;
2. every other changed file goes back to the base's copy (files the PR adds are deleted; a Rust file's test module at
   its end stays), and they run again: at least one must fail.

The job's summary and log hold both runs' pass and fail lines and failure messages. The check can't tell why a test
failed, so the reviewer reads them: a failure that isn't the bug proves nothing. A bug in how an agent behaves usually
has no unit test that reaches it: its proof is an `agent-upstream` run dispatched on the branch, with a scenario for
the bug ([real agents](real-agents.md)), linked in the pull request.

| Result | When | Check |
| --- | --- | --- |
| Proven | A test fails without the fix | passes, and so does `Prove / proven` |
| Nothing to prove | Only tests and docs changed | passes |
| Not proven | The tests pass without the fix too | fails, whatever the description says |
| Cannot be proven | Only compile or load errors without the fix, or no test it can run (none that the runner's OS compiles) | fails, unless the description has a line `Prove: N/A: <why>` |

It runs Rust tests in `host/`, the desktop app's `node --test`, the tests of `cloud/`, `relay/`, `private-relay/` and
`discord/`, Android unit tests (not those that draw the [screens' pictures](../ui-screenshots.md)) and `tools/*-test.{mjs,py}`;
never iOS, Playwright or Maestro (no macOS runner, no app).
Other titles run nothing, so a reviewer treats a bug fix under another type as a finding. An edited title, base or
`Prove: N/A` line runs it again. Any other edit of the description runs nothing: a run in progress goes on, and the last
run's answer stays. **A limit**: the workflow looks for the text `Prove: N/A` before and after the edit, not at what
changed. So while the description holds it (such a line, or the template's comment left in), every edit runs it again.

The workflow runs the base branch's copy of the script, but GitHub takes the workflow file from the pull request, and
the PR's tests run in the same job. So a PR that edits `.github/workflows/`, the script or the helpers it runs is never counted
as proven (`PROVE_PATHS` in `tools/pr-gate.py`), and the check is a guard against tests that prove nothing, not against
a hostile author: that is the [security check](../security-check.md)'s job. `pr-gate.py` waits for the check on a `fix:`
PR, and `--require-proven` (the [review shortcut](../issue-pr-review/outside-pull-requests.md#merging-a-pull-request-itself)) accepts only a proven one.
`node tools/pr-prove-test.mjs` tests the script.

**A fix inside a pull request that isn't titled `fix:`** is one the check never sees: from 2026-12-16 to 12-23 at least 6 of 81 `feat`, `refactor` and `perf` pull requests carried a fix of a bug already on `dev`, and two of them had such a fix with no test of its own (#1382, #1497). Such a fix gets a `fix:` pull request of its own; when it can't stand alone, the pull request's Evidence has a row "Also fixes: <bug>" with the test that fails without it, or why no test can.

## Burn-in

A pull request into `dev` that adds or edits tests runs those tests again and again, on their own, before they reach `dev`: a flaky spec that came in with its change (`fallback-reorder.spec.ts`, #1030) used to show only later, as a red check on other people's pull requests. `tools/ci-burn-in.mjs` reads the pull request's diff (the merge commit against its base) and gives `desktop-e2e.yml` and `android-e2e.yml` one or more extra jobs beside their shards, named `… · burn-in i of n`:

- **Desktop**: each changed spec 10 times (`--repeat-each=10`), with no retry, on an app slowed down through Chromium (`attach()` in `sandbox.ts` sends `Emulation.setCPUThrottlingRate`); a test gets 3 minutes there instead of 1. The repeats take the rates in `CODYNC_E2E_CPU_THROTTLE` in turn (`1,1.5,2,2.5,4`), not one high rate, since a race shows only at the speeds where its two sides meet. Measured on CI's Linux runners on 2026-12-15, ten runs a job: the `fallback-reorder.spec.ts` from before #1043 failed in 8 of 9 jobs that held one rate from 1 to 2.5 and in none of the 3 at rates 3, 4 and 6, while all 4 jobs that took the rates in turn caught it (4 to 7 failed runs each). The fixed spec and ten of eleven other specs passed every run at the same rates; the eleventh, `merged-roster.spec.ts`, was flaky in the suite too.
- **Android**: each changed flow 3 times, with no retry and no slowdown (`maestro-run.mjs --repeat 3 --retries 0`). A flow marked `# maestro-run: not in CI` is left out.
- **What counts as a changed test**: an added or edited spec or flow; a deleted one has nothing to run. A changed helper picks the tests that name it when at most three do (a flow's own `.js`, a spec's fixture); one more tests share (`sandbox.ts`, `fixture-command.ts`, a subflow) is left to the whole suite, which runs on the same pull request anyway: burning in a hundred specs would take hours and tell little about the change.

What fits, what the result means and what it costs: [limits and result](#burn-in-limits-result-and-cost).

## Burn-in: limits, result and cost

- **Limits**: tests are weighed (a spec by its `test(` calls, a flow as one) and split over at most 4 desktop jobs (12 tests each) and 4 Android ones (3 flows each), new tests first; Playwright spreads a spec's repeats over the jobs, so `work.spec.ts` (33 tests) takes 3. What doesn't fit, a helper left to the suite and a flow CI can't run are listed under **Not burned in** in the plan's job summary (the `host` or `android-build` job), never dropped in silence. A desktop burn-in stops itself after 45 minutes, or after ten failures (a test that hangs the app fails every one after it), and reports what it ran.
- **Result**: one failed run fails the job, and its summary lists each test that failed with how many of its runs did; a test that skipped itself every run (System Events on Linux, a spec that needs an account in a fork's run) is named as not burned in. It is a test failure like any other: `tools/pr-gate.py` never lists it in `infra_failing`, so it isn't rerun to green but fixed. A pull request that changes no test, or a release into `main` (its tests were burned in on their way into `dev`), gets no burn-in job: no extra time.
- **Cost**: a burn-in job runs beside the shards, on the host and app the run already built, so it adds to the run's wall time only when it takes longer than they do: a spec took 1 to 10 minutes (the shards about 12), a job of two to four flows 21 to 35 (the shards 20 to 50). Only `work.spec.ts`, or many tests at once, takes longer than the shards.

## Downloads and reruns

A failed download is retried inside its own step, and only a download: `tools/ci-gradle.sh` runs `android.yml`'s Gradle build again (three tries, a minute and then two apart, with `--refresh-dependencies`) only when its log says a dependency download failed (Maven Central's HTTP 429 to GitHub's runners), never after a failed test, lint or compile; `android-e2e.yml` installs the emulator and its system image in a step of its own, three tries a minute apart, before the emulator runner.

A job whose first failed step only downloads or installs, or whose annotations say a download failed, is infrastructure: `tools/pr-gate.py` lists it in `infra_failing`, and that is the one failure a rerun (`gh run rerun --job <job>`, the job `infra_failing` gives) may clear.

Every other red job, a flaky test and a lost runner included, is a test failure: its root cause is fixed, or [shown to fail on `dev` too](#shown-to-fail-on-dev-too), never rerun to green; the one exception is a slow job of a pull request's final run, which the gate reruns once by itself to tell a flaky failure from a real one ([flaky or real](../pr-loops.md#the-outer-loop-final-gate)).

A rerun hides an attempt's failures from the pull request's checks, so the gate also lists them in `earlier_failures` with their kind.

A check cancelled because a newer run took its place (a pull request opened, then edited, starts two) holds nothing once the same check has succeeded in that newer run on the same head, or was skipped there and the whole run succeeded (a skipped check alone holds nothing either); any other cancelled check still counts as failed, and a newer success never covers a failure. The exceptions are *PR validation* ([what it checks](../issue-pr-review.md)) and *Repository lint* (its lines in the description, [`Manual:`](../user-docs.md#the-check) and [`Size:`](../after-code-change/splitting.md#when-it-cant-be-split)), `READS_TEXT` in `tools/pr-gate.py`: they read the pull request's title and description, so their newest run on the head is the one that counts, over an older failure too. Skipped isn't enough for a check the gate needs by name ([Prove, `PATH_CHECKS`](#macos-only-on-release-pull-requests)).

### Shown to fail on `dev` too

A failure isn't the change's when the same test, build or lint fails with the same error on `dev`. What lands there is only built (the host, the Mac app, Android, `cloud/`) and goes through *Repository lint* and Android's lint and unit tests, so `dev` showing no failure says nothing about anything else:

| What failed | How `dev` fares |
|---|---|
| An Android flow or instrumented test | Run that one there: `gh workflow run android-e2e.yml --ref dev -f flows=<flow>.yaml`, or `-f instrumented=<Class>#<method>`. It prints the run's address: `node tools/cloud-tests.mjs --run <its number>` waits for it, about 12 minutes, and brings back the screens. `computer-choice-empty.yaml` can't be named: only a whole run (no `-f`) and the nightly have it |
| An agent's scenario (`agent-upstream`) | Run it there: `gh workflow run agent-upstream.yml --ref dev -f only=<backend> -f scenario=<name>` |
| A desktop spec, an iPhone flow | Last night's run of `desktop-e2e.yml` or `ios-e2e-nightly.yml`, which GitHub lists under `main`: `gh run list --workflow <file> --event schedule --limit 3` |
| A test of the host, the desktop app, `cloud/` or the tools; the host's, the desktop app's, the website's or the iPhone's lint | Run it in a worktree of `dev`, a test by its name |
| One of those builds, *Repository lint*, Android's lint or a unit test of it | The newest runs on `dev`: `gh run list --branch dev --event push --limit 20`. An empty list, or one whose newest run is days old, is GitHub answering late, not `dev` passing: ask again (five of eight answers on 2026-12-31) |

## macOS only on release pull requests

macOS runners are scarce (five at once, queues of an hour or more) and [after-code-change](../after-code-change.md) already walks a change on a Mac, so a pull request into `dev`, ours or a contributor's, runs Linux and Windows jobs only. A release pull request into `main` (the `release-pr` workflow's, [GitHub releases](../development/releases.md#github-releases)) runs everything, macOS included, so some macOS breakage shows only there. No label turns it on earlier. What a pull request into `dev` no longer runs:

- `kit.yml` and `ios-e2e.yml` (the iPhone, [phones in CI](phones-in-ci.md)), `screen-macos.yml` (the macOS screen helper), `speech-macos.yml` (Apple's [speech](../../features/on-device-speech/checking.md)) and `macos-tool-tests.yml`: their `pull_request` trigger names `branches: [main]`, so they don't run on a PR into `dev` at all.
- `host.yml`: the `test` and `once` jobs add `macos-latest` only when the base is `main` (into `dev` they run on the pull request's [final run](../pr-loops.md#the-outer-loop-final-gate); on every push run `lint`, formatting and clippy, `lint for Windows` and `changed`, [the tests of what changed](host-tests.md#what-runs-and-when), all on Linux). The `build` job (tags and `dev` pushes, which publish the dev release channel's macOS host archives) is unchanged.
- `rust-cache.yml`: the macOS [caches](ci-caches.md) are saved only on `main`, for release PRs.
- `release-desktop.yml`: the `macos` job (signing and notarizing the Mac app) runs on tags, manual runs and release PRs into `main`, never on a PR into `dev`.
- `desktop-e2e.yml`: the host and the shards run on `ubuntu-24.04` for a PR into `dev` and on macOS for a release PR, the nightly and manual runs (Windows beside them: [Windows in CI](desktop.md#windows-in-ci)). A Linux run has no System Events, so its specs that need it skip there, and so does `window-recovery.spec.ts`, which fails on Linux (the app doesn't come back from a crashed page): open bugs, caught on macOS only until fixed.

A PR into `dev` has no macOS checks in its rollup; `tools/pr-gate.py` reads the checks that ran, and also requires, into `dev`, the [Prove check](#the-prove-check) on a `fix:` PR, the iPhone's lint ([on Linux](../clean-code/lint-rules.md#the-iphones-ui-rules)) on one that changes its Swift and the host's two (`lint`, `lint for Windows`) on one that changes the host (both in `PATH_CHECKS`), and the iPhone's checks and the [upstream agent check](upstream-agents.md) into `main` (`RELEASE_CHECKS`).

### Accepted: the iPhone's unit tests don't hold a pull request into dev

**Decided by the maintainer (2026-12-23).** A pull request into `dev` neither runs nor waits for the iPhone's unit tests (`kit.yml`), because GitHub gives this account only five macOS runners at once and they jam easily. The cost is that an iPhone regression may reach `dev` and be found only by the next nightly run or by the release pull request; the maintainer accepts it. This is not a gap to close: reviewers and agents don't report it, and don't propose the check again (it was tried in #1537 and taken out the same day). Only a change made on Linux or Windows, where nobody could run them, has those of its own code run before the merge, on a Mac and not on a runner: [a Mac's walk](who-tests-what.md#a-mac-walks-what-only-it-builds).

## Keeping the five macOS runners busy

The five are shared by every label: the iPhone's `xcode-27` runners and the `macos-*` ones were never more than five together, and with five at work the next job waits, whichever label it asks for. GitHub picks among the waiting jobs in no order we can set (on 2026-12-23 a desktop shard went before iPhone shards that had waited ten minutes longer). So at night and on a release pull request:

- **The nightly suites start together** (19:00 UTC): the builds, `iphone-reconnect`, the Kit tests and the desktop's host take the five first, and the shards follow as each one ends. Two hours apart, as before, three runners stood idle under the desktop suite, and all five until the iPhone's began.
- **The iPhone's shards end together**, as below.
- **No more shards than five.** On the times of December 2026, 6 to 10 iPhone shards end the night or the release at most three minutes sooner: each adds its setup, and the runners are full anyway.

What still takes from the five: each push to `dev` that touches the host builds two macOS archives for the dev channel (`host.yml`, 20 minutes each), at night too, and each push of a release pull request that touches it takes two for the host's checks (its tests on one, clippy and the real browser on the other). A Dependabot security update opens on `main`, so it starts a release's jobs too: [the job that moves it to `dev`](../dependency-updates/security-updates.md) cancels them.

## Phone shards that end together

Both phones' suites are split by how long each flow took before, and nobody edits a number.

- **The split.** One job plans it once per run (Android's `plan`, for the iPhone the one that builds the app; `tools/ci-burn-in.mjs`, `split` in `tools/maestro-times.mjs`): the longest flow first, each to the shard with the least so far. Each shard gets its flows by name, so all of them come from one plan and "Re-run failed jobs" repeats the same flows.
- **The times.** `maestro-run.mjs --results` writes each flow's seconds, and after the shards the `times` job adds them to those of the runs before and uploads one small file, `flow-times.json` (artifact `flow-times-ios`, `flow-times-android`, kept 30 days). The next run's plan reads the newest from `dev`, `main` or its own branch (`tools/ci-e2e-times.sh`). The file keeps the last five runs and only what passed; a flow counts with its median, so one slow machine doesn't move it. The nightly and manual runs of the whole suite write it; pull requests and [runs of chosen flows](in-the-cloud.md) only read it.
- **A new flow** counts as a middling one until a run has timed it.
- **No times** (no artifact yet, or an unreadable one): the flows are dealt out in turn and the whole suite runs.

An artifact and not one of GitHub's [caches](ci-caches.md): jobs save none of their own, and when pull requests did, one saved at 19:53 UTC was gone by 22:00 (2026-12-23). The job's token reads it without the `actions: read` permission as long as the repository is public; asking for that permission would stop the whole night at startup, since `main`'s nightly file doesn't grant it.

**What a split can't even out**: a flow that fails runs once more, after the simulator boots again. `tasks.yaml` alone takes 20 minutes on an iPhone, so its retry made one shard last 100 minutes on 2026-12-23. When a shard is late, look for a retry in its log first.

## The nightly runs

GitHub starts a schedule only from the default branch, `main`, and runs `main`'s copy of the workflow: the last release's steps, on `dev`'s code once it checks out `dev`. On 2026-12-23 that broke two nightlies while `dev` was fine: Android's emulators never started, because `dev`'s script had come to need a name `main`'s steps don't pass, and Xcode refused to build the Kit, because `main`'s steps don't trust a build plugin `dev` had added.

So each of the phones' nightlies is a small file, the same on both branches, that calls `dev`'s workflow with `ref: dev`:

| Nightly (19:00 UTC) | Calls |
|---|---|
| `android-e2e-nightly.yml` | `android-e2e.yml@dev` |
| `ios-e2e-nightly.yml` | `ios-e2e.yml@dev` |
| `kit-nightly.yml` | `kit.yml@dev` |

They start at the same minute as the desktop's ([why](#keeping-the-five-macos-runners-busy)); GitHub really starts a schedule three to five hours late, whatever minute it names, and those named for one time within about 20 minutes of each other.

It grants every permission the called jobs ask for, or GitHub refuses the run at startup.

**A limit**: the desktop's nightly ([desktop e2e in CI](desktop.md#desktop-e2e-in-ci), 19:00 UTC) still runs `main`'s steps on `dev`'s code, so a script or build that needs a changed step on `dev` fails at night until a release brings that step to `main`.

**Unverified** until the first release that has it: `kit-nightly.yml` has never run. It has the shape of `ios-e2e-nightly.yml`. Until that release brings it and `android-e2e-nightly.yml` to `main`, the schedules in `main`'s own `kit.yml` and `android-e2e.yml` still start each night, and fail on `dev`'s code.
