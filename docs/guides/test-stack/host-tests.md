---
description: Read before you write or run a Rust host test or a test of `tools/`, when one reads the real home folder or repository or times out, when `lint for Windows` or `tmp-folder` fails, or when you ask which host tests run on a push.
---

# Host tests

`host/tests` drive real hosts against fake agents (the Python scripts in `tests/fixtures`). `tests/common` starts every test host with `CODYNC_AGENT_CHECKS=off`, as do `cloud/test/e2e/relay.e2e.ts` and `tools/check-connectors.py`, so it never runs the computer's agent CLIs for their sign-in and usage checks and never touches your logins. A test of those checks turns them back on (`tests/agent_checks_e2e.rs`). What a test host leaves out, and the test that turns it on:

- It doesn't run Codync's built-in schedules ([worktree sandboxes](../dev-app/worktree-sandboxes.md)); `tests/built_in_schedules_e2e.rs` turns them on.
- Its agents don't get the MCP servers their user set up in them ([what a real agent on a test host reaches](real-agents.md#what-a-real-agent-on-a-test-host-reaches)); `tests/own_servers_e2e.rs` checks both that and the switch that keeps them.
- `tests/common` sets `CODYNC_VAULT=folder`, so a test's credential key stays out of the system's credential store and goes with its data; `tools/check-connectors.py` keeps a real Keychain key on purpose.
- `tests/common`, `relay.e2e.ts` and `check-connectors.py` set `CODYNC_AGENT_SHIMS=off`: a test host's agents stay its children, so a host stopped mid-turn leaves no agent running and its turn resumes the way a crash's does; `tests/agent_kept_e2e.rs` turns shims on to test [agents that outlive a host restart](../../architecture/agent-shim.md).
- The same three point `CODYNC_NET_PROBE` at the host's own port (desktop e2e: `npm run dev -- --cdp`), so it always reads itself online and an agent's failure never waits for the machine's network ([agent fallbacks](../../features/agent-fallback.md#the-network)); `tests/fallback_network_e2e.rs` points it at a closed port.
- `tests/common` sets `CODYNC_PLAN_COPIES` inside the host's folder, so the copy a plan of a project in a temporary folder works on never lands in the computer's cache folder, and starts every test host with `CODYNC_SANDBOX=off` (its scripted agents log into the folder they work in), where plan mode is unavailable; `sandboxed_host` in `tests/work_e2e.rs` turns the sandbox on, with a home outside the temporary folders, for the plan thread tests ([plan threads](../../features/plan-threads/read-only.md#read-only-enforcement)).

**A stub CLI.** A test that gives its host a stub CLI (a fake `git`, `gh` or agent) puts the stub's folder in `CODYNC_PATH_FIRST` (`common::PATH_FIRST`), not first on `PATH`: a host puts the login shell's `PATH` ahead of the one it started on, so a real CLI of the same name there would win over a stub on `PATH` (`tests/search_path_e2e.rs` checks that order).

| When you | Read |
|---|---|
| Ask which host tests run here, on a push and at the final gate, or run them in the cloud by hand | [What runs, and when](#what-runs-and-when) |
| Need where a test's home folder is, or the guard failed | [Temporary home](#tests-never-see-the-real-home) |
| Got an error from `lint for Windows`, or ask why Linux checks Windows' code | [Windows' errors](#windows-errors-on-every-push) |
| Repeat a test, restart its host or give it a time limit | [Timing](#timing-in-host-tests) |
| Give a test's bot a folder, or got an error from `tmp-folder` | [A test's folder](#a-tests-folder) |
| Write a tool test that uses git | [Scratch repositories](#tests-never-touch-the-real-repository) |
| Change how the iPhone catches up after a host restart | [iPhone reconnect test](#the-iphone-reconnect-test) |

## Contents

- [What runs, and when](#what-runs-and-when)
- [Tests never see the real home](#tests-never-see-the-real-home)
- [A test's folder](#a-tests-folder)
- [Tests never touch the real repository](#tests-never-touch-the-real-repository)
- [Timing in host tests](#timing-in-host-tests)
- [The iPhone reconnect test](#the-iphone-reconnect-test)

## What runs, and when

`tools/host-tests.py` picks a change's tests from its diff (`--print` shows the command and runs nothing):

| Changed under `host/` | Runs |
|---|---|
| A crate, `crates/<name>/` | the whole crate |
| A top-level module, `src/chat/…` or `src/hub.rs` | its unit tests |
| A file under `tests/` | that binary |
| The version lines a bump changes, an `AGENTS.md` | nothing |
| Anything else: the manifests, `src/main.rs`, `tests/common/`, `tests/fixtures/`, `vendor/` | the whole suite |

| When | Where | What |
|---|---|---|
| Writing the change | this computer | the one or two tests being written, by name |
| Before the pull request | the cloud, Linux: `node tools/cloud-tests.mjs --rust` ([how](in-the-cloud.md)) | the pick, for the branch's diff since it left `dev` |
| Before a push that changes code only macOS runs | a Mac ([the rule](../pr-loops.md#macos-own-rust-tests-before-a-push)) | the pick, for that code alone |
| Before the merge, when such a change was made on Linux or Windows | a Mac, in [its walk](who-tests-what.md#a-mac-walks-what-only-it-builds) | the same |
| Every push of a pull request into `dev` | `codync-host / changed`, Linux | the pick, for the pull request's diff: on one machine, on four when it is the whole suite |
| The [final run](../pr-loops.md#the-outer-loop-final-gate) | `codync-host / test`, Linux and Windows | the whole suite, on four machines each |
| Every push of a release pull request into `main` | the same, and macOS | the whole suite; macOS on one machine, since the account has [five at once](ci-jobs.md#keeping-the-five-macos-runners-busy) |

**A push asks for all four machines at once**, and one with nothing to run ends within seconds. A short job before them, to say whether it is the final run or how many the pick needs, waits for a machine of its own first: with two such jobs, a push's tests ended 17 minutes after it on average in the first busy night, where one wait would have made it 13 (18 pushes, the second number calculated from their times). `host.yml` alone says how many machines there are. `tools/host-tests-test.py` checks that each has a share of its own and none is missing, that `changed` runs wherever the whole suite waits for the final run, and that only its step `pick` says whether the steps after it run: a machine that skips its tests passes. It doesn't look for `continue-on-error`: with that on the step that runs the tests, a machine whose tests fail passes too.

The machines that share a run each build for themselves from the `host-test` cache, and nextest's `--partition slice:<i>/4` gives every test to exactly one of them. The real browser, the sandbox's tests under bubblewrap and, on macOS, clippy have a machine of their own per OS at the final gate (the job `once`).

**What a push leaves to the final gate**, so a break there shows only then and costs one more pass of the outer loop:

- **The tests on Windows**: on a push `host.yml` runs on Linux alone, where [clippy reads Windows' code too](#windows-errors-on-every-push). macOS waits for the release pull request, but for its own code, which a Mac tests before the push, or before the merge when the push came from another computer.
- **The sandbox under bubblewrap, and the real browser**, also when the change is in `crates/sandbox/` or `crates/browser/`: a push tests the sandbox under Landlock only, and the tests that need the real browser pass without running.
- **A file outside `host/` that host tests read** (the ones `paths:` in `host.yml` names: shared fixtures, the interface catalogs, `apps/project.yml`): the pick looks only under `host/`, so it starts no test.

**By hand, on a pushed branch**: `node tools/cloud-tests.mjs --rust` ([in the cloud](in-the-cloud.md)) runs the pick for what the branch changed since it left `dev`, and waits for the result. `gh workflow run host.yml --ref <branch>` runs the whole suite, or with `-f since=<full sha>` the pick for what came after that commit. Neither publishes anything, nor runs clippy (only a pull request starts it), and a newer run on the branch takes the older one's place.

**Decision (2026-12-30, the maintainer): the cloud runs the host's tests, before the pull request and on each push those of what changed, at the final gate the whole suite, split over four machines.** It replaces the decision of 2026-12-20, by which a round's tests ran only on the writer's computer.

- **Why the pick on each push**: it takes 7 minutes, and 15 when it is the whole suite (medians of the first 20 and 12 runs), as for 104 of the 229 host changes merged in the ten days before. They often end last: in the first night, a busy one, with two short jobs still before them, they held up 15 of 18 such rounds, by 6.5 minutes (the median of all 18). That is less than a push waited for them before: 8.7 minutes on the writer's computer, its turn there included (87 runs, 2026-12-29 and 30). And every pull request shows its host tests' result, whatever computer it was written on.
- **Why the whole suite only at the end, and split**: on each push it would hold eight machines for up to 25 minutes a round. At the final gate one machine per system took 41 minutes on Linux and 43 on Windows (medians of 17 and 15 runs), longer than anything there but `agent-upstream`; four take 15 and 19 (medians of the first 14), less than `Android e2e` and `Desktop e2e` (26 each). More machines would win little: each builds for itself first.
- **The trade-off**: a test that breaks where the change's own parts pass shows only at the final gate and costs one more pass of the outer loop. Running each changed crate and module whole keeps that rare.
- **What a Mac still runs**: [the code only macOS runs](../pr-loops.md#macos-own-rust-tests-before-a-push), since no pull request into `dev` gets a macOS machine. Shared code that breaks on macOS alone asks for no run there: a broken build shows right after the merge, when the push to `dev` builds the host for macOS, a broken test on the release pull request.
- **What would change it**: a final gate that is no faster than before. From its label to the end of its last job, a host change's gate took 47 minutes with one machine per system (median of 7 without the agents' check, by day on 2026-12-30) and 37 since (median of 11 up to the afternoon of 2026-12-31, from 19 to 68). A longer queue for GitHub's machines is no reason by itself: in the first working day one Linux job in ten waited over 4 minutes, against 86 seconds in the same hours a day before ([both days](../merging-many-prs/results.md#since-the-tests-moved-to-the-cloud)). Once the median is back at 47, a push runs only the modules, crates and test files it changed, and the whole suite is left to the final gate. That is one place: what `filterset()` in `tools/host-tests.py` answers for `--since`; `host.yml` asks nothing else.

### Windows' errors on every push

The job `codync-host / lint for Windows` holds the whole host against clippy a second time, for Windows' GNU target (`x86_64-pc-windows-gnu`), on a Linux machine. So what doesn't compile or lint only there (a function nothing on Windows calls, an import only Unix needs) shows a few minutes after the push. The same on a Mac: [the command](../windows-testing.md#limits).

**Decision (2026-12-31): Windows' clippy runs on Linux, on each push, in a job of its own, and no longer on Windows at the final gate.**

- **Why**: from 16 to 31 December 2026 it stopped 12 commits whose clippy on Linux had passed. The last four came after Windows was left to the final run (2026-12-20), and each cost one more pass of the outer loop. On Linux all 12 are refused too, and the commits that fixed them pass (run 52930233277).
- **What it costs**: four minutes of one Linux machine a push (3.6 to 4.5 in its first three runs). Clippy alone took 2.7 (the median of 36 checks), and up to 3.9 on the older machines GitHub gives; leaving out incremental files or debug info saved at most 20 seconds.
- **Why a job of its own**: as a step of `lint` it would have been the last thing the push waited for in 13 of 52 pushes, by more than a minute in 8.
- **Why without a cache**: one would save 75 seconds and take 145 MB of the 10 GB [all caches share](ci-caches.md).
- **Why not on Windows as well**: it would hold the same code against the same rules. The tests at the final gate still compile and link all of it there. Code for `target_env = "msvc"` alone would go unread here; the host has none.
- **Why not on the writer's computer**: a push would wait for it there, on a Mac that already does other work, and each computer would need Windows' compiler.
- **What a label put on by hand does**: `ready-to-merge` while the push's run is still going cancels that run, and the label's own starts neither `lint` nor `lint for Windows`. On a pull request into `dev` that changes `host/` or `host.yml`, the gate then waits for both until a head has them passed (`PATH_CHECKS` in `tools/pr-gate.py`), so it takes another push: `dev` merged in or, when it has nothing new, an empty commit (`git commit --allow-empty`). It asks for neither when files under `host/` were only deleted or moved out, nor on a release into `main`, where the label's run has clippy on macOS alone (the job `once`). Leave the label to the gate, which puts it on once both have passed.

## Tests never see the real home

Every test runner gives its tests an empty home folder of their own: `node tools/temp-home.mjs <command>` points
`HOME` (and `USERPROFILE` on Windows) at a new temporary folder (on Windows under `C:\codync-test-homes`, since its
temporary folder is inside the profile, and with an empty `AppData\Local`, which Chrome's sandbox needs), names it in `CODYNC_TEST_HOME`, keeps cargo's and
rustup's own folders, drops `CODYNC_HOME`, `CODYNC_BOT`, `CODYNC_AGENT_ACCOUNT` and `CLAUDE_CONFIG_DIR` (a bot's shell names its host's
real data folder and its agent's real login there),
and deletes it afterwards.
So a test that writes `~/.codync`, reads an agent's login or looks for
`~/.ssh` finds an empty folder instead of the maintainer's (and of an outside contributor's code, once the maintainer
lets it run on this Mac, none of what it reads by the name `~` is theirs).

`apps/desktop`'s `npm test` runs through it
and loads `tools/temp-home-guard.mjs` first, and CI runs the host's suite as `node ../tools/temp-home.mjs cargo nextest
run --workspace --profile ci`. Both fail loudly when a test process got the real home: the guard exits before any
test, and the host's `tests_run_in_a_temporary_home` (Unix; Windows finds the home without `HOME`) fails. Run host
tests the same way locally; a filtered `cargo test -p … <name>` skips that guard. `node tools/temp-home-test.mjs`
checks the wrapper.

This keeps tests from touching the real home by its usual name; it doesn't stop code that reads an absolute path.
What stops an outside contributor's code from reading this Mac at all is that it runs in a VM:
[running outside code](../security-check/outside-code.md#running-outside-code).

## A test's folder

Windows has no `/tmp`. A test that counts on it passes on macOS and Linux, so on every push, and fails on Windows, in
the final run. Five fixes from October to December 2026 were for nothing else, each for a bot in `/tmp` whose folder the
host looked for. So a test's folder exists on every system or on none, and `tools/repo-lint.mjs` refuses `/tmp` in the
host's Rust (`tmp-folder`; [what it doesn't see](../clean-code/lint-rules.md)):

- `/nowhere` where nothing looks for the folder: a test that needs one after all then fails on every system, on the first run. On Windows it is no full path (it names no drive): where the host asks for one, use `folder()`.
- `folder()` (`chat::calls::context::tests`, beside `bot` and `hub`) where the host checks that it is there: saving a bot over the API, a turn, a thread, a grant. In `host/tests` and the crates, `std::env::temp_dir()`.
- `/tmp` only in code for macOS and Linux (`#[cfg(unix)]`, or after `if cfg!(unix)`), such as for a socket, whose path has to be short.

## Tests never touch the real repository

Tool tests (`tools/**/*-test.{mjs,py}`) build scratch repositories, and one started from inside a git hook inherits
the hook's environment. Git gives a hook `GIT_DIR`, `GIT_INDEX_FILE` and friends pointing at the
repository being committed, and those beat `git -C <scratch>`: a test that kept them once committed its scratch commits onto the real branch, set `core.bare` and wrote
`user.email t@t` into the shared `.git/config`, so the next commits there were authored `t <t@t>`. So a tool test
clears every `GIT_*` variable from its own environment first (or hands git one without them), and gives commits their
identity per command (`git -c user.name=t -c user.email=t@t commit`, or `GIT_AUTHOR_*` / `GIT_COMMITTER_*`), never
with `git config user.*`. `tools/repo-lint.mjs`'s `tool-test-git` rejects a git call that keeps the caller's variables
and an identity written into a config.

## Timing in host tests

Run host tests one at a time: never start a test binary several times in parallel, or several copies of the suite, not even to hunt a flake. Repeat it one run after another, a few times at most. On 2026-11-04 parallel repeats left about 200 `claude -p /usage` processes behind, using 55 GB on a 32 GB Mac, and froze it.

A host test that restarts its host waits for the turn to be over first (the bot's `status` is `idle`), not for its reply
to show: the reply shows a little before the turn's end is saved. On Windows `common::stop` kills the host at once, so one
stopped in between rightly resumes the turn and the agent gets a prompt the test didn't expect (`fallback_resend_e2e`,
flaky 11 times in a week on Windows alone, December 2026). A prompt in the fixture agent's log is no sign of the end
either: the agent writes it as the turn begins (`network_e2e`'s conclusion from a computer under `ask`, 24 times in a week).
`Host::reply` (`tests/common`) waits for the turn's end itself, so a test that sends with it can restart right after;
one with a wait of its own checks the status there, as `ready` in `files_e2e` does (`memory_e2e`, `agent_commands_e2e`
and `files_e2e` were flaky 54 times in a week on Windows before, December 2026).

A host test that cuts something short with a time limit checks what the limit reached, from the fixture agent's log. A
routine's limit counts its agent's start too, 2 s or more on a loaded Windows runner: `routine_retry_e2e`'s 2 s cut the
run off before its agent was up, and the retry after it too (14 times in a week, December 2026).

## The iPhone reconnect test

`tests/iphone_reconnect_e2e.rs` drives the iPhone's own store and channel (`HostRestartCatchUpTests.swift` in `apps/ios/Kit`, run with `tools/xcodebuild.sh` on a simulator) through `private-relay/` against a host it restarts, with 30 chats and five days of history, and checks the phone stays on the relay, its catch-up after each restart holds only what is new, and no relayed device link overflows. It needs macOS, Xcode and Node, so it runs in CI on the release pull request into `main` and every night ([phones in CI](phones-in-ci.md)), or when asked, after `npm ci` in `private-relay`: `CODYNC_IOS_SIMULATOR=<udid> cargo test --test iphone_reconnect_e2e -- --ignored`. The phone's test is built before the host makes its pairing link, which lasts ten minutes: on CI's Mac the build alone can take longer, and while it was part of the wait for the phone, the wait timed out (runs 51076625888 and 51155249074, December 2026).
