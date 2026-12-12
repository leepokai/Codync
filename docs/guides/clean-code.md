# Clean code

Rules every change follows, in every part of the repository (host, iOS, desktop, cloud, relay). Language-specific rules stay in [AGENTS.md](../../AGENTS.md) (Swift 6, Rust lints, TypeScript); where to put a file is in [file structure](../architecture/file-structure.md).

## Before writing code

- **Reuse first.** Search for an existing helper, type, component or pattern before adding one (`LockExt`, `Motion`, `Controls.swift`, `components/`, store methods). A second copy of logic that already exists is a bug waiting to diverge.
- **Build only what is asked.** No speculative options, config for values that never change, or scaffolding "for later". No protocol/trait/interface with one implementation unless it is the test seam.
- **Fix the root cause** in the shared function every caller goes through, not a guard at the one call site the bug report names.

## Modules

- **One responsibility per file and per type.** If describing a file needs "and", it is two files. Name it after that responsibility, using the shared terms from file structure.
- **Split a growing file when it splits cleanly.** There is no line limit. When a file grows and part of it is a responsibility of its own, move that part into a new sibling module (Rust submodule, Swift extension file, React component/hook) instead of appending to it, as its own `refactor` commit. When no clean split exists, leave the file whole.
- **Layers stay in their lane.** Views render state and send intents; stores/models own state and logic; clients/transports own I/O. No networking, persistence or parsing in a SwiftUI view or React component. In the host, keep protocol parsing, decisions and side effects (db, process, network) apart so the decision part is a pure, unit-testable function. Across the apps, product logic lives in the host, not in any client: [host owns the logic](../architecture/overview.md#host-owns-the-logic).
- **Prefer a ready-made component over hand-rolling; don't reinvent the wheel.** Order: existing code here, platform framework, an already-installed dependency, then a mature external library. Mature means long and well run: years of releases, wide use, still maintained (an official SDK, a de-facto standard crate or package). When one covers the need, use it instead of writing our own, above all for protocols and transports, parsers, crypto, retries and time handling, where a homegrown copy carries its bugs alone. Hand-write only glue a few lines long, or what no mature library covers. Skip one only when it breaks the platform look or a design rule here (shadcn/ui, Radix, Tailwind, Zustand and react-resizable-panels are not wanted on desktop). On desktop, [Base UI](https://base-ui.com) (`@base-ui/react`, headless, from the MUI team) is the behavior layer under the shared components: focus trapping and return, keyboard navigation, dismissal on Escape or an outside click, anchored positioning and ARIA come from it, never from code of our own; views use the components in `src/renderer/components/`, never Base UI directly.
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

A rule that a tool can check is a lint rule, not a sentence in AGENTS.md: an agent reads the error at the moment it breaks the rule, and the message tells it the fix. When you correct an agent's mistake and could correct it again, add the check instead of the line, and write its message as what to do ("use `LockExt::locked()`"), not only what is wrong.

| Part | Config | Runs in |
|---|---|---|
| Host (Rust) | `[workspace.lints]` in `host/Cargo.toml` (the host and the tests' shared code in `host/tests/common`) and `[lints]` in each crate's `Cargo.toml` (kept per crate: the crates are mirrored and published on their own), `clippy.toml` (`disallowed-methods`) | `cargo clippy --workspace --all-targets -- -D warnings` (CI; pre-commit runs only `cargo fmt --check`) |
| Desktop | `apps/desktop/eslint.config.mjs`: main ↔ renderer imports, empty `catch`, static `style={{}}`, `fetch` in views and components, `alert`/`confirm`/`prompt`, `<select>` and `<dialog>` in the renderer (the shared components instead), `navigator.platform`/`userAgent` (also through `window.` or `globalThis.`) and `process.platform` in the renderer (`window.codync.platform`), Zustand, shadcn/ui, Radix, Tailwind and other headless kits, and react-resizable-panels; Base UI (`@base-ui/*`, `@floating-ui/*`) outside `src/renderer/components/`, an `eslint-disable` without ` -- reason`, loading and working marks (spinner/pulse classes, `<progress>`, `role="progressbar"`, spinner libraries; `Spinner` / `WorkDot` instead); fixed sleeps (`waitForTimeout`) in `e2e/` ([flaky specs](test-stack.md#flaky-specs)); stylesheets that turn something or pulse a dot forever (`tools/loading-css.test.mjs`, since ESLint reads no CSS here) | `npm run lint`, `npm test` (CI) |
| iPhone | `apps/ios/.swiftlint.yml`: bare `Menu`/`Picker`, system sheets (`.codyncSheet` presents them), system dialogs outside `SystemDialogs.swift` (`.confirmation` / `.notice` present them), a hand-made xmark Close in a modal (`ModalHeader`'s system Close instead), system navigation bars and toolbars and `List`/`Form` outside the native-navigation and native-list screens (each rule's `excluded`), `ProgressView` and other system loading indicators (UIKit's, `.refreshable` outside the native lists, a turning `repeatForever`), `ContentUnavailableView`, `.switch` toggles, `@unchecked Sendable`, Combine and `ObservableObject` (`@Observable` instead), a `swiftlint:disable` without a reason on the line above | `swiftlint lint --strict` (iOS Kit CI) |
| Repository | `tools/repo-lint.mjs` (`git grep` checks): host `tracing` errors logged as `error = %e`, `err = ?e` or the shorthand `%error` instead of `error = format!("{e:#}")`, a Kotlin `@Suppress`/`@SuppressLint` with no `//` reason, AGENTS.md past 110 lines, a CLAUDE.md in any folder (Claude Code would read it instead of the AGENTS.md beside it), the agents' brand tables (desktop, CodyncKit, Android) disagreeing, a staged change to `CURRENT_PROJECT_VERSION`, invisible or bidi Unicode (`hidden-unicode`) and committed secret files such as `.env` or private keys (`secret-files`, `.env.*.example` allowed; [security tools](security-check.md#tools)), prompt text outside `host/src/prompt` (an old `[Codync: …]`/`[Task]`/`«…»` header or a Codync tag by hand, in the host, its crates and the fake agents; [prompt format](../architecture/prompt-format.md)) | `node tools/repo-lint.mjs` (CI's *Repository lint*, on pull requests and pushes to `dev`; pre-commit with `--staged`, on each commit's own files) |
| Commit messages | `tools/commit-msg.mjs`: Conventional Commits type (`merge:` for a merge commit's own subject) and scope, subject at most 72 characters with no trailing period, in English, a blank line before the body | `.githooks/commit-msg` |
| Agent commands (Claude Code) | `tools/hooks/bash-guard.mjs`: `pkill -f` that matches its own shell, `git commit --no-verify` (or `-n`, or `-c core.hooksPath=`), `xcodebuild` outside `tools/xcodebuild.sh`, or a `tools/xcodebuild.sh` build without `-derivedDataPath` in a checkout's `build/dd`; `tools/hooks/edit-guard.mjs`: hand edits to the generated `project.pbxproj` | `.claude/settings.json` `PreToolUse` hooks |
| Android | `apps/android/config/detekt.yml`: Material imports beyond `Text`, with the progress indicators, pull-to-refresh and Material's and Android's dialogs named so the error says to use `Spinner` / `PullToRefresh` / `ConfirmationDialog`, `NoticeDialog`, `TextPrompt`; a hand-made spinner (`rememberInfiniteTransition`) is not checked, since detekt without type resolution can't tell it from the skeleton and voice animations | `./gradlew :app:detekt` (CI) |

Loading indicators are not linted in the terminal UI (its one braille spinner is the documented exception, a private const in `host/src/tui/view/style.rs`) or on the site (`web/` lint runs in no CI check).

- **An exception is rare and says why.** A lint finding is fixed in the code. A Rust `#[expect(lint, reason = "…")]` (never `#[allow]`: clippy's `allow_attributes` rejects it, and `expect` fails once the lint stops firing) is kept only when it meets one of these:
  1. A platform or build-target difference: a Windows stub that keeps the Unix signature, a module one binary uses only part of. It gets `#[cfg_attr(<that platform>, expect(…))]` when the lint fires on one platform only; on a Mac, check Windows with `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu` (rustup target plus Homebrew `mingw-w64`, `CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc`).
  2. A name or signature fixed from outside: JSON and wire field names, GitHub's words, a library callback's signature (boa's `NativeFunction`, a serde default).
  3. The project's one entry point for something the lint bans everywhere else (`LockExt::locked`, the one call of `std::sync::Mutex::lock`).
  4. A float-to-integer conversion std has no checked form for, with its range check right beside it.
  5. A known clippy false positive, with the clippy issue's link in the reason.

  A lint that is wrong for the whole codebase is turned off in `[lints]` with a comment saying why (the pedantic lints that only count, like `struct_excessive_bools`), not silenced one place at a time. The [after-code-change reviewer](after-code-change.md#the-reviewer) checks every new exception against this list. ESLint: `// eslint-disable-next-line rule -- reason` (an unused one fails, and so does one without the reason). SwiftLint: a comment line with the reason above the `// swiftlint:disable` (checked, a trailing `disable:this` too). Kotlin: `@Suppress("Rule")` with a `//` comment saying why on its line or the line above (checked). A documented exception (the native menus AGENTS.md lists) goes in the config's `excluded`, not in a disable comment.
- **Old violations, new rule.** A new rule may start with ESLint bulk suppressions (`npx eslint . --suppress-all` writes `apps/desktop/eslint-suppressions.json`) so only new code must follow it; clean the old ones up soon after and delete the file. None are left today.

## Changing existing code

- Leave the code you touch a bit cleaner than you found it, but keep cleanups inside your change's area and in separate `refactor` commits from behavior changes.
- Prefer deleting and simplifying over adding. The smallest diff that fixes the problem in the right place wins.
- Every changed piece of logic gets a test that would fail without the change; test behavior, not private details.

## Every code change

A code change of our own follows [after-code-change](after-code-change.md) from the start: make it work end to end, one review, docs, then the pull request below. A change to docs alone goes straight to the pull request. Every stage and every command in it has a time limit, and processes are stopped by port or PID only (`tools/stop-port.mjs`, never `pkill -f`).

### Into `dev` through a pull request

Once it's green, the change reaches `dev` the way anyone's does: through a pull request, never a local merge or a push to `dev`.

1. Commit in the worktree. When `origin/dev` has moved on and conflicts, merge it in and resolve (no rebase or force push once the PR is open).
2. Push the branch and open the PR: `gh pr create --base dev`, the body filled from the template, every Validation item ticked ("N/A: <why>" where it doesn't apply), the after-code-change review and e2e checks under *Notes*.
3. Wait for the gate, the same one external PRs pass: `python3 tools/pr-gate.py <n> --wait 540 --approve-ci <sha>`, rerun while it exits 2 or 3 (about 45 minutes at most); with CI green and no Greptile review of `<sha>` after 10 minutes, comment `@greptileai review` once. Fix what fails and push, three rounds at most; then it goes to the maintainer. A failure `dev` has too isn't the change's to fix: report it. The `after-code-change` workflow does steps 1 to 4 itself. The gate passes when all of these hold on the head commit:
   - CI green and no conflict with `dev`;
   - the title is a [Conventional Commit subject](../../AGENTS.md#issues-commits-and-pull-requests) (`title_problems` lists what to change);
   - Greptile's confidence score is **4/5 or more**, and **5/5** when the PR touches a sensitive path (`SENSITIVE` in `tools/pr-gate.py`, its one list: CI and permission config, the gate and security tooling, auth and logins, crypto, pairing, E2E and push encryption, secrets, `cloud/`, the relays and the network between computers); the output's `sensitive` names the paths and `min_score` the score needed;
   - for a `fix:` PR, its [Prove check](test-stack.md#the-prove-check) passed: its tests fail without the fix, or the body says why that can't be shown (`Prove: N/A: <why>`);
   - every Greptile review thread is **handled**: fixed, or answered with why it isn't, by a reply in the thread (`Fixed in <sha>: …` or the reason), then resolved. A thread Greptile resolved itself (it saw the fix) counts too. One still open, or resolved with no reply, is listed in `unhandled` and holds the merge.

   A release PR into `main` passes the same gate at 4/5 whatever it touches: each of its changes passed the 5/5 on `dev`, and nearly every release touches `.github/workflows/` or `cloud/`. Its threads must be handled all the same.
4. Merge with a merge commit: `gh pr merge <n> --merge --match-head-commit <sha> --subject "merge: <what changes> (#<n>)"`. Never squash our own: cleanup tells a merged branch by ancestry (external PRs are squashed).

A change that touched `cloud/` is then deployed to dev at once, from the worktree after `git checkout --detach origin/dev`, never the shared main checkout (migrations, bindings and secrets first: [releasing cloud changes](environments-and-deployment.md#releasing-cloud-changes)), and then switched back to its branch (`git checkout <branch>`: Codync only removes a worktree that is still on it). The main checkout only follows: `git pull --ff-only origin dev`. Only after the merge are the worktree's `npm run dev` (its Electron app, sandbox host and local cloud) stopped (`node tools/stop-port.mjs --sandbox`), the remote branch deleted and the worktree removed (a PR that didn't merge keeps all of them). A Codync task's worktree (`~/.codync*/worktrees`) is left to Codync: when its task ends the host stops whatever still runs there, and removes it once its commits are merged (moved aside at once, deleted in the background: [worktrees](../features/work.md#worktrees)); nothing has to be run from the main checkout. An agent's own (`.claude/worktrees`) is removed from another checkout: `git worktree remove --force <path>`, `git branch -D <branch>`. Then `npm run dev -- --prune` in `apps/desktop` of any checkout (another worktree's too) deletes its sandbox, Clerk test account and iPhone simulator, after stopping what removed worktrees left running ([cleaning up leftovers](dev-app.md#cleaning-up-leftovers)); it must exit 0: a sandbox is cleaned up only once its Clerk test account is deleted, so a failed prune (no Clerk key, Clerk unreachable) keeps the sandbox and fails the cleanup until a later `--prune` passes. Nothing started from the worktree keeps running. What an interrupted or failed task still leaves, the daily [cleanup](dev-app.md#cleaning-up-leftovers) clears.

Agents touch only the change's own hunks, never another agent's uncommitted work. Keep refactors in `refactor` commits apart from the behavior change. The final report lists what the review fixed, left for the user and only noted, each e2e check that ran or couldn't and why, and the docs commit (or why no doc changed).
