---
description: Read before you write or run a Rust host test or a test of `tools/`, or when one reads the real home folder or repository, or times out.
---

# Host tests

`host/tests` drive real hosts against fake agents (the Python scripts in `tests/fixtures`). `tests/common` starts every test host with `CODYNC_AGENT_CHECKS=off`, as do `cloud/test/e2e/relay.e2e.ts` and `tools/check-connectors.py`, so it never runs the computer's agent CLIs for their sign-in and usage checks and never touches your logins. A test of those checks turns them back on (`tests/agent_checks_e2e.rs`). What a test host leaves out, and the test that turns it on:

- It doesn't run Codync's built-in schedules ([worktree sandboxes](../dev-app/worktree-sandboxes.md)); `tests/built_in_schedules_e2e.rs` turns them on.
- Its agents don't get the MCP servers their user set up in them ([what a real agent on a test host reaches](real-agents.md#what-a-real-agent-on-a-test-host-reaches)); `tests/own_servers_e2e.rs` checks both that and the switch that keeps them.
- `tests/common` sets `CODYNC_VAULT=folder`, so a test's credential key stays out of the system's credential store and goes with its data; `tools/check-connectors.py` keeps a real Keychain key on purpose.
- `tests/common`, `relay.e2e.ts` and `check-connectors.py` set `CODYNC_AGENT_SHIMS=off`: a test host's agents stay its children, so a host stopped mid-turn leaves no agent running and its turn resumes the way a crash's does; `tests/agent_kept_e2e.rs` turns shims on to test [agents that outlive a host restart](../../architecture/agent-shim.md).
- The same three point `CODYNC_NET_PROBE` at the host's own port (desktop e2e: `npm run dev -- --cdp`), so it always reads itself online and an agent's failure never waits for the machine's network ([agent fallbacks](../../features/agent-fallback.md#the-network)); `tests/fallback_network_e2e.rs` points it at a closed port.
- `tests/common` sets `CODYNC_PLAN_COPIES` inside the host's folder, so the copy a plan of a project in a temporary folder works on never lands in the computer's cache folder, and starts every test host with `CODYNC_SANDBOX=off` (its scripted agents log into the folder they work in), where plan mode is unavailable; `sandboxed_host` in `tests/work_e2e.rs` turns the sandbox on, with a home outside the temporary folders, for the plan thread tests ([plan threads](../../features/plan-threads/read-only.md#read-only-enforcement)).

**A stub CLI.** A test that gives its host a stub CLI (a fake `ps`, `gh` or agent) puts the stub's folder in `CODYNC_PATH_FIRST` (`common::PATH_FIRST`), not first on `PATH`: a host puts the login shell's `PATH` ahead of the one it started on, so a real CLI of the same name there would win over a stub on `PATH` (`tests/search_path_e2e.rs` checks that order).

| When you | Read |
|---|---|
| Need where a test's home folder is, or the guard failed | [Temporary home](#tests-never-see-the-real-home) |
| Repeat a test, restart its host or give it a time limit | [Timing](#timing-in-host-tests) |
| Write a tool test that uses git | [Scratch repositories](#tests-never-touch-the-real-repository) |
| Change how the iPhone catches up after a host restart | [iPhone reconnect test](#the-iphone-reconnect-test) |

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
