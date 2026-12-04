# Clean code

Rules every change follows, in every part of the repository (host, iOS, desktop, cloud, relay). Language-specific rules stay in [CLAUDE.md](../../CLAUDE.md) (Swift 6, Rust lints, TypeScript); where to put a file is in [file structure](../architecture/file-structure.md).

## Before writing code

- **Reuse first.** Search for an existing helper, type, component or pattern before adding one (`LockExt`, `Motion`, `Controls.swift`, `components/`, store methods). A second copy of logic that already exists is a bug waiting to diverge.
- **Build only what is asked.** No speculative options, config for values that never change, or scaffolding "for later". No protocol/trait/interface with one implementation unless it is the test seam.
- **Fix the root cause** in the shared function every caller goes through, not a guard at the one call site the bug report names.

## Modules

- **One responsibility per file and per type.** If describing a file needs "and", it is two files. Name it after that responsibility, using the shared terms from file structure.
- **Split a growing file when it splits cleanly.** There is no line limit. When a file grows and part of it is a responsibility of its own, move that part into a new sibling module (Rust submodule, Swift extension file, React component/hook) instead of appending to it, as its own `refactor` commit. When no clean split exists, leave the file whole.
- **Layers stay in their lane.** Views render state and send intents; stores/models own state and logic; clients/transports own I/O. No networking, persistence or parsing in a SwiftUI view or React component. In the host, keep protocol parsing, decisions and side effects (db, process, network) apart so the decision part is a pure, unit-testable function. Across the apps, product logic lives in the host, not in any client: [host owns the logic](../architecture/overview.md#host-owns-the-logic).
- **Prefer a ready-made component over hand-rolling; don't reinvent the wheel.** Order: existing code here, platform framework, an already-installed dependency, then a mature external library. Mature means long and well run: years of releases, wide use, still maintained (an official SDK, a de-facto standard crate or package). When one covers the need, use it instead of writing our own, above all for protocols and transports, parsers, crypto, retries and time handling, where a homegrown copy carries its bugs alone. Hand-write only glue a few lines long, or what no mature library covers. Skip one only when it breaks the platform look or a design rule here (shadcn/ui, Zustand and react-resizable-panels are not wanted on desktop).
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
- **Comments explain why**, never restate what the code does. A comment that explains *what* means the code needs a better name or an extracted function. A comment that justifies a workaround ("for now", a timer that waits for something to settle) is an escape hatch: fix the cause, or turn the rule it bends into a [lint rule](#lint-rules).
- **Delete dead code.** No commented-out code, unused parameters, stale feature flags or `TODO` without a reason. Git keeps the history.
- **Errors are never swallowed.** Handle, propagate with context, or log with `tracing`/`Logger` (host levels: [logging](logging.md)); an empty `catch` or `let _ =` on a `Result` needs a comment saying why it is safe (on the desktop, ESLint rejects an empty `catch` unless its disable comment gives the reason).

## Lint rules

A rule that a tool can check is a lint rule, not a sentence in CLAUDE.md or AGENTS.md: an agent reads the error at the moment it breaks the rule, and the message tells it the fix. When you correct an agent's mistake and could correct it again, add the check instead of the line, and write its message as what to do ("use `LockExt::locked()`"), not only what is wrong.

| Part | Config | Runs in |
|---|---|---|
| Host (Rust) | `[workspace.lints]` in `host/Cargo.toml` (the host and the tests' shared code in `host/tests/common`) and `[lints]` in each crate's `Cargo.toml` (kept per crate: the crates are mirrored and published on their own), `clippy.toml` (`disallowed-methods`) | `cargo clippy --workspace --all-targets -- -D warnings` (CI, pre-commit) |
| Desktop | `apps/desktop/eslint.config.mjs`: main ↔ renderer imports, empty `catch`, static `style={{}}`, `fetch` in views and components, loading and working marks (spinner/pulse classes, `<progress>`, `role="progressbar"`, spinner libraries; `Spinner` / `WorkDot` instead); fixed sleeps (`waitForTimeout`) in `e2e/` ([flaky specs](test-stack.md#flaky-specs)); stylesheets that turn something or pulse a dot forever (`tools/loading-css.test.mjs`, since ESLint reads no CSS here) | `npm run lint`, `npm test` (CI, pre-commit) |
| iPhone | `apps/ios/.swiftlint.yml`: bare `Menu`/`Picker`, system sheets and dialogs, `ProgressView` and other system loading indicators (UIKit's, `.refreshable` outside the native lists, a turning `repeatForever`), `ContentUnavailableView`, `.switch` toggles, `@unchecked Sendable` | `swiftlint lint --strict` (iOS Kit CI, pre-commit when installed) |
| Android | `apps/android/config/detekt.yml`: Material imports beyond `Text`, with the progress indicators and pull-to-refresh named so the error says to use `Spinner` / `PullToRefresh`; a hand-made spinner (`rememberInfiniteTransition`) is not checked, since detekt without type resolution can't tell it from the skeleton and voice animations | `./gradlew :app:detekt` (CI, pre-commit) |

Loading indicators are not linted in the terminal UI (its one braille spinner is the documented exception, a private const in `host/src/tui/view/style.rs`) or on the site (`web/` lint runs in no CI or pre-commit check).

- **An exception is rare and says why.** A lint finding is fixed in the code. A Rust `#[expect(lint, reason = "…")]` (never `#[allow]`: clippy's `allow_attributes` rejects it, and `expect` fails once the lint stops firing) is kept only when it meets one of these:
  1. A platform or build-target difference: a Windows stub that keeps the Unix signature, a module one binary uses only part of. It gets `#[cfg_attr(<that platform>, expect(…))]` when the lint fires on one platform only; on a Mac, check Windows with `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu` (rustup target plus Homebrew `mingw-w64`, `CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc`).
  2. A name or signature fixed from outside: JSON and wire field names, GitHub's words, a library callback's signature (boa's `NativeFunction`, a serde default).
  3. The project's one entry point for something the lint bans everywhere else (`LockExt::locked`, the one call of `std::sync::Mutex::lock`).
  4. A float-to-integer conversion std has no checked form for, with its range check right beside it.
  5. A known clippy false positive, with the clippy issue's link in the reason.

  A lint that is wrong for the whole codebase is turned off in `[lints]` with a comment saying why (the pedantic lints that only count, like `struct_excessive_bools`), not silenced one place at a time. The after-change review checks every new exception against this list. ESLint: `// eslint-disable-next-line rule -- reason` (an unused one fails). SwiftLint: a comment line with the reason above `// swiftlint:disable:next rule`. detekt: `@Suppress("Rule")` with a comment saying why. A documented exception (the native menus CLAUDE.md lists) goes in the config's `excluded`, not in a disable comment.
- **Old violations, new rule.** A new rule may start with ESLint bulk suppressions (`npx eslint . --suppress-all` writes `apps/desktop/eslint-suppressions.json`) so only new code must follow it; clean the old ones up soon after and delete the file. None are left today.

## Changing existing code

- Leave the code you touch a bit cleaner than you found it, but keep cleanups inside your change's area and in separate `refactor` commits from behavior changes.
- Prefer deleting and simplifying over adding. The smallest diff that fixes the problem in the right place wins.
- Every changed piece of logic gets a test that would fail without the change; test behavior, not private details.

## After every change: review, e2e, cleanup

Once a code change of our own works (its tests pass) and before commit, it goes through these stages, in this order (issues and pull requests from other people go through the [issue and PR review](issue-pr-review.md), which runs these stages on them). How much of each it gets is its **tier**, which `tools/after-change/plan.mjs` picks from the diff by fixed rules, together with the e2e tests to run: [after-change tiers](after-change-tiers.md).

0. **Plan**: light (docs, CI or a small change in one area), standard (one client, a host area, a feature ported to several clients) or full (packaging, the desktop main process, platform code, the wire). The user or the brief can force a tier.
1. **Review**: in the standard and full tiers, three read-only reviewers at once: correctness (bugs, regressions, error handling, security, compatibility with older clients and hosts), completeness (every client the change should reach, missing tests, the version rule, new lint exceptions against the [lint rules](#lint-rules) criteria) and refactor (responsibility splits, large files that split cleanly, long functions, layer leaks, missed reuse, language best practices: Swift 6, Rust `rust-skills`, strict TypeScript, Compose); in the light tier one reviewer with all three lenses. A verifier then tries to refute each correctness and completeness finding against the code. In Claude Code the reviewers and the verifier run on Fable, falling back to Opus for an agent whose Fable call fails (out of tokens or rate-limited; `reviewAgent` in the workflow), whichever model started the session; the fix and e2e agents inherit the session's model.
2. **Fix and cleanup**, one editor in one pass: the surviving findings at their root cause, the refactors worth their diff, and a cleanup of the change's own lines (dead code, duplication, unclear names, comments that restate the code, unused imports, places an existing helper should be reused); then the affected builds and tests run once. A light change gets this pass only for a confirmed finding.
3. **End-to-end test** of the final code: the Playwright specs and Maestro tags the plan picked (the whole Playwright suite only in the full tier, or in the standard tier when a changed path maps to no spec), each walked once with short bot turns; nothing for a change that reaches no app. A spec that skips itself is reported as not run, never rerun. A failure the change didn't cause is reported as preexisting on one piece of evidence. A real failure is fixed, and only the fixed flows are walked again.
4. **Docs**, one agent, last, on the final code: it reads the diff and brings in step what it made stale (`docs/` with its plans: a part the change builds is marked Built and loses "next"/"proposed"; the [user manual](user-docs.md) page for anything users see or do differently; that version's `WhatsNew.md` sections when a phone app changed; a CLAUDE.md/AGENTS.md pointer or rule the change made wrong), checks each sentence against the code, and commits only those files as one `docs:` commit, or reports that no doc was affected and which it checked. Skipped for a diff of Markdown docs alone (`docsOnly` in the plan), after an unfinished fix pass or a failed e2e check; Sonnet runs it in the light tier.

Every stage and every command in it has a time limit, and processes are stopped by port or PID only (`tools/stop-port.mjs`, never `pkill -f`): [time limits](after-change-tiers.md#time-limits).

In Claude Code, the `after-change` workflow (`.claude/workflows/after-change.js`) runs all of it: start it from the change's worktree with `{"change": "<what changed and which flows to walk>"}` (`"tier"` to force a tier, `"atLeast"` to raise a lower one; `"base"` if the change isn't against `origin/dev`; `"dir"`, the worktree's path, when another workflow starts it from elsewhere). It returns the plan, the confirmed and refuted findings, what the fix pass changed or skipped (refactors included), the e2e checks, and the docs step's result (`updated` with its commit, `none` with what it checked, `skipped` or `unfinished` with why). The worktree's `npm run dev` keeps running through it.

In Codex, use the repository's [after-change skill](../../.agents/skills/after-change/SKILL.md). It uses Codex subagents for the three reviews and verification, then one editor, one E2E tester and one docs editor; without subagents, the coordinator performs the same stages. It accepts the same `change`, `base`, `tier` and `atLeast` inputs in ordinary language or as an object, and runs the same plan script first. For example:

```text
$after-change change="Fix desktop reconnect; walk disconnect and reconnect" base=origin/dev
```

The skill lives in `.agents/skills/after-change`, the repository skill location supported by [Codex](https://learn.chatgpt.com/docs/build-skills#where-codex-loads-local-skills). If it is missing from the current session's skill list, ask Codex to read that `SKILL.md` directly, or restart Codex to refresh discovery. This is a skill-driven workflow, not a Claude JavaScript runner or an automatic hook. Keep the two implementations aligned when changing this procedure.

Once it's green, the change is committed, merged into `dev` and pushed. Passing on the worktree is enough, even when `dev` has moved on since: bringing in newer commits needs no second validation, only its conflicts resolved and what they touched still building. A change that touched `cloud/` is then deployed to dev at once, from the worktree, now the clean tree at `origin/dev`, never the shared main checkout (migrations, bindings and secrets first: [releasing cloud changes](environments-and-deployment.md#releasing-cloud-changes)). Only after that merge is pushed are the worktree's `npm run dev` (its Electron app, sandbox host and local cloud) stopped (`node tools/stop-port.mjs --sandbox`) and the worktree deleted (a failed merge or push keeps both): stop it, leave the worktree, then from the main checkout `git worktree remove --force <path>`, `git branch -D <branch>` and `npm run dev -- --prune` in `apps/desktop` (deletes its sandbox, Clerk test account and iPhone simulator), which must exit 0: a sandbox is cleaned up only once its Clerk test account is deleted, so a failed prune (no Clerk key, Clerk unreachable) keeps the sandbox and fails the cleanup until a later `--prune` passes. Nothing started from the worktree keeps running. What an interrupted or failed task still leaves, the daily [cleanup](dev-app.md#cleaning-up-leftovers) clears.

Agents touch only the change's own hunks, never another agent's uncommitted work. Keep refactors in `refactor` commits apart from the behavior change. The final report lists the review findings (fixed, or refuted and why), each e2e check that ran or couldn't and why, the docs commit (or why no doc changed), what the cleanup changed, and each refactor applied or skipped with one line why. A tool without subagents does the stages itself.
