---
description: Read when a test needs a home folder, or fails because it got the real one.
---
# Tests never see the real home

Every test runner gives its tests an empty home folder of their own: `node tools/temp-home.mjs <command>` points
`HOME` (and `USERPROFILE` on Windows) at a new temporary folder (on Windows under `C:\codync-test-homes`, since its
temporary folder is inside the profile), names it in `CODYNC_TEST_HOME`, keeps cargo's and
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
[running outside code](../../security-check/outside-code.md#running-outside-code).
