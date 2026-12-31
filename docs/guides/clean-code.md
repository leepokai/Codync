---
description: Read before you write or restructure code, in any part of the repository.
---

# Clean code

Rules every change follows, in every part of the repository (host, iOS, desktop, cloud, relay). Language-specific rules are in [host/AGENTS.md](../../host/AGENTS.md) (Rust) and [apps/AGENTS.md](../../apps/AGENTS.md) (Swift 6, Kotlin, TypeScript); where to put a file is in [file structure](../architecture/file-structure.md).

## Before writing code

- **Reuse first.** Search for an existing helper, type, component or pattern before adding one (`LockExt`, `Motion`, `Controls.swift`, `components/`, store methods). A second copy of logic that already exists is a bug waiting to diverge.
- **Merge the duplicates you find.** When the same logic already exists twice, extract the shared part once, move every caller to it and delete the copies. What really differs stays with each caller, passed in as a parameter or a small function, never as flags that switch behavior inside one big function. Example: in `host/crates/sandbox/src/seccomp.rs`, `network_off` and `vm_sockets_off` each built their own `socket`/`socketpair` rule; now both call `refuse_sockets` with their own operator and address family, and each keeps the rest of its filter.
  - Merge only what would change for the same reason. Code that merely looks alike stays apart.
  - Product logic repeated across clients moves into the host: [host owns the logic](../architecture/overview.md#host-owns-the-logic).
  - Inside your change's area, merge in the same pull request, as its own `refactor` commit with behavior unchanged and tests covering it. Do it while writing the change: `/simplify` later touches only the diff's own lines. Outside that area, leave the code alone and name the duplicate in the pull request's Notes.
- **Build only what is asked.** No speculative options, config for values that never change, or scaffolding "for later". No protocol/trait/interface with one implementation unless it is the test seam.
- **Fix the root cause** in the shared function every caller goes through, not a guard at the one call site the bug report names.

## Modules

- **One responsibility per file and per type.** If describing a file needs "and", it is two files. Name it after that responsibility, using the shared terms from file structure.
- **Split a growing file when it splits cleanly.** There is no line limit. When a file grows and part of it is a responsibility of its own, move that part into a new sibling module (Rust submodule, Swift extension file, React component/hook) instead of appending to it, as its own `refactor` commit. When no clean split exists, leave the file whole.
- **Layers stay in their lane.** Views render state and send intents; stores/models own state and logic; clients/transports own I/O. No networking, persistence or parsing in a SwiftUI view or React component. In the host, keep protocol parsing, decisions and side effects (db, process, network) apart so the decision part is a pure, unit-testable function. Across the apps, product logic lives in the host, not in any client: [host owns the logic](../architecture/overview.md#host-owns-the-logic).
- **Prefer a ready-made component over hand-rolling; don't reinvent the wheel.** Order: existing code here, platform framework, an already-installed dependency, then a mature external library. Mature means long and well run: years of releases, wide use, still maintained (an official SDK, a de-facto standard crate or package). When one covers the need, use it instead of writing our own, above all for protocols and transports, parsers, crypto, retries and time handling, where a homegrown copy carries its bugs alone. Hand-write only glue a few lines long, or what no mature library covers. Skip one only when it breaks the platform look or a design rule here (shadcn/ui, Radix, Zustand and react-resizable-panels are not wanted on desktop). On desktop, [Base UI](https://base-ui.com) (`@base-ui/react`, headless, from the MUI team) is the behavior layer under the shared components: focus trapping and return, keyboard navigation, dismissal on Escape or an outside click, anchored positioning and ARIA come from it, never from code of our own; views use the components in `src/renderer/components/`, never Base UI directly.
- **Small public surface.** Default to `private`/`fileprivate`, `pub(crate)` or no export; widen only when another module needs it.
- **Dependencies point one way.** `CodyncKit` never imports `CodyncUI`; renderer code reaches the host only through `window.codync`; shared code never knows about a specific screen.

## Functions and types

- **Short functions at one level of abstraction.** A function either orchestrates (calls named steps) or does one step, not both. Past ~40 lines or 3 levels of nesting, extract named helpers.
- **Early return** over nested `if`/`else`; `guard` in Swift, `?`/`let … else` in Rust.
- **Make illegal states unrepresentable.** Enums with associated data over flags, optional pairs and string states; newtypes/IDs over bare `String`/`Int` where mixing them up is possible.
- **No magic values.** Name constants once, next to the code that owns them; reuse theme tokens instead of literal colors, spacing and durations.
- **Pure where possible.** Pass data in and return results; keep mutation and global state at the edges.

## Readability

- **Names say intent**, not type or mechanics (`pendingApprovals`, not `list2` or `dataArray`). Booleans read as questions (`isConnected`, `hasUnread`).
- **Comments explain why**, never restate what the code does. A comment that explains *what* means the code needs a better name or an extracted function. A comment that justifies a workaround ("for now", a timer that waits for something to settle) is an escape hatch: fix the cause, or turn the rule it bends into a [lint rule](clean-code/lint-rules.md).
- **Delete dead code.** No commented-out code, unused parameters, stale feature flags or `TODO` without a reason. Git keeps the history.
- **Errors are never swallowed.** Handle, propagate with context, or log with `tracing`/`Logger` (host levels: [logging](logging.md)); an empty `catch` or `let _ =` on a `Result` needs a comment saying why it is safe (on the desktop, ESLint rejects an empty `catch` unless its disable comment gives the reason).

## Lint rules

A rule a tool can check is a lint rule whose message names the fix, not a sentence in AGENTS.md. A finding is fixed in the code; an exception is rare and says why (in Rust `#[expect(…, reason = …)]`, never `#[allow]`). Private prompts and conversation excerpts never go into documentation. [Every linter, when an exception holds, and how a new rule starts](clean-code/lint-rules.md).

### Waiting for CI

`python3 tools/pr-gate.py <n> --watch --approve-ci <sha>` for a pull request, `--run <id> --watch` for a run, in the foreground with the Bash tool's timeout at 300000. While its line says `waiting` or `error`, run its `rerun=` command again, one call a turn; never poll in a loop of your own, and never end a step while it waits. [Exit codes, budgets and where to run it](clean-code/waiting.md#waiting-for-ci).

### Waiting for anything else

What can take longer than 4 minutes runs through `python3 tools/run-long.py --limit <seconds> -- '<command>'`, from the checkout's root, with the Bash tool's timeout at 300000. It returns when the command ends, or after 4 minutes with a line that says `running` (exit 2): run its `rerun=` command again, until it says `passed` or `failed`. [How it waits and what it doesn't stop](clean-code/waiting.md#waiting-for-anything-else).

## Changing existing code

- Leave the code you touch a bit cleaner than you found it, but keep cleanups inside your change's area and in separate `refactor` commits from behavior changes.
- Prefer deleting and simplifying over adding. The smallest diff that fixes the problem in the right place wins.
- Every changed piece of logic gets a test that would fail without the change; test behavior, not private details.

## Every code change

A code change of our own follows [after-code-change](after-code-change.md) from the start: on the standard and full tiers Claude Code's `/simplify` first cleans up the lines the diff changes (a separate `refactor` commit), then make it work end to end, then the pull request below, where CI, Claude, Codex and Greptile review it, and docs. A change to docs alone goes straight to the pull request. Every stage and every command in it has a time limit, and processes are stopped by port or PID only (`tools/stop-port.mjs`, never `pkill -f`).

### Into `dev` through a pull request

Never a local merge or a push to `dev`: a pull request, merged with a merge commit once the gate (`tools/pr-gate.py`) passes on its head. That takes green CI with the final run, for a change made on Linux or Windows [a Mac's walk](test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds) of what only it builds, every finding of Greptile, Codex and Claude answered with evidence and its thread resolved, and Greptile at 4/5, or 5/5 on a sensitive path. A real P0 or P1 is always fixed, never argued away. Fixes go up in one push a round; when `dev` conflicts, merge it in, with no rebase or force push once the pull request is open. [The steps, what the gate wants and what follows the merge](clean-code/pull-requests.md#into-dev-through-a-pull-request).

#### When Greptile is out of credits

The gate finds it out by itself (`greptile=skipped:<reason>`) and then needs no score. Whoever merges posts its note first, and the local reviewer reads a pull request that touches a sensitive path, or comes from outside or from a bot. [How it tells, and what still holds](clean-code/pull-requests.md#when-greptile-is-out-of-credits).
