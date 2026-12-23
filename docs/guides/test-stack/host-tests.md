---
description: Read before you write or run a test in host/tests, or a test of a script in tools/.
---
# Host tests

`host/tests` drive real hosts against fake agents (the Python scripts in `tests/fixtures`). `tests/common` starts every test host with `CODYNC_AGENT_CHECKS=off`, as do `cloud/test/e2e/relay.e2e.ts` and `tools/check-connectors.py`, so it never runs the computer's agent CLIs for their sign-in and usage checks and never touches your logins. A test of those checks turns them back on (`tests/agent_checks_e2e.rs`). What a test host leaves out, and the test that turns it on:

- It doesn't run Codync's built-in schedules ([worktree sandboxes](../dev-app.md#worktree-sandboxes)); `tests/built_in_schedules_e2e.rs` turns them on.
- Its agents don't get the MCP servers their user set up in them ([what a real agent on a test host reaches](real-agents/test-host.md)); `tests/own_servers_e2e.rs` checks both that and the switch that keeps them.
- `tests/common` sets `CODYNC_VAULT=folder`, so a test's credential key stays out of the system's credential store and goes with its data; `tools/check-connectors.py` keeps a real Keychain key on purpose.
- `tests/common`, `relay.e2e.ts` and `check-connectors.py` set `CODYNC_AGENT_SHIMS=off`: a test host's agents stay its children, so a host stopped mid-turn leaves no agent running and its turn resumes the way a crash's does; `tests/agent_kept_e2e.rs` turns shims on to test [agents that outlive a host restart](../../architecture/agent-shim.md).
- The same three point `CODYNC_NET_PROBE` at the host's own port (desktop e2e: `npm run dev -- --cdp`), so it always reads itself online and an agent's failure never waits for the machine's network ([agent fallbacks](../../features/agent-fallback.md#the-network)); `tests/fallback_network_e2e.rs` points it at a closed port.
- `tests/common` sets `CODYNC_PLAN_COPIES` inside the host's folder, so the copy a plan of a project in a temporary folder works on never lands in the computer's cache folder, and starts every test host with `CODYNC_SANDBOX=off` (its scripted agents log into the folder they work in), where plan mode is unavailable; `sandboxed_host` in `tests/work_e2e.rs` turns the sandbox on, with a home outside the temporary folders, for the plan thread tests ([plan threads](../../plans/plan-threads.md#read-only-enforcement)).

**A stub CLI.** A test that gives its host a stub CLI (a fake `ps`, `gh` or agent) puts the stub's folder in `CODYNC_PATH_FIRST` (`common::PATH_FIRST`), not first on `PATH`: a host puts the login shell's `PATH` ahead of the one it started on, so a real CLI of the same name there would win over a stub on `PATH` (`tests/search_path_e2e.rs` checks that order).

| When you | Read |
|---|---|
| Need where a test's home folder is, or the guard failed | [Temporary home](host-tests/temporary-home.md) |
| Repeat a test, restart its host or give it a time limit | [Timing](host-tests/timing.md) |
| Write a tool test that uses git | [Scratch repositories](host-tests/scratch-repositories.md) |
| Change how the iPhone catches up after a host restart | [iPhone reconnect test](host-tests/iphone-reconnect.md) |
