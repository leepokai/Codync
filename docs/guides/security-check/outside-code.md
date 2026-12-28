---
description: Read before anything of an outside pull request is built or run, or when one touches dependencies, lockfiles, build scripts, CI or hooks.
---

# Outside code: running it, and what its builds may change

## Contents

- [Running outside code](#running-outside-code)
- [Build and dependency changes from outside](#build-and-dependency-changes-from-outside)

## Running outside code

**The risk.** The [security check](../security-check.md) is an AI reading the diff. It can miss a well-hidden harm: a `build.rs`, an npm `postinstall`,
a Gradle plugin, a test, a git hook or a dependency slipped into a lockfile. Code like that runs the moment the
branch is built or tested, as the maintainer, with everything this Mac is signed into: `~/.ssh`, `~/.claude`,
`~/.codex`, `~/.codync` and its token, the gh token, the keychain, `.env` files. A worktree sandbox separates only
Codync's own data, not those.
The hardest of these to spot never reach this Mac from an outside PR: CI fails one that touches them
([below](#build-and-dependency-changes-from-outside)). Ordinary code and tests still run, so the rule below stays.

**The rule.** An outside pull request is normally only read, so nothing of it runs anywhere of ours. What follows is for one the maintainer named to be
[merged itself](../issue-pr-review/outside-pull-requests.md#merging-a-pull-request-itself). An *outside* pull request (its author isn't the maintainer, `leepokai`; our own bots and agents open PRs
as the maintainer) never runs on this Mac until the maintainer has read its diff and approved it on a card. Until then:

- Every build, install, test, lint and script from its branch runs in the Lima VM `codync-untrusted` (a sandbox-based
  alternative on macOS is only [proposed, and parked](../../plans/codync-sandbox.md#reviewing-outside-pull-requests-without-a-vm)):
  `python3 -I tools/untrusted-vm.py run <worktree> -- '<command>'` copies the worktree's files in (tracked and new
  files only: never ignored ones such as `.env` or `node_modules`, and a symlink stays a link) and runs the command as
  the VM's `pr` user, with no sudo and an empty environment. `desktop-e2e <worktree> <specs>` runs the Linux app's
  Playwright specs there. Run the script from the main checkout (`-I`), never the branch's copy.
- Git in its worktree runs with the branch's hooks off (`GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.hooksPath
  GIT_CONFIG_VALUE_0=/dev/null`, `gh pr checkout` included): `core.hooksPath` is relative, so a checkout would
  otherwise run the branch's own `.githooks`. Their checks run in the VM instead.
- Repo tools (`pr-gate.py`, `after-code-change/plan.mjs`) run from the main checkout by absolute path.
- What only this Mac can do (the iPhone simulator, the macOS app, the packaged app, computer use) waits: the
  `review-issue-pr` workflow ends the item as `approve_mac`, the session shows the maintainer the diff and the VM's
  results on a decision card, and only on a yes reruns it with `mergePr: [N]` and `runOnMac: [{number: N, head: <full sha read>}]`, which runs it here as any PR and says
  in its report that the maintainer approved. Android runs in CI (GitHub's runners, with no secrets for a fork).

The same VM runs an issue's repro script or command.

**What the VM holds.** Nothing of this Mac (`tools/untrusted-vm.yaml`): no shared folder (Lima's default shares the
home folder; this one has `mounts: []`), no SSH agent or keys, no gh token, keychain or proxy settings, and no port
of the VM forwarded to the Mac. The `pr` user can reach the internet for package installs, but not the Mac's own
services (Lima's gateway is the Mac's localhost, where the Codync host listens), the local network, Tailscale or
link-local addresses: a firewall only root can change keeps it off them. `python3 -I tools/untrusted-vm.py check`
proves each of these as `pr` and fails on any; a run kills whatever an earlier one left running.

**Setting it up** (once per Mac): `brew install lima`, then `python3 -I tools/untrusted-vm.py setup` (it creates the VM,
installs Node, Rust and the Linux app's libraries, and ends with `check`; about 10 minutes). One run uses it at a
time, under the lock folder `/private/tmp/claude-$(id -u)/lima-codync-untrusted.lock`; the daily cleanup stops it
when nobody holds it. `setup --recreate` starts it over from nothing, for example after a PR that looked deliberate.

**Its disk** (100 GiB). Each PR's copy is `/home/pr/work/<worktree folder name>`, and its `node_modules` and `target`
stay between runs. `review-issue-pr` deletes a PR's copy once its review is over (merged, sent back, replied to, or closed as already fixed:
`untrusted-vm.py remove pr-<N>`, which leaves the copy to `prune` and exits 3 while the VM is stopped). One it keeps
for a rerun, or a PR closed before that, goes with `prune`: every `run` (keeping its own copy) and the daily cleanup
(under the lock, before stopping the VM, which stops even when the prune fails) delete the copies not synced or run
for 7 days (`prune --days N`, by the copy folder's time, which each sync and run sets) and empty a shared cache (npm,
cargo, `~/.cache`) once it is past 10 GiB (`--cache-gib G`). `prune --dry-run` only lists what it would delete and
how much. All of it runs in the VM as `pr`, and only a folder directly in `/home/pr/work` with a name
`untrusted-vm.py` makes is deleted (a symlink there is never followed).

**What is left.** Once the maintainer approves, the code runs on this Mac as before (tests still get an
[empty home](../test-stack/host-tests.md#tests-never-see-the-real-home), which keeps them off `~` but not off an absolute path). In
the VM, the code can still use the internet, so it could fetch more code or send out what is in the VM, which is
only the PR's own files. Cargo and npm caches in the VM are shared between PRs, so one PR could tamper with a later
PR's run in the VM (not with this Mac); its results are evidence, the CI run on GitHub is the second opinion.

## Build and dependency changes from outside

An outside pull request may not change what runs while the project is installed or built, its dependencies, CI, git
hooks, or what steers agents and reviewers. The *PR validation* workflow's `outside-files` job
(`.github/workflows/pr-validation.yml` → `tools/pr-outside-files.py`) fails it, naming each file and asking the
author to take it out and open an issue saying what they need; the maintainer makes that change in a pull request of
their own. The maintainer's own pull requests (our bots and agents open theirs
as the maintainer) skip it; anyone else's is checked, a bot's included, except that Dependabot's (login
`dependabot[bot]` with user type `Bot`) is checked only for what steers agents and reviewers
([dependency updates](../dependency-updates.md#security)). `tools/pr-gate.py` holds a merge on its
failure as on any check's (the repository's ruleset requires no status checks, so only the gate does), and nothing
bypasses it: a fix of ours that needs such a file (a version bump included)
goes in our own pull request, never pushed onto theirs.

**What it blocks**: every path `tools/pr-security-scan.py` flags (`STEERS_AGENTS` and `RUNS_CODE`, one list that
`tools/review-issue-pr/plan.mjs` mirrors), added, changed, removed or renamed, in any letter case:

- dependencies: lockfiles (`package-lock.json`, `npm-shrinkwrap.json`, `Cargo.lock`, `bun.lock`, `yarn.lock`,
  `pnpm-lock.yaml`, `Package.resolved`) and package-manager settings (`bunfig.toml`, `.yarnrc`, `.pnpmfile.cjs`,
  `pnpm-workspace.yaml`), `Cargo.toml`, `Package.swift`, Gradle files, `libs.versions.toml` and the Gradle wrapper,
  vendored crates (`host/vendor/`), `.npmrc`, toolchain files;
- build-time code and settings: `build.rs`, `buildSrc/`, `binding.gyp`, `*.config.{js,ts,mjs,cjs}` (Vite, Next,
  ESLint, Playwright, …), `electron-builder*.yml` (its `beforePack`/`afterPack` hooks), `apps/project.yml` and the Xcode project and schemes, `wrangler.toml`, Makefiles, shell
  and batch scripts, `packaging/`, every `tools/` folder (the desktop app's npm scripts and CI run them), `.cargo/`;
- CI, hooks and editor automation: `.github/`, `.githooks/`, `.husky/`, lefthook, `.pre-commit-config.yaml`,
  `.vscode/`, `.devcontainer/`, `.envrc`, `.gitattributes` (it can hide a file's diff) and `.gitmodules`, the
  scanners' settings;
- what steers agents and reviewers: `AGENTS.md`, `CLAUDE.md`, `SKILL.md`, `REVIEW.md`, `greptile.json`,
  `.mcp.json`, `.claude/`, `.agents/`, `.codex/`, `.cursor/`, `.greptile/`, `.github/triagers.json`.

A `package.json` is compared key by key, between where the PR left `dev` (the merge base) and its head: every change
counts but one to a script npm runs only when asked (any but the `pre…`/`post…` hooks, `install`, `prepare`,
`prepublish(Only)`, `publish`, `pack`, `uninstall`, `version` and `dependencies`), so a PR may still edit, say, the
`test` script's list of folders, or its words about the package (`description`, `keywords`, `author`,
`contributors`, `maintainers`, `homepage`, `repository`, `bugs`, `license`, `funding`); a key the check doesn't know (electron-builder's `build` hooks, bun's
`trustedDependencies`, a version) counts. A new, removed, renamed or copied `package.json` (a file renamed to or from one included), or one in a blocked
folder, is blocked whole.
A path is also tried as a folder, so a symlink named `.cargo` or `.githooks` is blocked too.

**How it stays safe**: `pull_request_target`, so the script and the list are the default branch's (`main`'s) copy and a fork can't edit them
for its own run; a read-only token, no secrets; the PR's files, the merge base and each `package.json` come from the
GitHub API as data, and its code is never checked out or run. File names are printed with control characters
replaced. It fails closed (exit 2) when GitHub lists fewer files than the PR changed (its 3000-file limit) or a
`package.json` doesn't load or parse. `python3 tools/pr-outside-files-test.py` tests it.

**What it doesn't replace**: the diff review and the [codync-untrusted VM](#running-outside-code). Source code and
tests still run when the branch is built or tested, so the rule above holds for every outside PR that is run at all.
